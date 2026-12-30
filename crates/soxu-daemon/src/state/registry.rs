//! 工作区注册写入口（Issue #322）：打开 / 移除工作区的稳定身份派生与安全检查。
//!
//! 本模块补齐 `projects` / `workspaces` 的唯一生产写入口：在此之前这两个表只在测试里
//! 被填充，空 `SOXU_DATA_DIR` 起动的守护进程恒为空快照。
//!
//! 三条硬约束：
//! - **身份稳定**：`project_id = hash(规范化项目根)`、`workspace_id = hash(project_id + "\0" + 规范化路径)`，
//!   同一路径重复打开必须命中同一行，`label` 不同也不得新建行；
//! - **安全检查复用**：只复用 [`WorktreeDirectory`] 的目录链校验语义（拒绝符号链接 /
//!   重解析点祖先、复核同一文件身份），**不**要求 `.soxu-worktree-mcp.json` 上下文文件存在，
//!   否则普通仓库永远打不开；
//! - **不 panic**：分支读不到只降级为 `needs_recovery = true` + `recovery_reason`。

use super::{DaemonState, WorkspaceActivity, internal_err, lock_err, native_projection};
use crate::store::SqliteStore;
use chrono::Utc;
use sha2::{Digest, Sha256};
use soxu_core::{ReconcileRequest, default_agent_catalog};
use soxu_git::{GitProbe, LocalProject, ProjectOpenError};
use soxu_magpie::{WorktreeContextError, WorktreeDirectory};
use soxu_protocol::{
    ActionableError, ActiveTurnBehavior, DaemonEvent, DaemonFeature, ErrorCode, ProjectSummary,
    RpcResultData, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

/// 项目身份前缀；与 `worktree:` 前缀保持不同命名空间，避免与受控 Worktree 接入冲突。
const PROJECT_ID_PREFIX: &str = "project:";
/// 工作区身份前缀。
const WORKSPACE_ID_PREFIX: &str = "workspace:";
/// 身份摘要保留的十六进制字符数（128 bit 截断，足够避免碰撞并保持可读）。
const ID_HEX_LEN: usize = 32;
/// `HEAD` / `.git` 指针文件的读取上限（正常内容 < 200 字节）。
const REF_FILE_LIMIT_BYTES: u64 = 4 * 1024;
/// detached HEAD 展示用的短 OID 长度。
const SHORT_OID_LEN: usize = 12;
/// 打开工作区时 Git 探测的**总预算**。
///
/// 仓库真实性校验与分支读取共享同一截止时间，因此不会出现「多条子命令各自 2 s
/// 串行累加」；预算耗尽后按失败关闭处理，绝不在宿主请求线程上无限等待。
const GIT_PROBE_BUDGET: Duration = Duration::from_secs(3);

/// 单个路径组件的折叠策略。
///
/// 折叠只用于宿主文件系统**默认大小写不敏感**的平台（Windows NTFS、macOS APFS）；
/// Unix 上大小写敏感，不折叠：这里禁止「无条件全串折叠」。
#[cfg(any(windows, target_os = "macos"))]
#[must_use]
fn fold_case(value: &str) -> String {
    value.to_lowercase()
}

#[cfg(not(any(windows, target_os = "macos")))]
#[must_use]
fn fold_case(value: &str) -> String {
    value.to_owned()
}

/// 规范化路径键：按**原生组件语义**重建并去掉尾部分隔符。
///
/// 幂等键必须与用户输入的写法无关（`F:\Repo`、`f:/repo/`、`F:\Repo\` 视为同一工作区），
/// 因此折叠发生在派生身份之前。
#[must_use]
fn identity_key(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut rooted = false;
    let mut prefixed = false;
    for component in path.components() {
        match component {
            Component::Prefix(prefix) => {
                prefixed = true;
                parts.push(fold_case(&prefix.as_os_str().to_string_lossy()));
            }
            Component::RootDir => rooted = true,
            Component::CurDir => {}
            Component::ParentDir => parts.push("..".to_owned()),
            Component::Normal(name) => parts.push(fold_case(&name.to_string_lossy())),
        }
    }
    let joined = parts.join("/");
    if rooted && !prefixed {
        format!("/{joined}")
    } else {
        joined
    }
}

/// 截断的 SHA-256 十六进制摘要。
#[must_use]
fn short_hash(seed: &str) -> String {
    let mut hex = String::with_capacity(64);
    for byte in Sha256::digest(seed.as_bytes()) {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex.truncate(ID_HEX_LEN);
    hex
}

/// `project_id = hash(规范化项目根路径)`。
///
/// 项目根与工作区根在本 Issue 语义下是同一个目录（`WorkspaceIsolation::Local`），
/// 因此项目身份直接由该路径派生；将来引入 Worktree 子工作区时，子工作区仍复用父项目 id。
#[must_use]
pub(super) fn project_id_for(root: &Path) -> String {
    format!("{PROJECT_ID_PREFIX}{}", short_hash(&identity_key(root)))
}

/// `workspace_id = hash(project_id + "\0" + 规范化路径)`。
#[must_use]
pub(super) fn workspace_id_for(project_id: &str, root: &Path) -> String {
    let seed = format!("{project_id}\u{0}{}", identity_key(root));
    format!("{WORKSPACE_ID_PREFIX}{}", short_hash(&seed))
}

/// 上一版身份键（无条件把 `\\` 当分隔符、Windows 上整串折叠）。
///
/// 仅用于兼容旧库中由旧键派生的行：键不变时二者本就相同，键变了也再查一次，
/// 避免「同一仓库因升级身份口径出现第二行」。
#[must_use]
fn legacy_identity_key(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let trimmed = raw.trim_end_matches('/');
    let normalized = if trimmed.is_empty() {
        raw.as_str()
    } else {
        trimmed
    };
    #[cfg(windows)]
    let key = normalized.to_lowercase();
    #[cfg(not(windows))]
    let key = normalized.to_owned();
    key
}

/// 旧键派生的工作区 id（兼容旧库行）。
#[must_use]
pub(super) fn legacy_workspace_id_for(project_id: &str, root: &Path) -> String {
    let seed = format!("{project_id}\u{0}{}", legacy_identity_key(root));
    format!("{WORKSPACE_ID_PREFIX}{}", short_hash(&seed))
}

/// 同一文件对象的身份比较（与路径拼写无关）。
///
/// - Unix（含 macOS）：`dev + ino`，因此大小写不敏感卷上的别名、硬链接目标共用同一身份；
/// - Windows：比较规范化后的长形式（`canonicalize` 会展开 8.3 短名、去掉 verbatim
///   前缀），再按 NTFS 默认不敏感折叠大小写。
#[must_use]
fn same_directory_identity(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let (Ok(left), Ok(right)) = (fs::metadata(left), fs::metadata(right)) else {
            return false;
        };
        left.dev() == right.dev() && left.ino() == right.ino()
    }
    #[cfg(not(unix))]
    {
        let (Some(left), Some(right)) = (long_form_identity(left), long_form_identity(right))
        else {
            return false;
        };
        left == right
    }
}

/// Windows 的稳定身份串：长形式 + 去 verbatim 前缀 + 折叠大小写。
#[cfg(not(unix))]
#[must_use]
fn long_form_identity(path: &Path) -> Option<String> {
    let resolved = fs::canonicalize(path).ok()?;
    Some(fold_case(&strip_verbatim(&resolved.to_string_lossy())))
}

/// 登记身份根：目录已通过目录链校验，这里只按原生组件重建路径（去尾分隔符、
/// 去 Windows verbatim 前缀），**不**再调用 `canonicalize`。
///
/// 原因：`canonicalize` 会重新解析路径并让「拒绝链接祖先」的校验失去意义，
/// 也会把展示用的拼写改成长名（CI 夹具与用户选择器的写法应原样保留）。
/// 8.3 / verbatim 别名的合并不依赖于此，而由 [`same_directory_identity`] 保证。
fn canonical_directory(directory: &WorktreeDirectory) -> Result<PathBuf, WorktreeContextError> {
    directory.recheck()?;
    let path = directory.path();
    if !path.is_absolute() {
        return Err(WorktreeContextError::UnsafeDirectory);
    }
    let rendered = path.to_string_lossy();
    if rendered.contains("//?/") || rendered.contains("\\\\?\\") {
        let normalized = strip_verbatim(&rendered);
        let stripped = PathBuf::from(&normalized);
        if stripped.is_absolute() {
            return Ok(stripped);
        }
        return Err(WorktreeContextError::UnsafeDirectory);
    }
    Ok(path.to_path_buf())
}

/// 用户主目录（命中第一个可用的环境变量）。
#[must_use]
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .filter(|home| !home.as_os_str().is_empty())
}

/// 去掉 Windows verbatim 前缀（`//?/C:`）与 UNC 变体（`//?/UNC/`）。
#[must_use]
fn strip_verbatim(rendered: &str) -> String {
    let normalized = rendered.replace('\\', "/");
    let Some(rest) = normalized.strip_prefix("//?/") else {
        return normalized;
    };
    match rest.strip_prefix("UNC/") {
        Some(tail) => format!("//{tail}"),
        None => rest.to_owned(),
    }
}

/// 取路径的**长形式**展示串：Windows 上 `canonicalize` 会把 8.3 短名（`RUNNER~1`）
/// 解析回长名，同时统一 `\\?\` 前缀；无法规范化时退回原串。
#[must_use]
fn long_form(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let stripped = strip_verbatim(&resolved.to_string_lossy());
    stripped.trim_end_matches('/').to_owned()
}

/// 把用户主目录前缀折叠为 `~`，满足 `ProjectSummary::display_path` 的脱敏契约。
///
/// 比较与输出一律基于**长形式**：CI 的 temp 目录写法是 `C:/Users/RUNNER~1/…`，
/// 而 `USERPROFILE` 是 `C:\Users\runneradmin`。若只按字面前缀比较会漏折叠，
/// 把 8.3 短名（登录名变形）泄到 `display_path` 里。
///
/// 匹配是**组件级**的：`<主目录>` 绝不会折叠 `<主目录>x/…` 这类兄弟前缀；
/// 输出由原串的组件重建，因此不按折叠串的字节下标切原串（Unicode 折叠会改变长度）。
#[must_use]
fn redact_home(path: &Path) -> String {
    let rendered = long_form(path);
    let Some(home) = home_dir() else {
        return rendered;
    };
    let rendered_parts: Vec<&str> = rendered
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    // 主目录同时尝试长形式与原始形式两个候选：目标目录不存在时 `canonicalize` 会回退到原串，
    // 而主目录本身通常存在（可能被规范成长形式），两边形式不统一时仍要能命中。
    let mut homes = vec![long_form(&home), home.to_string_lossy().replace('\\', "/")];
    homes.dedup();
    for candidate in homes {
        let home_parts: Vec<&str> = candidate
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        if home_parts.is_empty() || home_parts.len() > rendered_parts.len() {
            continue;
        }
        let matched = home_parts
            .iter()
            .zip(&rendered_parts)
            .all(|(left, right)| fold_case(left) == fold_case(right));
        if !matched {
            continue;
        }
        let remainder = rendered_parts[home_parts.len()..].join("/");
        return if remainder.is_empty() {
            "~".to_owned()
        } else {
            format!("~/{remainder}")
        };
    }
    rendered
}

/// 目录链校验失败 → 四要素可执行错误（含真实修复动作，不带真实路径）。
fn untrusted_path_err(raw: &str, error: &WorktreeContextError) -> ActionableError {
    match error {
        WorktreeContextError::UnsafeDirectory => ActionableError::new(
            ErrorCode::ValidationFailed,
            "工作区路径无法通过安全校验",
            "本次未登记任何项目或工作区，也没有下发事件",
            "请填写绝对路径，并确保从盘符到目标目录的每一级都不是符号链接或重解析点；\
             相对路径与含链接祖先的路径一律拒绝",
        )
        .with_diagnostic(format!("untrusted_path={raw}")),
        WorktreeContextError::Io(kind) => ActionableError::new(
            ErrorCode::ValidationFailed,
            "工作区目录当前不可读取",
            "本次未登记任何项目或工作区，也没有下发事件",
            "请确认该目录存在且当前用户可读，然后重新选择目录",
        )
        .with_diagnostic(format!("io_kind={kind:?}")),
        WorktreeContextError::Conflict => ActionableError::new(
            ErrorCode::Conflict,
            "工作区目录在登记期间发生变化",
            "本次未登记任何项目或工作区，也没有下发事件",
            "请关闭正在改写该目录的程序后重试",
        ),
        WorktreeContextError::MagpieConfig(status) => ActionableError::new(
            ErrorCode::InternalError,
            "Magpie 路由声明无法读取",
            "本次未登记任何项目或工作区，也没有下发事件",
            "请修复 Magpie 配置后重试，或改用独立模式启动守护进程",
        )
        .with_diagnostic(format!("probe={status:?}")),
        WorktreeContextError::ManifestEncoding => ActionableError::new(
            ErrorCode::InternalError,
            "无法生成工作区上下文清单",
            "本次未登记任何项目或工作区，也没有下发事件",
            "请检查 Magpie 的直连路由声明后重试",
        ),
    }
}

/// 非 Git 仓库的统一拒绝错误。
fn non_git_repo_err() -> ActionableError {
    ActionableError::new(
        ErrorCode::ValidationFailed,
        "所选目录不是 Git 仓库",
        "本次未登记任何项目或工作区，也没有下发事件",
        "请选择包含 `.git` 目录或 `.git` 文件的仓库根目录；若是新建目录，请先执行 `git init`",
    )
}

/// 只接受绝对路径、目录链可信、且确实是 Git 仓库的目录。
///
/// 这里**只**复用 [`WorktreeDirectory`] 的目录链安全语义；不调用
/// `prepare_worktree_context`，因此不要求 `.soxu-worktree-mcp.json` 存在。
fn open_workspace_directory(raw: &str) -> Result<WorktreeDirectory, ActionableError> {
    if raw.trim().is_empty() {
        return Err(ActionableError::new(
            ErrorCode::ValidationFailed,
            "工作区路径为空",
            "本次未登记任何项目或工作区，也没有下发事件",
            "请选择一个本地 Git 仓库目录后重试",
        ));
    }
    let directory =
        WorktreeDirectory::open(Path::new(raw)).map_err(|error| untrusted_path_err(raw, &error))?;
    // 打开与校验之间目录可能被替换：登记前再做一次身份复核。
    directory
        .recheck()
        .map_err(|error| untrusted_path_err(raw, &error))?;
    require_git_repository(&directory)?;
    Ok(directory)
}

/// 判定目标目录是否为 Git 仓库（`.`git` 目录或 worktree/submodule 的 `.git` 文件）。
fn require_git_repository(directory: &WorktreeDirectory) -> Result<(), ActionableError> {
    let entry = directory.anchored_path().join(".git");
    match fs::symlink_metadata(&entry) {
        Ok(metadata) if metadata.is_dir() || metadata.is_file() => Ok(()),
        Ok(_) => Err(non_git_repo_err()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Err(non_git_repo_err()),
        Err(error) => Err(ActionableError::new(
            ErrorCode::ValidationFailed,
            "无法确认目录是否为 Git 仓库",
            "本次未登记任何项目或工作区，也没有下发事件",
            "请确认当前用户可读取该目录下的 `.git` 后重试",
        )
        .with_diagnostic(format!("io_kind={:?}", error.kind()))),
    }
}

/// 有界读取分支引用文件（先看元数据长度，避免读入异常大文件）。
fn read_ref_file(path: &Path) -> Result<String, String> {
    let metadata = fs::metadata(path).map_err(|_| "无法读取分支引用文件".to_owned())?;
    if metadata.len() > REF_FILE_LIMIT_BYTES {
        return Err("分支引用文件超出大小上限".to_owned());
    }
    let bytes = fs::read(path).map_err(|_| "无法读取分支引用文件".to_owned())?;
    String::from_utf8(bytes).map_err(|_| "分支引用不是合法 UTF-8".to_owned())
}

/// 仓库真实性探测：外层错误 = 拒绝登记；内层 `Err` = 分支读不到（降级为待恢复）。
///
/// `.git` 形状检查（[`require_git_repository`]）只能挡住明显不是仓库的目录；
/// 这里再交给本机 Git 判定**真实仓库 / 真实 linked worktree**，同时覆盖 bare 仓库、
/// Git 元数据目录、伪 `.git` 与畸形 gitfile。两步共享同一个总预算（[`GIT_PROBE_BUDGET`]），
/// 不会出现多条子命令各自超时串行累加。
fn probe_repository(
    directory: &WorktreeDirectory,
) -> Result<Result<String, String>, ActionableError> {
    let deadline = Instant::now() + GIT_PROBE_BUDGET;
    verify_repository(directory, deadline)?;
    Ok(read_branch(directory, deadline))
}

/// 用本机 Git 确认「所选目录就是一个真实工作树根」。
///
/// 探测在独立线程的 current-thread runtime 上执行：子命令自身有界，外层再按总预算
/// `recv_timeout` 收口，因此无论内部串行几次，宿主请求线程最多等一个预算。
/// Linux 上 Git 的 cwd 用 `/proc/self/fd` 锚路径，与「拒绝链接祖先」的校验口径一致。
fn verify_repository(
    directory: &WorktreeDirectory,
    deadline: Instant,
) -> Result<(), ActionableError> {
    let probe = GitProbe::discover().map_err(|error| git_unavailable_err(&error))?;
    verify_repository_with(&probe, directory, deadline)
}

/// Git 入口不可用时的 fail-closed 错误（四要素，不含真实路径）。
fn git_unavailable_err(error: &soxu_git::GitError) -> ActionableError {
    ActionableError::new(
        ErrorCode::ValidationFailed,
        "本机没有可用的 Git，无法确认所选目录是 Git 仓库",
        "本次未登记任何项目或工作区，也没有下发事件",
        "请安装 Git 并确保它在 PATH 中，然后重新选择目录",
    )
    .with_diagnostic(format!("git={error}"))
}

/// 用指定 Git 入口探测（单测可注入不可执行桩，验证 fail-closed）。
fn verify_repository_with(
    probe: &GitProbe,
    directory: &WorktreeDirectory,
    deadline: Instant,
) -> Result<(), ActionableError> {
    let anchor = directory.anchored_path();
    let expected_root = directory.path().to_path_buf();
    // `GitProbe` 是轻量可克隆句柄（仅持有已校验的可执行文件路径）。
    let probe = probe.clone();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("soxu-git-probe".to_owned())
        .spawn(move || {
            let outcome = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map(|runtime| runtime.block_on(probe.open_local_project(&anchor)));
            let _ = sender.send(outcome);
        })
        .map_err(|error| {
            ActionableError::new(
                ErrorCode::InternalError,
                "无法启动 Git 仓库探测",
                "本次未登记任何项目或工作区，也没有下发事件",
                "请重试；若持续失败请上报缺陷",
            )
            .with_diagnostic(format!("io_kind={:?}", error.kind()))
        })?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    match receiver.recv_timeout(remaining) {
        Ok(Ok(Ok(LocalProject::GitWorktree(identity)))) => {
            if same_directory_identity(&identity.root, &expected_root) {
                Ok(())
            } else {
                Err(ActionableError::new(
                    ErrorCode::ValidationFailed,
                    "所选目录不是该 Git 仓库的工作树根",
                    "本次未登记任何项目或工作区，也没有下发事件",
                    "请改为选择 `.git` 所在的仓库根目录后重试",
                )
                .with_diagnostic("toplevel_mismatch=true"))
            }
        }
        Ok(Ok(Ok(LocalProject::Directory { .. }))) => Err(non_git_repo_err()),
        Ok(Ok(Err(error))) => Err(project_open_err(&error)),
        Ok(Err(error)) => Err(ActionableError::new(
            ErrorCode::InternalError,
            "无法建立 Git 仓库探测运行时",
            "本次未登记任何项目或工作区，也没有下发事件",
            "请重试；若持续失败请上报缺陷",
        )
        .with_diagnostic(format!("io_kind={:?}", error.kind()))),
        Err(RecvTimeoutError::Timeout) => Err(ActionableError::new(
            ErrorCode::ValidationFailed,
            "Git 仓库探测超出总预算被中止",
            "本次未登记任何项目或工作区，也没有下发事件",
            "请确认该目录位于本地磁盘且 Git 可正常运行，然后重试",
        )
        .with_diagnostic(format!("budget_ms={}", GIT_PROBE_BUDGET.as_millis()))),
        Err(RecvTimeoutError::Disconnected) => Err(ActionableError::new(
            ErrorCode::InternalError,
            "Git 仓库探测线程意外退出",
            "本次未登记任何项目或工作区，也没有下发事件",
            "请重试；若持续失败请上报缺陷",
        )),
    }
}

/// 把 Git 侧的项目打开失败翻译成四要素可执行错误。
fn project_open_err(error: &ProjectOpenError) -> ActionableError {
    let validation = |summary: &str, remediation: &str| {
        ActionableError::new(
            ErrorCode::ValidationFailed,
            summary,
            "本次未登记任何项目或工作区，也没有下发事件",
            remediation,
        )
    };
    match error {
        ProjectOpenError::BareRepository => validation(
            "所选目录是 bare 仓库，没有可打开的工作树",
            "请选择一个含工作树的克隆目录，而不是 bare 仓库或 `.git` 目录本身",
        )
        .with_diagnostic("git=bare_repository"),
        ProjectOpenError::GitMetadataDirectory => validation(
            "所选目录位于 Git 元数据目录内",
            "请改为选择仓库的工作树根目录后重试",
        )
        .with_diagnostic("git=git_directory"),
        ProjectOpenError::InvalidRepository { .. } => validation(
            "Git 元数据损坏或不完整，无法确认这是可用仓库",
            "请先用 `git fsck` 修复仓库，或改选一个健康的仓库根目录",
        )
        .with_diagnostic("git=invalid_repository"),
        ProjectOpenError::Git(soxu_git::GitError::NotRepository) => non_git_repo_err(),
        ProjectOpenError::Git(soxu_git::GitError::Timeout) => validation(
            "Git 仓库探测超时",
            "请确认该目录位于本地磁盘且 Git 可正常运行，然后重试",
        )
        .with_diagnostic("git=timeout"),
        ProjectOpenError::Git(other) => validation(
            "所选目录无法作为 Git 工作树打开",
            "请确认该目录是一个完整克隆，并且 Git 可以正常读取后重试",
        )
        .with_diagnostic(format!("git={other}")),
    }
}

/// 读取当前分支：**优先向 Git 询问**，逐级降级，绝不 panic。
///
/// 顺序（每级都受同一总预算约束、失败即下一级）：
/// 1. `git symbolic-ref --short HEAD`：**未出生分支**（`git init` 后还没有提交）
///    也能拿到 `main` / `master`，这是纯文件解析拿不到或容易跑偏的情形；
/// 2. `git rev-parse --abbrev-ref HEAD`：阶段分支名；detached 时它返回 `HEAD`，
///    此时再用 `rev-parse --short=12 HEAD` 得到 `detached@<短 OID>`；
/// 3. 纯文件读取 [`read_branch_from_refs`]：Git 不可用或被策略禁用时仍能给出分支名。
///
/// 三级全失败才返回原因，由调用方落 `needs_recovery`。
fn read_branch(directory: &WorktreeDirectory, deadline: Instant) -> Result<String, String> {
    let anchor = directory.anchored_path();
    if let Some(name) = run_bounded_git(&anchor, &["symbolic-ref", "--short", "HEAD"], deadline) {
        return Ok(name);
    }
    if let Some(name) = run_bounded_git(&anchor, &["rev-parse", "--abbrev-ref", "HEAD"], deadline) {
        if name != "HEAD" {
            return Ok(name);
        }
        // detached HEAD：展示短 OID，不伪造分支名。
        if let Some(oid) = run_bounded_git(&anchor, &["rev-parse", "--short=12", "HEAD"], deadline)
        {
            return Ok(format!("detached@{oid}"));
        }
    }
    read_branch_from_refs(directory)
}

/// 只读执行一条 git 子命令：**受共享截止时间约束、不经 shell、工作目录显式传入**。
///
/// 只用于 `open_workspace` 内的分支读取，典型耗时 < 30 ms；任何异常（未找到 Git、非 0 退出、
/// 预算耗尽、非 UTF-8）一律返回 `None`，由调用方降级，不上抛错误。
fn run_bounded_git(root: &Path, args: &[&str], deadline: Instant) -> Option<String> {
    let program = GitProbe::discover().ok()?.program().to_path_buf();
    run_bounded_git_with(&program, root, args, deadline)
}

/// 可注入可执行文件的版本（单测用）。
///
/// 两条硬约束（R2 阻断 6）：
/// 1. **预算已耗尽时在 spawn 之前就返回**，绝不白白拉起一个游离子进程；
/// 2. 一旦 spawn 过，任何提前返回路径（预算耗尽、`try_wait` 出错）都必须
///    `kill` + `wait` 回收，不得把 git 进程留在后台。
fn run_bounded_git_with(
    program: &Path,
    root: &Path,
    args: &[&str],
    deadline: Instant,
) -> Option<String> {
    // 先看预算再 spawn：预算为 0 时连子进程都不启动。
    deadline.checked_duration_since(Instant::now())?;
    let mut command = Command::new(program);
    command.current_dir(root);
    // 宿主环境里的 `GIT_DIR` / `GIT_WORK_TREE` 等会把查询指向别处，一律剔除。
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            command.env_remove(key);
        }
    }
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    loop {
        // 预算已耗尽就不再等待，但必须回收已拉起的子进程。
        let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                break;
            }
            Ok(None) if remaining.is_zero() => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20).min(remaining)),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut output = Vec::new();
    child.stdout.take()?.read_to_end(&mut output).ok()?;
    let text = String::from_utf8(output).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// 纯文件读取当前分支（Git 不可用时的兜底）。
///
/// 支持三种布局：普通仓库（`.git` 目录）、worktree / submodule（`.git` 文件 + `gitdir:` 指针）、
/// detached HEAD。与 Git 口径一致：`ref:` 行去掉 `refs/heads/` 前缀后就是分支名。
fn read_branch_from_refs(directory: &WorktreeDirectory) -> Result<String, String> {
    let anchor = directory.anchored_path();
    let git_entry = anchor.join(".git");
    let metadata =
        fs::symlink_metadata(&git_entry).map_err(|_| "无法读取 `.git` 入口".to_owned())?;
    let head_path = if metadata.is_dir() {
        WorktreeDirectory::open(&git_entry)
            .map_err(|_| "无法确认 `.git` 目录身份".to_owned())?
            .anchored_path()
            .join("HEAD")
    } else if metadata.is_file() {
        let pointer = read_ref_file(&git_entry)?;
        let target = pointer
            .lines()
            .find_map(|line| line.trim().strip_prefix("gitdir:"))
            .map(str::trim)
            .filter(|target| !target.is_empty())
            .ok_or_else(|| "无法解析 `.git` 文件中的 gitdir 指针".to_owned())?;
        let candidate = Path::new(target);
        let git_dir = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            anchor.join(candidate)
        };
        WorktreeDirectory::open(&git_dir)
            .map_err(|_| "无法确认 Git 目录身份".to_owned())?
            .anchored_path()
            .join("HEAD")
    } else {
        return Err("`.git` 既不是目录也不是文件".to_owned());
    };

    let raw = read_ref_file(&head_path)?;
    let head = raw.trim();
    if let Some(reference) = head.strip_prefix("ref:") {
        let reference = reference.trim();
        if reference.is_empty() {
            return Err("HEAD 引用为空".to_owned());
        }
        let name = reference.strip_prefix("refs/heads/").unwrap_or(reference);
        if name.is_empty() {
            return Err("当前分支名为空".to_owned());
        }
        return Ok(name.to_owned());
    }
    // detached HEAD：内容就是提交 OID，展示短 OID 而不是伪造分支名。
    if !head.is_empty() && head.len() <= 64 && head.chars().all(|c| c.is_ascii_hexdigit()) {
        let short = &head[..head.len().min(SHORT_OID_LEN)];
        return Ok(format!("detached@{short}"));
    }
    Err("HEAD 内容无法识别".to_owned())
}

/// 项目展示名：取目录名，退化为脱敏路径。
fn project_name(root: &Path) -> String {
    root.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| redact_home(root))
}

/// 空 `label` 视为「不指定」，避免把空串写成显式标签。
fn normalize_label(label: Option<String>) -> Option<String> {
    label.and_then(|raw| {
        let trimmed = raw.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    })
}

fn registered_project(
    conn: &rusqlite::Connection,
    canonical_id: &str,
    root: &Path,
) -> Result<Option<ProjectSummary>, ActionableError> {
    if let Some(project) = SqliteStore::read_project(conn, canonical_id).map_err(internal_err)? {
        if same_registered_root(&project, root) {
            return Ok(Some(project));
        }
        return Err(ActionableError::new(
            ErrorCode::Conflict,
            "已有项目登记与所选目录身份不符",
            "本次未覆盖任何项目或工作区",
            "请核对现有项目登记后重试",
        ));
    }
    Ok(SqliteStore::registry_projects(conn)
        .map_err(internal_err)?
        .into_iter()
        .find(|project| same_registered_root(project, root)))
}

fn same_registered_root(project: &ProjectSummary, root: &Path) -> bool {
    same_directory_identity(Path::new(&project.root_path), root)
}

/// 同一项目下的本地工作区就是项目根对应的那一行。
///
/// 8.3 短名、verbatim 前缀、大小写不敏感卷的别名会让身份键串不同，
/// 但只要项目已按文件身份归并到同一行，它的本地工作区就应当被复用，
/// 而不是新建第二行。
fn same_project_workspace(workspace: &WorkspaceSummary, project_id: &str) -> bool {
    matches!(workspace.isolation, WorkspaceIsolation::Local) && workspace.project_id == project_id
}

fn refresh_project(
    conn: &rusqlite::Connection,
    project: &mut ProjectSummary,
) -> Result<(), ActionableError> {
    let siblings =
        SqliteStore::workspaces_for_project(conn, &project.project_id).map_err(internal_err)?;
    project.workspace_count = u32::try_from(siblings.len()).unwrap_or(u32::MAX);
    project.aggregated_bucket =
        soxu_core::project_aggregated_bucket(&siblings, &project.project_id);
    SqliteStore::write_project(conn, project).map_err(internal_err)
}

impl DaemonState {
    /// `open_workspace`：打开（或重新打开）一个本地 Git 仓库目录作为工作区。
    ///
    /// 幂等语义：同一路径（含大小写、8.3、尾部分隔符等写法差异）永远命中同一
    /// `workspace_id`；重复打开只刷新 `updated_at` 与（可选）`label`，**不**重置
    /// `bucket` / `agent_id` / `model_id` / `summary` / `diff_stat`。
    /// 已归档的同路径工作区视为「重新打开」：`archived = false`，id 不变。
    ///
    /// 一致性：项目行、工作区行与持久事件在**同一 SQLite 写事务**内完成，提交后才广播；
    /// 任何一步失败（含业务拒绝）整体回滚，不会出现「行写了、事件没写」或反之。
    pub(super) fn open_workspace(
        &self,
        path: &str,
        label: Option<String>,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate
            .require(DaemonFeature::WorkspaceRegistry)?;
        let directory = open_workspace_directory(path)?;
        let root =
            canonical_directory(&directory).map_err(|error| untrusted_path_err(path, &error))?;
        let root_path = root.to_str().ok_or_else(non_git_repo_err)?.to_owned();
        let branch = probe_repository(&directory)?;
        // 校验期间目录可能被替换：落库前再复核一次同一文件身份。
        directory
            .recheck()
            .map_err(|error| untrusted_path_err(path, &error))?;
        let name = project_name(&root);
        let display_path = redact_home(&root);
        let label = normalize_label(label);
        // 在事务外取编排器运行态：避免「持有 SQLite 写事务时再去抢编排器锁」的锁序风险。
        let (default_agent, default_model) = self.default_capability_pair()?;

        self.event_bus.registry_transaction(|conn, events| {
            let canonical_id = project_id_for(&root);
            let existing_project = registered_project(conn, &canonical_id, &root)?;
            let now = Utc::now();
            let mut project = existing_project.unwrap_or_else(|| ProjectSummary {
                project_id: canonical_id,
                name: name.clone(),
                display_path: display_path.clone(),
                root_path: root_path.clone(),
                is_git_repo: true,
                default_branch: branch.as_ref().ok().cloned(),
                aggregated_bucket: WorkspaceBucket::Done,
                workspace_count: 0,
            });
            let workspace_id = workspace_id_for(&project.project_id, &root);
            let siblings = SqliteStore::workspaces_for_project(conn, &project.project_id)
                .map_err(internal_err)?;
            // 查找顺序：本版身份键 → 旧版身份键（旧库行）→ 同一项目的本地工作区
            // （8.3 / verbatim / 大小写敏感卷别名等「同一文件对象不同写法」）。
            let legacy_id =
                legacy_workspace_id_for(&project.project_id, Path::new(&project.root_path));
            let existing = siblings
                .iter()
                .find(|workspace| workspace.workspace_id == workspace_id)
                .or_else(|| {
                    siblings
                        .iter()
                        .find(|workspace| workspace.workspace_id == legacy_id)
                })
                .or_else(|| {
                    siblings
                        .iter()
                        .find(|workspace| same_project_workspace(workspace, &project.project_id))
                });
            let mut workspace = if let Some(workspace) = existing {
                workspace.clone()
            } else {
                WorkspaceSummary {
                    workspace_id,
                    project_id: project.project_id.clone(),
                    project_name: name.clone(),
                    display_path: display_path.clone(),
                    branch: String::new(),
                    isolation: WorkspaceIsolation::Local,
                    agent_id: default_agent,
                    model_id: default_model,
                    bucket: WorkspaceBucket::Done,
                    summary: String::new(),
                    diff_stat: String::new(),
                    label: None,
                    archived: false,
                    needs_recovery: false,
                    recovery_reason: None,
                    updated_at: now,
                }
            };
            workspace.project_name = name;
            workspace.display_path = display_path.clone();
            match branch {
                Ok(value) => {
                    workspace.branch.clone_from(&value);
                    workspace.needs_recovery = false;
                    workspace.recovery_reason = None;
                    project.default_branch.get_or_insert(value);
                }
                Err(reason) => {
                    workspace.branch.clear();
                    workspace.needs_recovery = true;
                    workspace.recovery_reason = Some(format!("无法读取当前分支：{reason}"));
                }
            }
            workspace.archived = false;
            workspace.updated_at = now;
            if let Some(label) = label {
                workspace.label = Some(label);
            }
            SqliteStore::write_workspace(conn, &workspace).map_err(internal_err)?;
            project.is_git_repo = true;
            project.display_path = display_path;
            refresh_project(conn, &mut project)?;
            // 故障注入点：行已写入、事件未写入。
            self.registry_commit_probe()?;
            for event in [
                DaemonEvent::WorkspaceUpdated(workspace.clone()),
                DaemonEvent::ProjectUpdated(project),
            ] {
                events.push(SqliteStore::write_event(conn, &event).map_err(internal_err)?);
            }
            Ok(RpcResultData::WorkspaceOpened(workspace))
        })
    }

    /// 移除工作区登记，保留依赖数据和宿主磁盘上的仓库。
    pub(super) fn forget_workspace(
        &self,
        workspace_id: &str,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate
            .require(DaemonFeature::WorkspaceRegistry)?;
        // 锁序铁律（R2 阻断 1）：`workspace_lifecycle` → 活动对象快照 → (`order` + SQLite)。
        //
        // 脚本线程会「持 `ScriptRun::lifecycle` 下发事件 → 取 `order`」，因此**绝不能**
        // 在持有 `order`（写事务闭包）时再去取 `lifecycle`；那是最典型的 ABBA。
        // 活动对象快照必须在事务外采集，事务内只做条件判断 + 写。
        let _lifecycle = self
            .workspace_lifecycle
            .lock()
            .map_err(|_| lock_err("workspace_lifecycle"))?;
        // `workspace_lifecycle` 同时被会话创建 / 脚本运行 / 终端打开持有，
        // 因此快照与随后的事务之间不会有人“插队”启动新的活动对象。
        let activity = self.workspace_activity_snapshot(workspace_id);
        // 事务外固定复核视图与最新作品/模型目录代次，进入事件顺序锁后不再反取任何一把锁。
        let snapshot_guard = self.lock_snapshot()?;
        let seed = snapshot_guard.seed();
        self.event_bus.registry_transaction(|conn, events| {
            let workspace = SqliteStore::read_workspace(conn, workspace_id)
                .map_err(internal_err)?
                .ok_or_else(|| {
                    ActionableError::new(
                        ErrorCode::NotFound,
                        "要移除的工作区不存在",
                        "本次未删除任何记录，也没有下发事件",
                        "请刷新工作区列表",
                    )
                })?;
            if workspace.workspace_id.starts_with("worktree:")
                || matches!(workspace.isolation, WorkspaceIsolation::Worktree { .. })
            {
                return Err(ActionableError::new(
                    ErrorCode::SafetyRedlineBlocked,
                    "受控 Worktree 工作区不能在此移除",
                    "本次未删除任何记录，Git 注册与检出状态保持原样",
                    "请使用宿主 Worktree 撤销入口回收该工作区",
                ));
            }
            // 阻断 6 + R2 阻断 1：普通工作区只要仍挂着活动对象就显式拒绝；
            // 活动脚本/终端数量在**事务外**已采集（见 `workspace_activity_snapshot`），
            // 这里只做条件判断，避免在持有事件顺序锁时去取脚本生命周期锁。
            let mut blockers: Vec<String> = Vec::new();
            if SqliteStore::workspace_has_sessions(conn, workspace_id).map_err(internal_err)? {
                blockers.push("进行中的会话".to_owned());
            }
            if activity.script_runs > 0 {
                blockers.push(format!("{} 个运行中的受管脚本", activity.script_runs));
            }
            if activity.pty_sessions > 0 {
                blockers.push(format!("{} 个活动终端会话", activity.pty_sessions));
            }
            if !blockers.is_empty() {
                return Err(ActionableError::new(
                    ErrorCode::Conflict,
                    format!("工作区仍绑定活动对象：{}", blockers.join("、")),
                    "保留工作区登记及其全部依赖记录，本次没有删除任何行，也没有下发事件",
                    "请先结束这些会话 / 脚本 / 终端，再重新移除该工作区",
                )
                .with_diagnostic(format!("blockers={}", blockers.len())));
            }
            SqliteStore::delete_workspace(conn, workspace_id).map_err(internal_err)?;
            let project_id = &workspace.project_id;
            SqliteStore::delete_empty_project(conn, project_id).map_err(internal_err)?;
            if let Some(mut project) =
                SqliteStore::read_project(conn, project_id).map_err(internal_err)?
            {
                refresh_project(conn, &mut project)?;
                events.push(
                    SqliteStore::write_event(conn, &DaemonEvent::ProjectUpdated(project))
                        .map_err(internal_err)?,
                );
            }
            let mut snapshot = SqliteStore::read_snapshot(conn, seed).map_err(internal_err)?;
            snapshot_guard.worktrees.apply(&mut snapshot);
            // 广播与落盘之前统一走外部安全投影；SQLite 内的原生续接 ID 保持原样。
            native_projection::redact_snapshot(&mut snapshot);
            // 故障注入点：行已删除、事件未写入。
            self.registry_commit_probe()?;
            events.push(
                SqliteStore::write_event(conn, &DaemonEvent::SnapshotSynced(snapshot))
                    .map_err(internal_err)?,
            );
            Ok(RpcResultData::Ack)
        })
    }

    /// 采集工作区的活动对象数量（脚本运行数 / 活动终端数）。
    ///
    /// **只能在进入写事务、且未持有事件顺序锁 `order` 时调用。**
    /// 锁序：`workspace_lifecycle` → `ScriptRun::lifecycle` / `PtyTable::state`；
    /// 脚本线程的反向路径是「`ScriptRun::lifecycle` → `order`」，两者只会在
    /// 「先 `order` 再 `lifecycle`」时形成环，本函数永远不会特 `order`，因此不成环。
    pub(super) fn workspace_activity_snapshot(&self, workspace_id: &str) -> WorkspaceActivity {
        WorkspaceActivity {
            script_runs: self
                .domain
                .scripts
                .runner()
                .active_runs_for_workspace(workspace_id),
            pty_sessions: self.domain.pty.live_sessions_for_workspace(workspace_id),
        }
    }

    /// 新工作区的默认 `agent_id` / `model_id`：与 `CreateSession` 共用同一套兜底规则
    /// （`reconcile` 对缺省模型的回退），不在此硬编码任何模型号。
    fn default_capability_pair(&self) -> Result<(String, String), ActionableError> {
        let agent_id = default_agent_catalog()
            .into_iter()
            .next()
            .map(|descriptor| descriptor.agent_id)
            .ok_or_else(|| {
                ActionableError::new(
                    ErrorCode::InternalError,
                    "守护进程缺少默认代理目录",
                    "本次未登记任何项目或工作区，也没有下发事件",
                    "请升级守护进程：这是内置能力目录缺陷",
                )
            })?;
        let outcome = {
            let orchestrator = self.orchestrator.lock().map_err(|_| {
                ActionableError::new(
                    ErrorCode::InternalError,
                    "代理编排状态不可用",
                    "本次未登记任何项目或工作区，也没有下发事件",
                    "请重试；若持续失败请查看守护进程诊断日志",
                )
            })?;
            orchestrator.reconcile(ReconcileRequest {
                agent_id,
                current_model: None,
                current_perm: None,
                current_thinking: None,
                current_behavior: ActiveTurnBehavior::Queue,
            })
        };
        Ok((outcome.agent_id, outcome.model))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 分隔符与尾部斜杠归一在所有平台成立；反斜杠与大小写折叠按原生口径。
    ///
    /// 用 `PathBuf::from("root").join("repo")` 构造，不写盘符：盘符在 Unix 上
    /// 只是一个普通组件，写成 `F:\\…` 会把 Windows 语义硬编码进跨平台用例。
    #[test]
    fn identity_key_follows_native_path_semantics() {
        let base = PathBuf::from("root").join("repo");
        let base_key = identity_key(&base);
        assert_eq!(
            identity_key(Path::new(&format!("{}/", base.display()))),
            base_key,
            "尾部斜杠不得产生不同身份"
        );

        #[cfg(any(windows, target_os = "macos"))]
        {
            // Windows（NTFS）与 macOS（APFS）默认大小写不敏感：大小写差异不得拆成两个身份。
            #[cfg(windows)]
            assert_eq!(
                identity_key(Path::new("root\\repo")),
                base_key,
                "Windows 上反斜杠与斜杠必须归一"
            );
            assert_eq!(
                identity_key(Path::new("ROOT/Repo")),
                base_key,
                "默认大小写不敏感的宿主上，大小写差异不得产生不同身份"
            );
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            // 其他 Unix：`\\` 是合法文件名字符，不得当分隔符；大小写敏感，不折叠。
            assert_ne!(
                identity_key(Path::new("root\\repo")),
                base_key,
                "Unix 上反斜杠是合法组件字符，不得当成目录分隔符"
            );
            assert_ne!(
                identity_key(Path::new("ROOT/Repo")),
                base_key,
                "大小写敏感的 Unix 上，大小写差异必须是不同身份"
            );
        }
    }

    #[test]
    fn workspace_id_is_stable_and_label_independent() {
        let base = PathBuf::from("root").join("repo");
        let project_id = project_id_for(&base);
        let first = workspace_id_for(&project_id, &base);

        // 尾部斜杠写法不得改变身份（跨平台）。
        assert_eq!(
            workspace_id_for(&project_id, Path::new(&format!("{}/", base.display()))),
            first,
            "尾部斜杠不得产生新工作区 id"
        );
        assert!(first.starts_with(WORKSPACE_ID_PREFIX));
        assert_eq!(first.len(), WORKSPACE_ID_PREFIX.len() + ID_HEX_LEN);
        assert_ne!(
            first,
            workspace_id_for(&project_id, &PathBuf::from("root").join("other")),
            "不同路径必须是不同工作区"
        );

        #[cfg(any(windows, target_os = "macos"))]
        assert_eq!(
            workspace_id_for(&project_id, Path::new("ROOT/REPO")),
            first,
            "默认大小写不敏感的宿主上，大小写差异不得产生新工作区 id"
        );
        #[cfg(not(any(windows, target_os = "macos")))]
        assert_ne!(
            workspace_id_for(&project_id, Path::new("root/REPO")),
            first,
            "大小写敏感的 Unix 上，大小写差异必须是不同工作区"
        );

        // `label` 不参与派生：`workspace_id_for` 的入参只有 `(project_id, 路径)`，
        // 因此同一路径配不同 label 必然得到同一 id；端到端行为见
        // `tests/workspace_registry.rs::reopening_the_same_path_is_idempotent`。
        assert_eq!(
            normalize_label(Some("我的仓库".to_owned())),
            Some("我的仓库".to_owned())
        );
        assert_eq!(workspace_id_for(&project_id, &base), first);
    }

    #[test]
    fn project_id_is_derived_from_the_canonical_root_only() {
        let base = PathBuf::from("root").join("repo");
        let a = project_id_for(&base);
        let b = project_id_for(Path::new(&format!("{}/", base.display())));
        let c = project_id_for(&PathBuf::from("root").join("repo2"));
        assert_eq!(a, b, "尾部斜杠不得改变项目身份");
        assert_ne!(a, c, "不同目录必须是不同项目");
        assert!(a.starts_with(PROJECT_ID_PREFIX));
        assert_eq!(a.len(), PROJECT_ID_PREFIX.len() + ID_HEX_LEN);
    }

    #[test]
    fn normalize_label_drops_blank_values() {
        assert_eq!(normalize_label(None), None);
        assert_eq!(normalize_label(Some("   ".to_owned())), None);
        assert_eq!(
            normalize_label(Some("  我的仓库 ".to_owned())),
            Some("我的仓库".to_owned())
        );
    }

    #[test]
    fn redact_home_never_leaks_the_login_name() {
        let Some(home) = home_dir() else {
            return;
        };
        let rendered = redact_home(&home.join("projects").join("soxu"));
        assert!(rendered.starts_with('~'), "主目录前缀必须折叠为 ~");
        assert!(
            !rendered.contains(&*home.to_string_lossy()),
            "不得输出真实主目录"
        );
    }

    /// CI 回归：`USERPROFILE` 是长名（`C:\Users\runneradmin`），而 temp 目录
    /// 可能带 8.3 短名（`C:/Users/RUNNER~1/…`）。已存在目录必须能折叠，
    /// 否则登录名变形会泄到 `display_path`。
    #[test]
    fn redact_home_folds_existing_directory_under_home() {
        let Some(home) = home_dir() else {
            return;
        };
        let Ok(dir) = tempfile::Builder::new()
            .prefix("soxu-redact-")
            .tempdir_in(&home)
        else {
            return;
        };
        let rendered = redact_home(dir.path());
        assert!(rendered.starts_with('~'), "已存在目录必须折叠：{rendered}");
        assert!(
            !rendered.contains(&*home.to_string_lossy()),
            "不得输出真实主目录：{rendered}"
        );
        assert!(
            !rendered.contains('~') || !rendered.contains("~1"),
            "不得输出 8.3 短名：{rendered}"
        );
    }

    #[test]
    fn project_name_falls_back_to_redacted_path() {
        let Some(home) = home_dir() else {
            return;
        };
        let name = project_name(&home);
        assert!(!name.contains(&*home.to_string_lossy()));
    }

    /// 组件级匹配：兄弟目录（`home` 与 `homex`）不得被当成主目录前缀折叠掉。
    #[test]
    fn redact_home_never_folds_a_sibling_prefix() {
        let Some(home) = home_dir() else {
            return;
        };
        let Some(name) = home.file_name() else {
            return;
        };
        let Some(parent) = home.parent() else {
            return;
        };
        let sibling = parent.join(format!("{}x", name.to_string_lossy()));
        let rendered = redact_home(&sibling.join("repo"));
        assert!(
            !rendered.starts_with("~/"),
            "`{}` 不是主目录的子路径，不得折叠为 ~: {rendered}",
            sibling.display()
        );
    }

    /// 预算已耗尽时必须在 **spawn 之前** 降级：不得启动任何子进程。
    ///
    /// 用真实 Git 的 `init --bare <dir>` 作为诱饵：只要它真被拉起，就会在夹具目录里
    /// 留下仓库目录，因此「目录不存在」就是「从未 spawn」的可观测证据。
    #[test]
    fn expired_budget_never_spawns_a_git_child() {
        let git = GitProbe::discover().expect("夹具依赖本机 Git");
        let fixture = tempfile::TempDir::new().expect("建立夹具目录");
        let marker = fixture.path().join("marker-repo");
        let marker_text = marker.to_string_lossy().into_owned();
        let started = Instant::now();
        let outcome = run_bounded_git_with(
            git.program(),
            fixture.path(),
            &["init", "--bare", &marker_text],
            started
                .checked_sub(Duration::from_secs(1))
                .unwrap_or(started),
        );
        assert!(outcome.is_none(), "预算耗尽后不得返回任何 Git 输出");
        assert!(
            !marker.exists(),
            "预算耗尽时不得 spawn 子进程（诱饵产物出现了）"
        );
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "预算耗尽后必须立即降级"
        );
    }

    /// 预算在运行中耗尽：必须返回 `None`，且不得把子进程留到 30 秒后。
    #[test]
    fn budget_exhaustion_reaps_the_child_instead_of_leaking_it() {
        // 跨平台选一个会睡很久的系统命令：能立即返回就证明 kill + wait 生效。
        #[cfg(windows)]
        let (program, args) = (Path::new("ping"), vec!["-n", "30", "127.0.0.1"]);
        #[cfg(not(windows))]
        let (program, args) = (Path::new("sleep"), vec!["30"]);
        let started = Instant::now();
        let outcome = run_bounded_git_with(
            program,
            Path::new("."),
            &args,
            started + Duration::from_millis(300),
        );
        assert!(outcome.is_none(), "超预算的子命令必须按失败降级");
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "超预算必须回收子进程并立即返回，实际耗时 {:?}",
            started.elapsed()
        );
    }

    /// Git 入口不可执行（桩）：必须 fail-closed 为四要素错误，而不是降级或 panic。
    #[test]
    fn unexecutable_git_program_fails_closed_with_actionable_error() {
        let fixture = tempfile::TempDir::new().expect("建立夹具目录");
        let root = fixture
            .path()
            .canonicalize()
            .unwrap_or_else(|_| fixture.path().to_path_buf());
        // 构造一个「看着像 Git 但不能执行」的入口：只满足 `GitProbe::new` 的形状要求。
        let bogus = root.join(if cfg!(windows) {
            "git-bogus.exe"
        } else {
            "git-bogus"
        });
        fs::write(&bogus, b"not a real executable").expect("写入桩文件");
        let probe = GitProbe::new(&bogus).expect("桩文件满足 GitProbe::new 的形状校验");

        let repo = root.join("repo");
        fs::create_dir_all(&repo).expect("建立目录");
        let directory = WorktreeDirectory::open(&repo).expect("目录链校验应通过");
        let error =
            verify_repository_with(&probe, &directory, Instant::now() + Duration::from_secs(3))
                .expect_err("不可执行的 Git 入口必须被拒");
        assert_eq!(error.code, ErrorCode::ValidationFailed, "{error:?}");
        assert!(!error.summary_zh.is_empty());
        assert!(!error.impact_scope_zh.is_empty());
        assert!(!error.remediation_zh.is_empty());
    }

    /// Git 完全不可用时的错误文案固定且可执行（PATH 缺失的等价验证）。
    #[test]
    fn missing_git_error_is_actionable() {
        let error = git_unavailable_err(&soxu_git::GitError::GitNotFound);
        assert_eq!(error.code, ErrorCode::ValidationFailed);
        assert!(error.summary_zh.contains("Git"));
        assert!(!error.impact_scope_zh.is_empty());
        assert!(error.remediation_zh.contains("PATH"));
        assert!(
            error
                .diagnostic_detail
                .as_deref()
                .is_some_and(|detail| detail.starts_with("git=")),
            "诊断只暴露 Git 错误，不暴露路径"
        );
    }

    /// 伪 `.git`（只有空目录）不得被当成真实仓库：Git 校验后返回可执行错误。
    #[test]
    fn fake_git_marker_is_rejected_by_real_git_probe() {
        let fixture = tempfile::TempDir::new().expect("建立夹具目录");
        let root = fixture
            .path()
            .canonicalize()
            .unwrap_or_else(|_| fixture.path().to_path_buf());
        fs::create_dir_all(root.join(".git")).expect("建立空 .git 目录");
        let directory = WorktreeDirectory::open(&root).expect("目录链校验应通过");
        let outcome = probe_repository(&directory);
        let error = match outcome {
            Err(error) => error,
            Ok(Ok(_)) => panic!("伪 .git 不得读到分支：空目录不是仓库"),
            Ok(Err(reason)) => panic!("伪 .git 必须在硬校验阶段被拒，实际降级为：{reason}"),
        };
        assert_eq!(error.code, ErrorCode::ValidationFailed, "{error:?}");
        assert!(!error.summary_zh.is_empty());
        assert!(!error.impact_scope_zh.is_empty());
        assert!(!error.remediation_zh.is_empty());
    }

    /// 非仓库目录（无 `.git`）：硬校验必须拒绝而不是降级为「待恢复」。
    #[test]
    fn plain_directory_is_rejected_by_real_git_probe() {
        let fixture = tempfile::TempDir::new().expect("建立夹具目录");
        let root = fixture
            .path()
            .canonicalize()
            .unwrap_or_else(|_| fixture.path().to_path_buf());
        let directory = WorktreeDirectory::open(&root).expect("目录链校验应通过");
        let error = match probe_repository(&directory) {
            Err(error) => error,
            other => panic!("非仓库目录必须被拒：{other:?}"),
        };
        assert_eq!(error.code, ErrorCode::ValidationFailed, "{error:?}");
        assert!(
            error.summary_zh.contains("Git"),
            "摘要必须点明 Git 仓库：{}",
            error.summary_zh
        );
    }
}

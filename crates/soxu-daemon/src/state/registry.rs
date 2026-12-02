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

use super::{DaemonState, internal_err};
use chrono::Utc;
use sha2::{Digest, Sha256};
use soxu_core::{ReconcileRequest, default_agent_catalog};
use soxu_magpie::{WorktreeContextError, WorktreeDirectory};
use soxu_protocol::{
    ActionableError, ActiveTurnBehavior, DaemonEvent, DaemonFeature, ErrorCode, ProjectSummary,
    RpcResultData, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
};
use std::fs;
use std::path::{Path, PathBuf};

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

/// 规范化路径键：统一分隔符、去掉尾部斜杠，并在 Windows 上折叠大小写。
///
/// 幂等键必须与用户输入的写法无关（`F:\Repo`、`f:/repo/`、`F:\Repo\` 视为同一工作区），
/// 因此折叠发生在派生身份之前。
#[must_use]
fn identity_key(path: &Path) -> String {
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

/// 把用户主目录前缀折叠为 `~`，满足 `ProjectSummary::display_path` 的脱敏契约。
#[must_use]
fn redact_home(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let Some(home) = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
    else {
        return raw;
    };
    let home_rendered = home.to_string_lossy().replace('\\', "/");
    let home_rendered = home_rendered.trim_end_matches('/');
    if home_rendered.is_empty() {
        return raw;
    }
    #[cfg(windows)]
    let (candidate, home_key) = (raw.to_lowercase(), home_rendered.to_lowercase());
    #[cfg(not(windows))]
    let (candidate, home_key) = (raw.clone(), home_rendered.to_owned());
    if candidate == home_key {
        return "~".to_owned();
    }
    for separator in ["/", ""] {
        let prefix = format!("{home_key}{separator}");
        if candidate.starts_with(&prefix) {
            let rest = &raw[prefix.len()..];
            return format!("~{separator}{rest}");
        }
    }
    raw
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

/// 纯文件读取当前分支：不派生 git 子进程，因此不存在超时挂起风险。
///
/// 支持三种布局：普通仓库（`.git` 目录）、worktree / submodule（`.git` 文件 + `gitdir:` 指针）、
/// detached HEAD。任何一步失败都返回中文原因，由调用方落 `needs_recovery`，绝不 panic。
fn read_branch(directory: &WorktreeDirectory) -> Result<String, String> {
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

impl DaemonState {
    /// `open_workspace`：打开（或重新打开）一个本地 Git 仓库目录作为工作区。
    ///
    /// 幂等语义：同一规范化路径永远命中同一 `workspace_id`；重复打开只刷新 `updated_at`
    /// 与（可选）`label`，**不**重置 `bucket` / `agent_id` / `model_id` / `summary` / `diff_stat`。
    /// 已归档的同路径工作区视为「重新打开」：`archived = false`，id 不变。
    pub(super) fn open_workspace(
        &self,
        path: &str,
        label: Option<String>,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate
            .require(DaemonFeature::WorkspaceRegistry)?;
        let directory = open_workspace_directory(path)?;
        let root = directory.path().to_path_buf();
        let project_id = project_id_for(&root);
        let workspace_id = workspace_id_for(&project_id, &root);
        let now = Utc::now();
        let label = normalize_label(label);

        let branch = read_branch(&directory);
        let sibling_project = self.store.get_project(&project_id).map_err(internal_err)?;
        let existing = self
            .store
            .get_workspace(&workspace_id)
            .map_err(internal_err)?;

        let display_path = redact_home(&root);
        let name = project_name(&root);
        let (branch_value, needs_recovery, recovery_reason) = match &branch {
            Ok(value) => (value.clone(), false, None),
            Err(reason) => (
                String::new(),
                true,
                Some(format!("无法读取当前分支：{reason}")),
            ),
        };

        let mut workspace = match existing {
            Some(workspace) => workspace,
            None => {
                let (agent_id, model_id) = self.default_capability_pair()?;
                WorkspaceSummary {
                    workspace_id: workspace_id.clone(),
                    project_id: project_id.clone(),
                    project_name: name.clone(),
                    display_path: display_path.clone(),
                    branch: branch_value.clone(),
                    isolation: WorkspaceIsolation::Local,
                    agent_id,
                    model_id,
                    bucket: WorkspaceBucket::Done,
                    summary: String::new(),
                    diff_stat: String::new(),
                    label: None,
                    archived: false,
                    needs_recovery: false,
                    recovery_reason: None,
                    updated_at: now,
                }
            }
        };
        workspace.project_name = name.clone();
        workspace.display_path = display_path.clone();
        workspace.branch = branch_value;
        workspace.needs_recovery = needs_recovery;
        workspace.recovery_reason = recovery_reason;
        // 已归档的同路径工作区视为「重新打开」，id 必须保持不变。
        workspace.archived = false;
        workspace.updated_at = now;
        if let Some(label) = label {
            workspace.label = Some(label);
        }
        self.persist_workspace(workspace.clone())?;

        // 项目行与工作区行必须同时一致：`workspace_count` / `aggregated_bucket` 不是快照期
        // 派生字段，落库后就按兄弟工作区重算，避免与 `workspaces` 表长期漂移。
        let mut project = sibling_project.unwrap_or_else(|| ProjectSummary {
            project_id: project_id.clone(),
            name: name.clone(),
            display_path: display_path.clone(),
            root_path: root.to_string_lossy().into_owned(),
            is_git_repo: true,
            default_branch: branch.as_ref().ok().cloned(),
            aggregated_bucket: WorkspaceBucket::Done,
            workspace_count: 0,
        });
        project.is_git_repo = true;
        if project.default_branch.is_none() {
            project.default_branch = branch.as_ref().ok().cloned();
        }
        let siblings = self
            .store
            .workspaces_for_project(&project_id)
            .map_err(internal_err)?;
        project.workspace_count = u32::try_from(siblings.len()).unwrap_or(u32::MAX);
        project.aggregated_bucket = soxu_core::project_aggregated_bucket(&siblings, &project_id);
        self.upsert_project(project)?;

        Ok(RpcResultData::WorkspaceOpened(workspace))
    }

    /// `forget_workspace`：移除工作区注册记录；项目下已无工作区时一并清理项目行。
    ///
    /// 受控 Worktree 工作区（`worktree:` id 或 `Worktree` 隔离）拒绝在此路径删除，
    /// 因为它们同时绑定宿主的 Git 注册与检出复核记录，必须走 Worktree 撤销流程。
    pub(super) fn forget_workspace(
        &self,
        workspace_id: &str,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate
            .require(DaemonFeature::WorkspaceRegistry)?;
        let workspace = self
            .store
            .get_workspace(workspace_id)
            .map_err(internal_err)?
            .ok_or_else(|| {
                ActionableError::new(
                    ErrorCode::NotFound,
                    "要移除的工作区不存在",
                    "本次未删除任何记录，也没有下发事件",
                    "请先刷新工作区列表，确认该工作区已被移除后重试",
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
        if !self
            .store
            .delete_workspace(workspace_id)
            .map_err(internal_err)?
        {
            return Err(ActionableError::new(
                ErrorCode::Conflict,
                "工作区在移除期间已被其他请求改写",
                "本次未删除任何记录，也没有下发事件",
                "请刷新工作区列表后重试",
            ));
        }

        let project_id = workspace.project_id;
        let remaining = self
            .store
            .workspaces_for_project(&project_id)
            .map_err(internal_err)?;
        if remaining.is_empty() {
            self.store
                .delete_project(&project_id)
                .map_err(internal_err)?;
        } else if let Some(mut project) =
            self.store.get_project(&project_id).map_err(internal_err)?
        {
            project.workspace_count = u32::try_from(remaining.len()).unwrap_or(u32::MAX);
            project.aggregated_bucket =
                soxu_core::project_aggregated_bucket(&remaining, &project_id);
            self.upsert_project(project)?;
        }

        // 既有事件枚举没有 Delete 变体；复用客户端已实现的整快照事件，避免线缆枚举扩容。
        self.emit(DaemonEvent::SnapshotSynced(self.snapshot()?))?;
        Ok(RpcResultData::Ack)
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

    #[test]
    fn identity_key_normalizes_separators_and_trailing_slashes() {
        let a = identity_key(Path::new("F:\\AI\\repo"));
        let b = identity_key(Path::new("F:/AI/repo/"));
        assert_eq!(a, b, "分隔符与尾部斜杠差异不得产生不同身份");
        assert_eq!(a, "F:/ai/repo".to_lowercase().replace('\\', "/"));
    }

    #[test]
    fn workspace_id_is_stable_and_label_independent() {
        let root = Path::new("F:\\AI\\repo");
        let project_id = project_id_for(root);
        let first = workspace_id_for(&project_id, root);
        let second = workspace_id_for(&project_id, Path::new("f:/ai/repo/"));
        assert_eq!(first, second);
        assert!(first.starts_with(WORKSPACE_ID_PREFIX));
        assert_eq!(first.len(), WORKSPACE_ID_PREFIX.len() + ID_HEX_LEN);
        assert_ne!(
            project_id,
            workspace_id_for(&project_id, Path::new("F:\\AI\\other"))
        );
    }

    #[test]
    fn project_id_is_derived_from_the_canonical_root_only() {
        let a = project_id_for(Path::new("F:\\AI\\repo"));
        let b = project_id_for(Path::new("F:/AI/repo/"));
        let c = project_id_for(Path::new("F:\\AI\\repo2"));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.starts_with(PROJECT_ID_PREFIX));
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
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from);
        let Some(home) = home else {
            return;
        };
        let rendered = redact_home(&home.join("projects").join("soxu"));
        assert!(rendered.starts_with('~'), "主目录前缀必须折叠为 ~");
        assert!(
            !rendered.contains(&*home.to_string_lossy()),
            "不得输出真实主目录"
        );
    }

    #[test]
    fn project_name_falls_back_to_redacted_path() {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from);
        let Some(home) = home else {
            return;
        };
        let name = project_name(&home);
        assert!(!name.contains(&*home.to_string_lossy()));
    }
}

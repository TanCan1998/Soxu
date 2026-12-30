//! 后端偏好解析：默认分支、Worktree 位置、共享 Cargo 目标目录与命令超时预算。
//!
//! 所有解析都是纯函数，便于守护进程各域在进入写入边界前统一取值；
//! 偏好值必须经过安全校验后才进入 Git 或子进程环境。

use soxu_protocol::{SoxuPreferences, WorktreeLocationMode};
use std::path::{Path, PathBuf};

/// 命令默认超时下界（秒）。
pub const COMMAND_TIMEOUT_MIN_SECS: u32 = 1;
/// 命令默认超时上界（秒）。
pub const COMMAND_TIMEOUT_MAX_SECS: u32 = 86_400;
/// 命令默认超时缺省值（秒）。
pub const COMMAND_TIMEOUT_DEFAULT_SECS: u32 = 120;

/// 将偏好中的命令超时收敛到安全区间；`0` 等越界值回退缺省值。
#[must_use]
pub fn effective_command_timeout_secs(preferences: &SoxuPreferences) -> u32 {
    if preferences.command_timeout_sec == 0 {
        COMMAND_TIMEOUT_DEFAULT_SECS
    } else {
        preferences
            .command_timeout_sec
            .clamp(COMMAND_TIMEOUT_MIN_SECS, COMMAND_TIMEOUT_MAX_SECS)
    }
}

/// 将偏好中的命令超时转换为 `Duration`。
#[must_use]
pub fn effective_command_timeout(preferences: &SoxuPreferences) -> std::time::Duration {
    std::time::Duration::from_secs(u64::from(effective_command_timeout_secs(preferences)))
}

/// 安全 Git ref 校验：拒绝选项注入、通配与畸形 ref。
///
/// 只做形态校验，不访问对象库；解析失败由调用方回退到下一候选。
#[must_use]
pub fn safe_git_ref(raw: &str) -> Option<String> {
    let value = raw.trim();
    if value.is_empty()
        || value.len() > 256
        || value.starts_with('-')
        || value.starts_with('/')
        || value.ends_with('/')
        || value.ends_with('.')
        || value.ends_with(".lock")
        || value.contains("..")
        || value.contains("//")
        || value.contains("@{")
        || value.contains('\\')
    {
        return None;
    }
    if value
        .chars()
        .any(|ch| ch.is_control() || ch.is_whitespace() || "~^:?*[\\".contains(ch))
    {
        return None;
    }
    if value
        .split('/')
        .any(|segment| segment.is_empty() || segment.starts_with('.') || segment.ends_with('.'))
    {
        return None;
    }
    Some(value.to_owned())
}

/// 按优先级给出默认分支候选：偏好 → 项目默认分支 → `HEAD`。
#[must_use]
pub fn default_branch_candidates(
    preferences: &SoxuPreferences,
    project_default: Option<&str>,
) -> Vec<String> {
    let mut candidates = Vec::with_capacity(3);
    if let Some(branch) = safe_git_ref(&preferences.default_branch) {
        candidates.push(branch);
    }
    if let Some(branch) = project_default.and_then(safe_git_ref)
        && !candidates.contains(&branch)
    {
        candidates.push(branch);
    }
    if !candidates.iter().any(|branch| branch == "HEAD") {
        candidates.push("HEAD".to_owned());
    }
    candidates
}

/// 首个合法默认分支（无任何候选时退化为 `HEAD`）。
#[must_use]
pub fn default_branch(preferences: &SoxuPreferences, project_default: Option<&str>) -> String {
    default_branch_candidates(preferences, project_default)
        .into_iter()
        .next()
        .unwrap_or_else(|| "HEAD".to_owned())
}

/// 共享 Cargo 目标目录：位于受控工作区根内，绝不逃逸出根目录。
///
/// 返回 `None` 表示偏好关闭或工作区根不满足可信目录前提。
#[must_use]
pub fn shared_cargo_target_dir(
    workspace_root: &Path,
    preferences: &SoxuPreferences,
) -> Option<PathBuf> {
    if !preferences.shared_cargo_target {
        return None;
    }
    shared_cargo_target_path(workspace_root)
}

/// 不依赖偏好开关的受控共享目标目录解析（受控 PTY/脚本在开关已判定后使用）。
#[must_use]
pub fn shared_cargo_target_path(workspace_root: &Path) -> Option<PathBuf> {
    if !workspace_root.is_absolute() {
        return None;
    }
    let root = std::fs::canonicalize(workspace_root).ok()?;
    if !root.is_dir() {
        return None;
    }
    // 对外返回普通原生路径（Windows 去掉 `\\?\` verbatim 前缀），边界仍用规范路径判定。
    let rendered_root = root.to_string_lossy();
    let display_root = PathBuf::from(
        rendered_root
            .strip_prefix(r"\\?\")
            .unwrap_or(&rendered_root),
    );
    let candidate = display_root.join(".soxu").join("cargo-target");
    if !candidate.starts_with(&display_root) {
        return None;
    }
    // 已存在的任何一级不得是符号链接逃逸；不存在时由 Cargo 在受控根内创建。
    if let Ok(meta) = std::fs::symlink_metadata(candidate.parent().unwrap_or(&candidate))
        && (!meta.is_dir() || is_link(&meta))
    {
        return None;
    }
    if candidate.exists() {
        let resolved = std::fs::canonicalize(&candidate).ok()?;
        if !resolved.starts_with(&root) {
            return None;
        }
        let resolved_text = resolved.to_string_lossy();
        return Some(PathBuf::from(
            resolved_text
                .strip_prefix(r"\\?\")
                .unwrap_or(&resolved_text),
        ));
    }
    Some(candidate)
}

/// 判断元数据是否表示符号链接/重解析点。
#[must_use]
pub fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}

/// Worktree 默认创建目录容器：`Sibling` 取源仓库父目录，`Central` 取中心根。
///
/// 返回容器目录后，具体目标目录名为 `container/<target_name>`；容器必须为绝对路径且
/// 通过目录边界校验，绝不接受逃逸出容器的目标名。
pub fn worktree_workspace_root(
    preferences: &SoxuPreferences,
    source_root: &Path,
    central_root: Option<&Path>,
) -> Result<PathBuf, &'static str> {
    if !source_root.is_absolute() {
        return Err("源工作树根必须是绝对路径");
    }
    let container = match preferences.worktree_location {
        WorktreeLocationMode::Sibling => source_root
            .parent()
            .filter(|parent| parent.is_absolute())
            .ok_or("源工作树根缺少可用的父目录")?
            .to_path_buf(),
        WorktreeLocationMode::Central => {
            let root = central_root.ok_or("缺少受控的中心 Worktree 根目录")?;
            if !root.is_absolute() {
                return Err("中心 Worktree 根目录必须是绝对路径");
            }
            root.to_path_buf()
        }
    };
    if container.exists() {
        let meta =
            std::fs::symlink_metadata(&container).map_err(|_| "Worktree 容器目录不可读取")?;
        if !meta.is_dir() || is_link(&meta) {
            return Err("Worktree 容器目录不是受控普通目录");
        }
    }
    Ok(container)
}

/// 校验 Worktree 目标目录名并返回最终目标路径（必须落在容器内）。
pub fn worktree_target_path(container: &Path, target_name: &str) -> Result<PathBuf, &'static str> {
    let valid = !target_name.is_empty()
        && target_name.len() <= 64
        && target_name != "."
        && target_name != ".."
        && !target_name.contains("..")
        && target_name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
        && target_name
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
        && !target_name.ends_with('-');
    if !valid {
        return Err("Worktree 目标目录名不合法");
    }
    let target = container.join(target_name);
    if !target.starts_with(container) {
        return Err("Worktree 目标目录越出受控容器");
    }
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_timeout_is_bounded_and_zero_falls_back() {
        let mut prefs = SoxuPreferences::default();
        assert_eq!(
            effective_command_timeout_secs(&prefs),
            COMMAND_TIMEOUT_DEFAULT_SECS
        );
        prefs.command_timeout_sec = 0;
        assert_eq!(
            effective_command_timeout_secs(&prefs),
            COMMAND_TIMEOUT_DEFAULT_SECS
        );
        prefs.command_timeout_sec = 1;
        assert_eq!(effective_command_timeout_secs(&prefs), 1);
        prefs.command_timeout_sec = u32::MAX;
        assert_eq!(
            effective_command_timeout_secs(&prefs),
            COMMAND_TIMEOUT_MAX_SECS
        );
        prefs.command_timeout_sec = 900;
        assert_eq!(effective_command_timeout_secs(&prefs), 900);
    }

    #[test]
    fn default_branch_validates_ref_and_falls_back() {
        let mut prefs = SoxuPreferences {
            default_branch: "refs/heads/main".to_owned(),
            ..SoxuPreferences::default()
        };
        assert_eq!(default_branch(&prefs, None), "refs/heads/main");
        for bad in [
            "--upload-pack=evil",
            "origin/../main",
            "a b",
            "refs/heads/a~1",
            "refs/heads/main.lock",
            "@{-1}",
        ] {
            prefs.default_branch = bad.to_owned();
            let resolved = default_branch(&prefs, Some("develop"));
            assert_eq!(resolved, "develop", "非法偏好必须回退项目默认分支：{bad}");
        }
        prefs.default_branch = "bad ref".to_owned();
        assert_eq!(default_branch(&prefs, Some("bad ref")), "HEAD");
    }

    #[test]
    fn shared_target_stays_inside_workspace_root() {
        let root = tempfile::tempdir().expect("临时工作区");
        let mut prefs = SoxuPreferences {
            shared_cargo_target: true,
            ..SoxuPreferences::default()
        };
        let target = shared_cargo_target_dir(root.path(), &prefs).expect("共享目标目录");
        let rendered_root = root.path().canonicalize().expect("规范根");
        let rendered_root = rendered_root.to_string_lossy();
        let stripped = rendered_root
            .strip_prefix(r"\\?\")
            .unwrap_or(&rendered_root);
        assert!(target.starts_with(stripped));
        prefs.shared_cargo_target = false;
        assert!(shared_cargo_target_dir(root.path(), &prefs).is_none());
    }

    #[test]
    fn worktree_location_respects_mode_and_boundary() {
        let root = tempfile::tempdir().expect("临时夹具");
        let source = root.path().join("repo");
        std::fs::create_dir_all(&source).expect("建立源目录");
        let central = root.path().join("central");
        std::fs::create_dir_all(&central).expect("建立中心目录");
        let mut prefs = SoxuPreferences {
            worktree_location: WorktreeLocationMode::Sibling,
            ..SoxuPreferences::default()
        };
        let sibling = worktree_workspace_root(&prefs, &source, Some(&central)).expect("兄弟模式");
        assert_eq!(sibling, root.path());
        prefs.worktree_location = WorktreeLocationMode::Central;
        let central_root =
            worktree_workspace_root(&prefs, &source, Some(&central)).expect("中心模式");
        assert_eq!(central_root, central);
        assert!(worktree_target_path(&central_root, "wt-1").is_ok());
        assert!(worktree_target_path(&central_root, "../escape").is_err());
    }
}

//! 壳层专用纯函数。

use super::*;
use crate::i18n::text::shell as copy;

/// 按协议上限把文本切成不超过 `max_bytes` 的片段（严格落在 UTF-8 字符边界）。
pub(super) fn chunk_input(text: &str, max_bytes: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut current = String::new();
    for ch in text.chars() {
        if !current.is_empty() && current.len() + ch.len_utf8() > max_bytes {
            chunks.push(std::mem::take(&mut current));
        }
        current.push(ch);
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

/// 离线偏好目录：`%LOCALAPPDATA%\Soxu` 一类系统应用数据目录，绝不写用户配置文件目录。
///
/// 以平台环境变量直接派生，不引入新的第三方依赖；目录不可用时不落盘。
pub(super) fn offline_data_dir() -> Option<std::path::PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(|home| std::path::PathBuf::from(home).join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(|home| std::path::PathBuf::from(home).join(".local/share"))
            })
    };
    base.map(|base| base.join("Soxu"))
}

/// 静态夹具不继承普通应用数据目录。旧预览包没有显式变量，只有约定的精确临时根。
pub(super) fn preview_preferences_dir(
    explicit: Option<std::path::PathBuf>,
    local: Option<std::path::PathBuf>,
    temp: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let root = match explicit {
        Some(path) => path,
        None => {
            local.filter(|dir| cfg!(windows) && *dir == temp.join("soxu-preview-r5/appdata"))?
        }
    };
    (root.is_absolute()
        && !root
            .components()
            .any(|c| c == std::path::Component::ParentDir))
    .then(|| root.join("Soxu"))
}

pub(super) fn unexpected_result_error() -> soxu_protocol::ActionableError {
    crate::daemon::transport_error(copy::UNEXPECTED_RPC_RESULT, copy::UNEXPECTED_RPC_HINT)
}

pub(super) fn validate_approval_decision(
    action: ApprovalResolutionKind,
    high_risk: bool,
    allow_session_permitted: bool,
    guidance_note: Option<&str>,
) -> Result<Option<String>, crate::i18n::LocalizedStr> {
    if action == ApprovalResolutionKind::AllowSession && (high_risk || !allow_session_permitted) {
        return Err(copy::APPROVAL_SESSION_BLOCKED);
    }
    let note = guidance_note
        .map(str::trim)
        .filter(|note| !note.is_empty())
        .map(str::to_owned);
    if action == ApprovalResolutionKind::RejectWithGuidance && note.is_none() {
        return Err(copy::APPROVAL_GUIDANCE_REQUIRED);
    }
    Ok(note)
}

/// 工作区级请求的权威目标裁决。
///
/// `selected` 是用户在左栏选中的工作区（`RevealWorkspace` 的选中），它是**唯一权威**：
/// 当前页签的会话若属于别的工作区，返回 `None` 表示「不得拿它的身份代答」；
/// 快速对话没有工作树，同样返回 `None`。
pub(super) fn session_workspace_pair(
    target: &soxu_protocol::SessionTarget,
    session_id: &str,
    selected: Option<&str>,
) -> Option<(String, String)> {
    let workspace_id = match target {
        soxu_protocol::SessionTarget::Workspace { workspace_id } => workspace_id.clone(),
        soxu_protocol::SessionTarget::QuickChat { .. } => return None,
    };
    if selected.is_some_and(|selected| selected != workspace_id) {
        return None;
    }
    Some((workspace_id, session_id.to_owned()))
}

/// 请求上下文所属的工作区（只有工作区级请求才带）。
pub(super) fn request_workspace(context: &RequestContext) -> Option<&str> {
    match context {
        RequestContext::DiffList { workspace_id, .. }
        | RequestContext::DiffReview { workspace_id, .. }
        | RequestContext::DirectoryListing { workspace_id, .. }
        | RequestContext::ScriptList { workspace_id }
        | RequestContext::CheckpointList { workspace_id, .. }
        | RequestContext::CheckpointCompare { workspace_id, .. } => Some(workspace_id.as_str()),
        _ => None,
    }
}

/// 上下文是否已不属于当前权威工作区：陈旧响应一律丢弃，不写回视图。
pub(super) fn request_is_stale(context: &RequestContext, current: Option<&str>) -> bool {
    request_workspace(context).is_some_and(|workspace_id| current != Some(workspace_id))
}

/// 请求绑定的会话（检查点两类必须绑定会话）。
pub(super) fn request_session(context: &RequestContext) -> Option<&str> {
    match context {
        RequestContext::CheckpointList { session_id, .. }
        | RequestContext::CheckpointCompare { session_id, .. } => Some(session_id.as_str()),
        _ => None,
    }
}

/// 检查点两类请求是否仍属于当前工作区、会话与检查点作用域。
pub(super) fn checkpoint_request_is_stale(
    context: &RequestContext,
    active: Option<&(String, String)>,
    scope: Option<&(String, String)>,
) -> bool {
    let Some((workspace, session)) = scope else {
        return true;
    };
    active != scope
        || request_workspace(context) != Some(workspace.as_str())
        || request_session(context) != Some(session.as_str())
}

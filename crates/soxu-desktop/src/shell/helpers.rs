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

impl WorkbenchShell {
    pub(super) fn copy_text_and_toast(
        &mut self,
        text: String,
        toast_key: &'static str,
        cx: &mut Context<Self>,
    ) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.toasts_push_ui(
            ToastLevel::Info,
            crate::i18n::LocalizedSource::new(toast_key),
            None,
            cx,
        );
    }

    pub(super) fn open_checkpoint_preview(
        &mut self,
        checkpoint_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toasts_push_ui(
            ToastLevel::Info,
            copy::checkpoint_rewind_source(checkpoint_id.clone()),
            Some(crate::i18n::LocalizedSource::from_localized(
                copy::REWIND_PREVIEW_ONLY,
            )),
            cx,
        );
        self.dispatch_workbench(
            WorkbenchAction::OpenModal(crate::modals::ModalKind::Rewind),
            window,
            cx,
        );
        self.dispatch_workbench(
            WorkbenchAction::RevealCheckpointDiff { checkpoint_id },
            window,
            cx,
        );
    }

    pub(super) fn open_markdown_link(
        &mut self,
        target: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::right_panel::RightPanelTab;
        use crate::timeline::link::{LinkTarget, parse_link};
        match parse_link(&target) {
            LinkTarget::External => self.toasts_push_ui(
                ToastLevel::Info,
                crate::i18n::LocalizedSource::new("timeline.open_link_external"),
                None,
                cx,
            ),
            LinkTarget::Unsupported => {}
            LinkTarget::File(link) => {
                self.state.inspector.visible = true;
                // 只读检查 Diff 列表：命中后统一交给 `RevealDiff` 完整链路
                // （`select` + `begin_review` + `LoadDiffReview`），绝不先预置
                // `PatchState::Loading`，否则 `reveal_diff` 会因补丁“非 Idle”跳过请求。
                let in_diff = self
                    .state
                    .right_panel
                    .diff
                    .files
                    .iter()
                    .any(|file| file.path() == link.path);
                if in_diff {
                    self.dispatch_workbench(
                        WorkbenchAction::RevealDiff {
                            path: Some(link.path.clone()),
                        },
                        window,
                        cx,
                    );
                    self.toast_file_located(&link, cx);
                } else {
                    // 窄屏布局下右栏以抽屉呈现：切到 Files 时同步打开右抽屉。
                    let narrow = !matches!(
                        self.current_plan().inspector,
                        crate::layout::PanelVisibility::Docked
                    );
                    if narrow && !self.state.overlay.right_drawer_open() {
                        self.state
                            .overlay
                            .toggle_right_drawer(crate::ui::overlay::FocusReturn::InspectorToggle);
                    }
                    self.dispatch_workbench(
                        WorkbenchAction::ActivateRightPanelTab(RightPanelTab::Files),
                        window,
                        cx,
                    );
                    self.dispatch_workbench(
                        WorkbenchAction::SetFileFilter(link.path.clone()),
                        window,
                        cx,
                    );
                    let rows = self.state.right_panel.file_rows();
                    if let Some(index) = rows.iter().position(|row| row.path == link.path) {
                        self.state.right_panel.file_selected = Some(index);
                    }
                    let found = self
                        .state
                        .right_panel
                        .visible_file_paths()
                        .iter()
                        .any(|path| path == &link.path);
                    if found {
                        self.toast_file_located(&link, cx);
                    } else {
                        self.toasts_push_ui(
                            ToastLevel::Warning,
                            crate::i18n::LocalizedSource::new("timeline.file_not_found"),
                            Some(
                                crate::i18n::LocalizedSource::new("timeline.file_not_found_hint")
                                    .with_raw("path", link.path.clone()),
                            ),
                            cx,
                        );
                    }
                }
                self.publish_right_panel(cx);
                cx.notify();
            }
        }
    }

    fn toast_file_located(
        &mut self,
        link: &crate::timeline::link::FileLink,
        cx: &mut Context<Self>,
    ) {
        let location = match (link.line, link.column) {
            (Some(line), Some(column)) => format!("{line}:{column}"),
            (Some(line), None) => line.to_string(),
            (None, _) => String::new(),
        };
        let target = if location.is_empty() {
            link.path.clone()
        } else {
            format!("{}:{location}", link.path)
        };
        let title =
            crate::i18n::LocalizedSource::new("timeline.file_located").with_raw("target", target);
        let detail = link.line.map(|_| {
            crate::i18n::LocalizedSource::new("timeline.file_located_line")
                .with_raw("line", location)
        });
        self.toasts_push_ui(ToastLevel::Info, title, detail, cx);
    }
}

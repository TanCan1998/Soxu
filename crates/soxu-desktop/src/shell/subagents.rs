//! 子代理委派轨道：当前会话存在活跃/关联子代理时才展开。

use gpui::{ClickEvent, Context, Div, ParentElement, Styled, div, prelude::*, px};

use crate::ui::views::WorkbenchHost;
use soxu_ui::components::{Badge, BadgeTone};
use soxu_ui::{Icon, sp};

use crate::shell::WorkbenchShell;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

impl WorkbenchShell {
    /// 当前会话的子代理轨道；无关联子代理时返回 `None`（不占高度）。
    pub(super) fn subagent_rail(&self, palette: &Palette, cx: &mut Context<Self>) -> Option<Div> {
        let tab = self.state.tabs.active_id()?.to_owned();
        let session_id = self
            .chat_sessions
            .get(&tab)
            .cloned()
            .unwrap_or_else(|| tab.clone());
        let snapshot = self.daemon.projection.snapshot()?;
        let subagents: Vec<_> = snapshot
            .subagents
            .iter()
            .filter(|subagent| subagent.parent_session_id == session_id)
            .cloned()
            .collect();
        if subagents.is_empty() {
            return None;
        }
        let mut rail = div()
            .debug_selector(|| "workbench-subagent-rail".into())
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .h(px(32.0))
            .flex_shrink_0()
            .px(px(spacing::SPACE_3_PX))
            .bg(palette.surface_sidebar)
            .border_b_1()
            .border_color(palette.border_hairline)
            .text_size(sp(typography::TEXT_CAPTION_PX))
            .text_color(palette.text_tertiary)
            .child(crate::i18n::text::SUBAGENT_RAIL);
        for (index, subagent) in subagents.into_iter().enumerate() {
            let tone = match subagent.status {
                soxu_protocol::SubagentStatus::Failed => BadgeTone::Danger,
                soxu_protocol::SubagentStatus::NeedsInput => BadgeTone::Warning,
                soxu_protocol::SubagentStatus::Completed => BadgeTone::Success,
                soxu_protocol::SubagentStatus::Running
                | soxu_protocol::SubagentStatus::Cancelled => BadgeTone::Accent,
            };
            let detached = subagent.detached_session_id.is_some();
            let id = subagent.subagent_id.clone();
            let mut chip = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_1_PX))
                .child(Badge::new(subagent.agent_id.clone(), tone))
                .child(
                    div()
                        .max_w(px(sizing::TOUCH_HIT_MIN_PX * 4.0))
                        .overflow_hidden()
                        .text_color(palette.text_secondary)
                        .child(subagent.task_title.clone()),
                );
            if !detached {
                chip = chip.child(
                    div()
                        .id(("subagent-detach", index))
                        .flex_none()
                        .cursor_pointer()
                        .aria_label(crate::i18n::text::DETACH_LABEL)
                        .child(Icon::ExternalLink.render(12.0, palette.text_tertiary))
                        .on_click(cx.listener(
                            move |shell: &mut Self, _: &ClickEvent, window, cx| {
                                shell.dispatch_workbench(
                                    WorkbenchAction::DetachSubagent(id.clone()),
                                    window,
                                    cx,
                                );
                            },
                        )),
                );
            }
            rail = rail.child(chip);
        }
        Some(rail)
    }
}

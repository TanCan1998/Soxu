//! 权限审批卡渲染：四边等宽 `1px` 描边、风险横幅与 `200ms` 消解坍缩。

use gpui::prelude::*;
use gpui::{Div, Hsla, Window, div, px};
use soxu_ui::a11y::A11yExt;
use soxu_ui::assets::Icon;

use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::gate::{self, ApprovalRisk};
use crate::timeline::model::{ApprovalTarget, TimelineRow, TimelineRowTarget};
use crate::timeline::text;

use super::TimelineView;
use super::widgets::{activate, card_button};
impl TimelineView {
    /// 审批卡：常规琥珀 / 高危绯红，**四边等宽 `1px` 细描边**（禁止左侧加宽色带）。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn approval_card(
        &mut self,
        window: &mut Window,
        row: &TimelineRow,
        expanded: bool,
        target: &ApprovalTarget,
        _accent: &Hsla,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let approval_id = target.approval_id.clone();
        let risk = if target.high_risk {
            ApprovalRisk::DestructiveRedline
        } else {
            ApprovalRisk::Routine
        };
        let border = crate::theme::gpui_colors::solid_hsla(if palette.is_dark {
            risk.dark_border_token()
        } else {
            risk.light_border_token()
        });

        if let Some(audit) = &target.audit {
            return self.audit_row(window, row, &approval_id, audit, border, palette, cx);
        }

        let ui = self
            .approval_ui
            .get(&approval_id)
            .cloned()
            .unwrap_or_default();
        let pending = ui.pending;
        let pending_action = ui.pending_action;
        let row_id = row.id;
        let head_key = format!("approval-head:{approval_id}");
        let head_focus = self.focus_for(&head_key, cx);
        let header = div()
            .id(("approval-head", row_id as usize))
            .a11y_button(row.title.clone())
            .aria_expanded(expanded)
            .track_focus(&head_focus)
            .tab_index(0)
            .tab_stop(true)
            .focus_visible(|style| style.border_1().border_color(palette.border_focus_ring))
            .flex()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .h(px(crate::timeline::model::TOOL_CARD_FOLDED_HEIGHT_PX))
            .cursor_pointer()
            .hover(|style| style.bg(palette.interaction_hover))
            .child(Icon::ShieldAlert.render(14.0, border).flex_none())
            .child(row.title.clone());
        let header = activate(header, cx, move |this, _, cx| {
            this.toggle_row(row_id);
            cx.notify();
        });

        let mut card = div()
            .flex()
            .flex_col()
            .w_full()
            .bg(palette.surface_card)
            .rounded(px(radius::RADIUS_MD_PX))
            .border_1()
            .border_color(border)
            .px(px(spacing::SPACE_3_PX))
            .py(px(spacing::SPACE_2_PX))
            .child(header);

        if !expanded {
            return card;
        }

        if target.high_risk {
            card = card.child(
                div()
                    .mb(px(spacing::SPACE_2_PX))
                    .px(px(spacing::SPACE_2_PX))
                    .py(px(spacing::SPACE_1_PX))
                    .rounded(px(radius::RADIUS_XS_PX))
                    .bg(palette.surface_card_muted)
                    .border_1()
                    .border_color(palette.semantic_danger)
                    .text_size(px(crate::timeline::geometry::TEXT_LABEL_PX))
                    .text_color(palette.semantic_danger)
                    .child(text::REDLINE_BANNER),
            );
        }

        card = card
            .child(
                soxu_ui::scrollbar::ScrollArea::new(
                    ("approval-command-area", row_id as usize),
                    div()
                        .id("approval-command-content")
                        .p(px(spacing::SPACE_2_PX))
                        .rounded(px(radius::RADIUS_XS_PX))
                        .bg(palette.surface_canvas)
                        .font_family(crate::font::FontConfig::default().effective_code_family())
                        .text_size(px(crate::timeline::geometry::TEXT_LABEL_PX))
                        .text_color(palette.text_primary)
                        .child(target.command.clone()),
                )
                .max_height(px(gate::DETAIL_MAX_HEIGHT_PX)),
            )
            .child(
                div()
                    .mt(px(spacing::SPACE_2_PX))
                    .flex()
                    .flex_wrap()
                    .gap(px(spacing::SPACE_2_PX))
                    .text_size(px(crate::timeline::geometry::TEXT_CAPTION_PX))
                    .text_color(palette.text_tertiary)
                    .child(text::approval_workspace(&target.branch))
                    .child(text::approval_source(&target.source))
                    .child(target.created_at.clone()),
            );

        if !target.warning.trim().is_empty() {
            card = card.child(
                div()
                    .mt(px(spacing::SPACE_1_PX))
                    .text_size(px(crate::timeline::geometry::TEXT_LABEL_PX))
                    .text_color(palette.text_secondary)
                    .child(target.warning.clone()),
            );
        }
        if let Some(error) = &ui.error {
            card = card.child(
                div()
                    .mt(px(spacing::SPACE_2_PX))
                    .text_size(px(crate::timeline::geometry::TEXT_LABEL_PX))
                    .text_color(palette.semantic_danger)
                    .child(error.clone()),
            );
        }

        let guidance_key = format!("approval-guidance:{approval_id}");
        let guidance_field =
            self.text_field_for(&guidance_key, text::APPROVAL_GUIDANCE_PLACEHOLDER, cx);

        if ui.guidance_open {
            let guidance_selector = approval_id.clone();
            card = card.child(
                div()
                    .id("approval-guidance-field")
                    .debug_selector(move || format!("approval-guidance:{guidance_selector}"))
                    .mt(px(spacing::SPACE_2_PX))
                    .px(px(spacing::SPACE_2_PX))
                    .py(px(spacing::SPACE_1_PX))
                    .rounded(px(radius::RADIUS_XS_PX))
                    .border_1()
                    .border_color(palette.border_strong)
                    .bg(palette.surface_canvas)
                    .child(guidance_field.clone()),
            );
        }

        let mut actions = div()
            .mt(px(spacing::SPACE_2_PX))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(spacing::SPACE_2_PX));

        let reject_key = format!("approval-reject:{approval_id}");
        let reject_focus = self.focus_for(&reject_key, cx);
        let reject_rank = if target.high_risk { 0 } else { 2 };
        let reject_selector = approval_id.clone();
        let reject = card_button(
            ("approval-reject", row_id as usize),
            if pending_action == Some(soxu_protocol::ApprovalResolutionKind::RejectWithGuidance) {
                text::APPROVAL_REJECT_PENDING
            } else if ui.guidance_open {
                text::APPROVAL_REJECT_FOLD
            } else {
                text::APPROVAL_REJECT
            },
            !pending,
            false,
            true,
            reject_rank,
            &reject_focus,
            palette,
        )
        .debug_selector(move || format!("approval-reject:{reject_selector}"));
        let reject_id = approval_id.clone();
        // 高危红线：默认键盘焦点落在「拒绝并指导修改」，避免 Enter 意外批准。
        if target.high_risk
            && expanded
            && !pending
            && !self.approval_focus_attempted.contains(&approval_id)
        {
            self.approval_focus_attempted.insert(approval_id.clone());
            let focus = reject_focus.clone();
            let id = approval_id.clone();
            let weak = cx.weak_entity();
            window.on_next_frame(move |window, _cx| {
                let weak = weak.clone();
                let focus = focus.clone();
                let id = id.clone();
                window.on_next_frame(move |window, cx| {
                    let still_pending = weak
                        .update(cx, |this, _| {
                            let unresolved = this.snapshot.rows().iter().any(|row| {
                                matches!(
                                    this.snapshot.target(row.id),
                                    Some(TimelineRowTarget::Approval(target))
                                        if target.approval_id == id
                                            && target.high_risk
                                            && target.audit.is_none()
                                )
                            });
                            let not_pending =
                                !this.approval_ui.get(&id).is_some_and(|state| state.pending);
                            unresolved && not_pending
                        })
                        .unwrap_or(false);
                    if still_pending
                        && focus.is_rendered(window)
                        && !focus.contains_focused(window, cx)
                    {
                        focus.focus(window, cx);
                    }
                });
            });
        }
        actions = actions.child(if pending {
            reject
        } else {
            activate(reject, cx, move |this, _, cx| {
                if this
                    .approval_ui
                    .get(&reject_id)
                    .is_some_and(|state| state.pending)
                {
                    return;
                }
                let state = this.approval_ui.entry(reject_id.clone()).or_default();
                state.guidance_open = !state.guidance_open;
                state.error = None;
                cx.notify();
            })
        });

        // 「本会话允许」始终渲染：高危红线或协议未授权时保持真实禁用态，
        // 不绑定任何点击/键盘回调，绝不提供越权入口。
        let session_key = format!("approval-session:{approval_id}");
        let session_focus = self.focus_for(&session_key, cx);
        let session_enabled = target.allow_session_permitted && !target.high_risk && !pending;
        let session_selector = approval_id.clone();
        let session = card_button(
            ("approval-session", row_id as usize),
            if pending_action == Some(soxu_protocol::ApprovalResolutionKind::AllowSession) {
                text::APPROVAL_SESSION_PENDING
            } else {
                text::APPROVAL_ALLOW_SESSION
            },
            session_enabled,
            false,
            false,
            1,
            &session_focus,
            palette,
        )
        .debug_selector(move || format!("approval-session:{session_selector}"));
        let id = approval_id.clone();
        actions = actions.child(if session_enabled {
            activate(session, cx, move |this, _, cx| {
                if this.approval_ui.get(&id).is_some_and(|state| state.pending) {
                    return;
                }
                let state = this.approval_ui.entry(id.clone()).or_default();
                state.pending = true;
                state.pending_action = Some(soxu_protocol::ApprovalResolutionKind::AllowSession);
                state.error = None;
                cx.emit(super::TimelineEvent::ResolveApproval {
                    approval_id: id.clone(),
                    action: soxu_protocol::ApprovalResolutionKind::AllowSession,
                    guidance_note: None,
                });
                cx.notify();
            })
        } else {
            session
        });

        let once_key = format!("approval-once:{approval_id}");
        let once_focus = self.focus_for(&once_key, cx);
        let once_selector = approval_id.clone();
        let once = card_button(
            ("approval-once", row_id as usize),
            if pending_action == Some(soxu_protocol::ApprovalResolutionKind::ApproveOnce) {
                text::APPROVAL_ONCE_PENDING
            } else {
                text::APPROVAL_ALLOW_ONCE
            },
            !pending,
            !target.high_risk,
            target.high_risk,
            if target.high_risk { 1 } else { 0 },
            &once_focus,
            palette,
        )
        .debug_selector(move || format!("approval-once:{once_selector}"));
        let once_id = approval_id.clone();
        actions = actions.child(if pending {
            once
        } else {
            activate(once, cx, move |this, _, cx| {
                if this
                    .approval_ui
                    .get(&once_id)
                    .is_some_and(|state| state.pending)
                {
                    return;
                }
                let state = this.approval_ui.entry(once_id.clone()).or_default();
                state.pending = true;
                state.pending_action = Some(soxu_protocol::ApprovalResolutionKind::ApproveOnce);
                state.error = None;
                cx.emit(super::TimelineEvent::ResolveApproval {
                    approval_id: once_id.clone(),
                    action: soxu_protocol::ApprovalResolutionKind::ApproveOnce,
                    guidance_note: None,
                });
                cx.notify();
            })
        });

        if ui.guidance_open {
            let confirm_key = format!("approval-confirm-reject:{approval_id}");
            let confirm_focus = self.focus_for(&confirm_key, cx);
            let confirm_selector = approval_id.clone();
            let confirm = card_button(
                ("approval-confirm-reject", row_id as usize),
                if pending_action == Some(soxu_protocol::ApprovalResolutionKind::RejectWithGuidance)
                {
                    text::APPROVAL_CONFIRM_REJECT_PENDING
                } else {
                    text::APPROVAL_CONFIRM_REJECT
                },
                !pending,
                false,
                true,
                0,
                &confirm_focus,
                palette,
            )
            .debug_selector(move || format!("approval-confirm-reject:{confirm_selector}"));
            let id = approval_id.clone();
            actions = actions.child(if pending {
                confirm
            } else {
                let field = guidance_field;
                activate(confirm, cx, move |this, _, cx| {
                    if this.approval_ui.get(&id).is_some_and(|state| state.pending) {
                        return;
                    }
                    let note = field.read(cx).text().trim().to_owned();
                    if note.is_empty() {
                        let state = this.approval_ui.entry(id.clone()).or_default();
                        state.error = Some(text::APPROVAL_GUIDANCE_REQUIRED.to_owned());
                        cx.notify();
                        return;
                    }
                    let state = this.approval_ui.entry(id.clone()).or_default();
                    state.pending = true;
                    state.pending_action =
                        Some(soxu_protocol::ApprovalResolutionKind::RejectWithGuidance);
                    state.error = None;
                    cx.emit(super::TimelineEvent::ResolveApproval {
                        approval_id: id.clone(),
                        action: soxu_protocol::ApprovalResolutionKind::RejectWithGuidance,
                        guidance_note: Some(note),
                    });
                    cx.notify();
                })
            });
        }

        card.child(actions)
    }

    /// 已消解：`200ms` `ease_in_out` 收拢为单行审计记录。
    #[allow(clippy::too_many_arguments)]
    fn audit_row(
        &mut self,
        window: &mut Window,
        row: &TimelineRow,
        approval_id: &str,
        audit: &str,
        border: Hsla,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let progress = self.collapse_progress_for(approval_id, cx.reduce_motion());
        if progress < 1.0 {
            window.request_animation_frame();
        }
        let height = crate::timeline::model::TOOL_CARD_FOLDED_HEIGHT_PX * progress;
        let selector = approval_id.to_owned();
        div()
            .flex()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .w_full()
            .h(px(height))
            .overflow_hidden()
            .px(px(spacing::SPACE_3_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .bg(palette.surface_card_muted)
            .border_1()
            .border_color(border)
            .text_size(px(12.0))
            .text_color(palette.text_secondary)
            .opacity(progress.clamp(0.0, 1.0))
            .debug_selector(move || format!("approval-audit:{selector}"))
            .child(
                Icon::Check
                    .render(14.0, palette.semantic_success)
                    .flex_none(),
            )
            .child(format!("{} · {audit}", row.title))
    }
}

//! 权限审批卡渲染：四边等宽 `1px` 描边、风险横幅与 `200ms` 消解坍缩。

use gpui::prelude::*;
use gpui::{Div, Hsla, Window, div, px};
use soxu_ui::a11y::A11yExt;
use soxu_ui::assets::Icon;

use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::gate::{self, ApprovalRisk};
use crate::timeline::model::{ApprovalTarget, TimelineRow};
use crate::timeline::text;

use super::TimelineView;
use super::focus_guard::schedule_high_risk_focus;
use super::resolved_code;
use super::widgets::{activate, card_button, tab_focus};
#[cfg(test)]
use super::{
    CARD_FONT_SURFACE_APPROVAL_COMMAND, card_code_features_probe, record_card_code_family,
};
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
        let border = approval_border(risk, palette);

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
        let head_tracked = tab_focus(&head_focus, 0, true);
        let header = div()
            .id(("approval-head", row_id as usize))
            .a11y_button(row.title.clone())
            .aria_expanded(expanded)
            .track_focus(&head_tracked)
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

        let (code_family, code_size, code_features) = resolved_code(cx);
        #[cfg(test)]
        record_card_code_family(
            cx.entity_id(),
            row_id,
            CARD_FONT_SURFACE_APPROVAL_COMMAND,
            &code_family,
            code_size,
        );
        let command = div()
            .id("approval-command-content")
            .p(px(spacing::SPACE_2_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .bg(palette.surface_canvas)
            .font_family(code_family)
            .font_features(code_features)
            .text_size(px(code_size))
            .text_color(palette.text_primary)
            .child(target.command.clone());
        #[cfg(test)]
        let command = command.child(card_code_features_probe(
            cx.entity_id(),
            row_id,
            CARD_FONT_SURFACE_APPROVAL_COMMAND,
        ));
        card = card
            .child(
                soxu_ui::scrollbar::ScrollArea::new(
                    ("approval-command-area", row_id as usize),
                    command,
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
                    .child(crate::ui::input_refresh::PlaceholderInput::new(
                        &guidance_field,
                        text::APPROVAL_GUIDANCE_PLACEHOLDER,
                        palette,
                    )),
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
        // 仅在壳层权威上下文允许（无弹窗/面板/终端/IME 占用）时调度；被阻塞时不消耗重试机会。
        if target.high_risk
            && expanded
            && !pending
            && self.focus_guard.allows_auto_focus()
            && !self.approval_focus_attempted.contains(&approval_id)
            && !self.approval_focus_pending.contains(&approval_id)
        {
            self.approval_focus_pending.insert(approval_id.clone());
            schedule_high_risk_focus(
                cx.weak_entity(),
                reject_focus.clone(),
                approval_id.clone(),
                window,
            );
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
                state.error_source = None;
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
                state.error_source = None;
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
                state.error_source = None;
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
                        let source = crate::i18n::LocalizedSource::from_localized(
                            text::APPROVAL_GUIDANCE_REQUIRED,
                        );
                        state.error = Some(source.render());
                        state.error_source = Some(source);
                        cx.notify();
                        return;
                    }
                    let state = this.approval_ui.entry(id.clone()).or_default();
                    state.pending = true;
                    state.pending_action =
                        Some(soxu_protocol::ApprovalResolutionKind::RejectWithGuidance);
                    state.error = None;
                    state.error_source = None;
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

/// 审批卡 `1px` 等宽描边色：直接取带透明度的柔边语义令牌。
///
/// `ApprovalRisk::*_border_token()` 返回 `0xRRGGBBAA`，绝不能经 `solid_hsla`（`gpui::rgb`）
/// 丢弃 alpha 最高字节，否则琥珀/绯红描边会变成暗紫红或灰蓝。
pub(super) fn approval_border(risk: ApprovalRisk, palette: &Palette) -> Hsla {
    match risk {
        ApprovalRisk::Routine => palette.semantic_warning_border,
        ApprovalRisk::DestructiveRedline => palette.semantic_danger_border,
    }
}

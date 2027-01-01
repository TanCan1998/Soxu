//! 输入舱落图：三态悬浮输入舱 + 居中变更药丸 + 挂耳队列条 + 遥测脚条 + 锚定浮层。

use gpui::{App, Context, IntoElement, ParentElement, Render, Styled, Window, div, prelude::*, px};
use soxu_protocol::{
    ActiveTurnBehavior, AgentCapabilityDescriptor, ComposerChip, ModelDescriptor,
    SessionTelemetryStats, ThinkingEffort, TurnLifecycleState,
};
use soxu_ui::measure::PrepaintMeasure;
use soxu_ui::text_editor::TextEditor;
use soxu_ui::{TypographyExt, rhythm};

use super::{
    ComposerMenu, ComposerView, ConfirmEntry, DismissMenu, SelectNextEntry, SelectPreviousEntry,
};
use crate::composer::handoff::HandoffToggleRow;
use crate::composer::metrics::ComposerGeometry;
use crate::composer::permission::PermissionState;
use crate::composer::spec;
use crate::i18n::composer_text as copy;
use crate::theme::theme_state;
use crate::tokens::{radius, spacing, typography};

/// 一帧所需的只读快照：渲染期间不再访问实体，避免同帧重入。
pub(crate) struct ViewSnapshot {
    pub(crate) geometry: ComposerGeometry,
    pub(crate) phase: TurnLifecycleState,
    pub(crate) draft_empty: bool,
    pub(crate) behavior: ActiveTurnBehavior,
    pub(crate) active_known: bool,
    pub(crate) supports_live_steer: bool,
    pub(crate) can_send: bool,
    pub(crate) menu: ComposerMenu,
    pub(crate) permission: PermissionState,
    pub(crate) stats: SessionTelemetryStats,
    pub(crate) agents: Vec<AgentCapabilityDescriptor>,
    pub(crate) models: Vec<ModelDescriptor>,
    pub(crate) agent_id: String,
    pub(crate) model_id: String,
    pub(crate) thinking: Option<ThinkingEffort>,
    pub(crate) handoff_active: bool,
    pub(crate) switch_pending: bool,
}

impl ViewSnapshot {
    /// 是否处于运行中 Steer 且当前代理不支持热纠偏的降级态。
    pub(crate) fn steer_fallback_active(&self) -> bool {
        self.phase == TurnLifecycleState::Running
            && !self.draft_empty
            && self.behavior == ActiveTurnBehavior::Steer
            && !self.supports_live_steer
    }
}

impl ComposerView {
    fn snapshot(&self, geometry: ComposerGeometry, cx: &App) -> ViewSnapshot {
        let current = self.current_session();
        let phase = current.map_or(TurnLifecycleState::Idle, |session| session.lifecycle);
        let draft_empty = self.editor_entity().read(cx).value().trim().is_empty();
        let can_send = (current.is_some() || self.can_submit_quick_chat())
            && self.connected()
            && (phase != TurnLifecycleState::Preparing)
            && (!draft_empty || phase == TurnLifecycleState::Running);
        ViewSnapshot {
            geometry,
            phase,
            draft_empty,
            behavior: current.map_or(ActiveTurnBehavior::Queue, |session| session.behavior),
            active_known: current.is_some(),
            supports_live_steer: self.supports_live_steer(),
            can_send,
            menu: self.menu,
            permission: current
                .map(|session| session.state.permission.clone())
                .unwrap_or_default(),
            stats: current
                .map(|session| session.state.stats.clone())
                .unwrap_or_default(),
            agents: self.agents.clone(),
            models: self.models.clone(),
            agent_id: current.map_or_else(String::new, |session| session.agent_id.clone()),
            model_id: current.map_or_else(String::new, |session| session.model_id.clone()),
            thinking: current.and_then(|session| session.thinking),
            handoff_active: current.is_some_and(|session| session.state.handoff.is_active()),
            switch_pending: self.switch_pending(),
        }
    }
}

impl Render for ComposerView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(cx.entity_id());

        let palette = theme_state::current(cx).palette();
        let ui_family = soxu_ui::theme::typography::current(cx).ui_family;
        record_composer_placeholder_family(&ui_family);
        let viewport = window.viewport_size();
        let width = viewport.width.as_f32();
        let geometry = self
            .panel_geometry()
            .unwrap_or_else(|| self.default_geometry(width));
        let snap = self.snapshot(geometry, cx);
        let focused = self
            .editor_entity()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);

        let changes = self
            .current_session()
            .map(|session| session.state.changes)
            .unwrap_or_default();
        let chips = self.current_chips();
        let handoff_rows = self.handoff_rows();
        let queue = self
            .current_session()
            .map_or_else(Vec::new, |session| session.queue.clone());
        let queue_awaited = self
            .active_session
            .as_deref()
            .is_some_and(|id| self.queue_awaited(id));
        let supports_live_steer = self.supports_live_steer();
        let inline_status = self.inline_status.clone();
        let lost_controls = self
            .lost_controls
            .as_ref()
            .map(|hint| hint.message().to_owned());
        let autocomplete_selectable = self
            .autocomplete
            .as_ref()
            .is_some_and(|auto| auto.is_selectable());

        let mut column = div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .gap(px(rhythm::GAP_INNER_PX))
            .py(px(rhythm::GAP_INNER_PX));

        if !changes.is_empty() {
            column = column.child(
                self.change_pill(changes, &palette, cx)
                    .min_h(px(rhythm::COMPACT_PILL_HEIGHT_LG_PX))
                    .items_center(),
            );
        }
        if let Some(message) = lost_controls {
            column = column.child(
                self.hint_bar(message, palette.semantic_warning, &palette)
                    .h(px(rhythm::COMPACT_PILL_HEIGHT_LG_PX))
                    .gap(px(rhythm::GAP_INNER_PX))
                    .text_meta_app(&palette, cx)
                    .text_color(palette.semantic_warning)
                    .debug_selector(|| "composer-lost-controls".into()),
            );
        }
        if let Some(session_id) = self.active_session.clone() {
            if !queue.is_empty() {
                column = column.child(
                    div()
                        .w(px(geometry.content_width - spec::INSET_PX * 2.0))
                        .child(self.queue_bar(
                            &session_id,
                            &queue,
                            supports_live_steer,
                            &palette,
                            cx,
                        )),
                );
            } else if queue_awaited {
                column = column.child(
                    self.hint_bar(
                        copy::QUEUE_WAITING.to_owned(),
                        palette.text_tertiary,
                        &palette,
                    )
                    .h(px(rhythm::COMPACT_PILL_HEIGHT_LG_PX))
                    .gap(px(rhythm::GAP_INNER_PX))
                    .text_meta_app(&palette, cx),
                );
            }
        }
        if !self.connected() {
            column = column.child(
                div()
                    .debug_selector(|| "composer-disconnected".into())
                    .flex()
                    .flex_col()
                    .gap(px(spacing::SPACE_HALF_PX))
                    .w(px(geometry.content_width))
                    .px(px(spacing::SPACE_3_PX))
                    .py(px(spacing::SPACE_1_5_PX))
                    .rounded(px(radius::RADIUS_SM_PX))
                    .bg(palette.surface_card_muted)
                    .border_1()
                    .border_color(crate::composer::with_alpha(palette.semantic_danger, 0.38))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.semantic_danger)
                    .child(copy::OFFLINE_TITLE)
                    .child(
                        div()
                            .text_color(palette.text_secondary)
                            .child(copy::OFFLINE_HINT),
                    ),
            );
        }
        if let Some((ok, message)) = inline_status {
            let color = if ok {
                palette.semantic_success
            } else {
                palette.semantic_danger
            };
            column = column.child(
                self.hint_bar(message, color, &palette)
                    .h(px(rhythm::COMPACT_PILL_HEIGHT_LG_PX))
                    .gap(px(rhythm::GAP_INNER_PX))
                    .text_meta_app(&palette, cx)
                    .text_color(color),
            );
        }

        let composer_placeholder = snap.draft_empty.then(crate::composer::text::placeholder);
        let mode_border = super::controls_right::running_mode_border(&snap, &palette);
        let mut frame = div()
            .debug_selector(|| "composer-frame".into())
            .relative()
            .flex()
            .flex_col()
            .w(px(geometry.content_width))
            .bg(palette.surface_composer)
            .border_1()
            .border_color(mode_border.unwrap_or(if focused {
                palette.border_strong
            } else {
                palette.border_subtle
            }))
            .when(mode_border.is_some(), |frame| frame.border_2())
            .rounded(px(16.0));

        if !chips.is_empty() {
            frame = frame.child(self.chips_row(&chips, &palette, cx));
        }
        if !handoff_rows.is_empty() {
            frame = frame.child(self.handoff_scope_row(&handoff_rows, &palette, cx));
        }
        frame = frame
            .child(
                div()
                    .relative()
                    .min_h(px(spec::EDITOR_MIN_HEIGHT_PX))
                    .max_h(px(spec::EDITOR_MAX_HEIGHT_PX))
                    .px(px(rhythm::CARD_PAD_PX))
                    .py(px(rhythm::CARD_PAD_PX))
                    .text_size(px(typography::TEXT_BODY_PX))
                    .text_color(palette.text_primary)
                    .when_some(composer_placeholder, |container, placeholder| {
                        container.child(
                            div()
                                .absolute()
                                .top(px(rhythm::CARD_PAD_PX))
                                .left(px(rhythm::CARD_PAD_PX))
                                .right(px(rhythm::CARD_PAD_PX))
                                .font_family(ui_family)
                                .text_size(px(typography::TEXT_BODY_PX))
                                .line_height(px(typography::TEXT_BODY_PX * 1.5))
                                .text_color(palette.text_tertiary)
                                .child(placeholder),
                        )
                    })
                    .child(TextEditor::new("composer-editor", self.editor())),
            )
            .when(snap.steer_fallback_active(), |frame| {
                frame.child(super::controls_right::steer_fallback_notice(&palette, cx))
            })
            .child(self.control_row(&snap, &palette, cx))
            .child(self.footer_row(&snap, &palette, cx));

        frame = frame.when(autocomplete_selectable, |frame| {
            frame
                .key_context("ComposerAutocomplete")
                .on_action(cx.listener(|this, _: &SelectNextEntry, _window, cx| {
                    this.move_autocomplete(1, cx);
                }))
                .on_action(cx.listener(|this, _: &SelectPreviousEntry, _window, cx| {
                    this.move_autocomplete(-1, cx);
                }))
                .on_action(cx.listener(|this, _: &ConfirmEntry, window, cx| {
                    this.apply_autocomplete(window, cx);
                }))
                .on_action(cx.listener(|this, _: &DismissMenu, _window, cx| {
                    this.dismiss_autocomplete(cx);
                }))
        });

        column = column.child(frame);
        let overlay = self.render_overlay(&snap, &palette, window, cx);
        let slot = self.cache_slot_ref();

        div()
            .relative()
            .w_full()
            .flex()
            .flex_none()
            .justify_center()
            .child(column)
            .when_some(slot, |root, slot| {
                root.child(PrepaintMeasure::new(move |bounds, window, _| {
                    slot.bounds.set(Some(bounds));
                    let height = bounds.size.height;
                    if height > px(0.0) && (height - slot.height.get()).abs() > px(0.5) {
                        slot.height.set(height);
                        window.on_next_frame(move |_, cx| cx.notify(slot.shell));
                    }
                }))
            })
            .when_some(overlay, |root, overlay| root.child(overlay))
            .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if this.handle_capture_key(event, window, cx) {
                    cx.stop_propagation();
                }
            }))
    }
}

impl ComposerView {
    pub(crate) fn current_chips(&self) -> Vec<ComposerChip> {
        self.current_session()
            .map(|session| &session.state.chips)
            .or_else(|| {
                self.can_submit_quick_chat()
                    .then_some(&self.sessionless_chips)
            })
            .map(|chips| chips.iter().cloned().collect::<Vec<_>>())
            .unwrap_or_default()
    }

    fn handoff_rows(&self) -> Vec<HandoffToggleRow> {
        self.current_session()
            .filter(|session| session.state.handoff.is_active())
            .map(|session| session.state.handoff.toggle_rows())
            .unwrap_or_default()
    }

    fn supports_live_steer(&self) -> bool {
        let Some(session) = self.current_session() else {
            return false;
        };
        self.agents
            .iter()
            .find(|agent| agent.agent_id == session.agent_id)
            .is_some_and(|agent| agent.supports_live_steer)
    }

    /// 队列条目文本（供测试断言）：与 `queued_messages` 同源，避免测试重复实现。
    #[cfg(test)]
    pub(crate) fn queue_texts(&self, session_id: &str) -> Vec<String> {
        self.queued_messages(session_id)
            .iter()
            .map(|item| item.text.clone())
            .collect()
    }
}

fn record_composer_placeholder_family(family: &gpui::SharedString) {
    #[cfg(test)]
    test_hooks::record(family);
    #[cfg(not(test))]
    let _ = family;
}

#[cfg(test)]
pub(super) fn last_rendered_placeholder_family() -> Option<String> {
    test_hooks::last_rendered_placeholder_family()
}

#[cfg(test)]
mod test_hooks {
    use std::cell::RefCell;

    thread_local! {
        static RENDERED_PLACEHOLDER_FAMILY: RefCell<Option<gpui::SharedString>> =
            const { RefCell::new(None) };
    }

    pub(super) fn record(family: &gpui::SharedString) {
        RENDERED_PLACEHOLDER_FAMILY.with_borrow_mut(|slot| *slot = Some(family.clone()));
    }

    pub(super) fn last_rendered_placeholder_family() -> Option<String> {
        RENDERED_PLACEHOLDER_FAMILY.with_borrow(|slot| slot.as_ref().map(ToString::to_string))
    }
}

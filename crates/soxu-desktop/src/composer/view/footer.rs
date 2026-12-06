//! 底部遥测微脚条与主键行为。
//!
//! `1px` hairline 分隔；左侧快捷投递提示（窄屏收拢模式组），右侧三色 `ProgressRing`、
//! 时钟速率读数与 `SessionStatsPopover` 触发器。主键按四态语义决定停止或提交。

use gpui::{Div, ElementId, IntoElement, ParentElement, SharedString, Styled, div, prelude::*, px};
use soxu_protocol::{ActiveTurnBehavior, TurnLifecycleState};
use soxu_ui::Icon;

use super::keys::activate_control;
use super::render::ViewSnapshot;
use super::{ComposerEvent, ComposerMenu, ComposerView, support};
use crate::composer::keys::SubmitIntent;
use crate::composer::spec;
use crate::composer::stats::{self, FooterReadout, UsageRing};
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

impl ComposerView {
    /// 底部遥测微脚条：`1px` hairline + 快捷键提示 + 三色圆环 + 速率/费用读数。
    pub(crate) fn footer_row(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let ring = UsageRing::from_stats(&snap.stats);
        let telemetry_empty = stats::telemetry_view(&snap.stats).is_empty();
        let readout = FooterReadout::from_stats(&snap.stats, snap.geometry.content_width < 420.0);
        let ring_color = stats::ring::ring_color(ring, palette);

        let left: gpui::AnyElement = if snap.geometry.content_width < 640.0 {
            let mut group = div()
                .id(ElementId::Name(SharedString::from("composer-modes-footer")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_HALF_PX))
                .child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(SharedString::from(copy::FOOTER_MODE_ARIA)),
                );
            for (behavior, icon, color) in [
                (
                    ActiveTurnBehavior::Steer,
                    Icon::Zap,
                    palette.semantic_running,
                ),
                (
                    ActiveTurnBehavior::Queue,
                    Icon::ListPlus,
                    palette.text_secondary,
                ),
                (
                    ActiveTurnBehavior::Interrupt,
                    Icon::OctagonX,
                    palette.semantic_danger,
                ),
            ] {
                let selected = snap.behavior == behavior;
                group = group.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .w(px(spec::MODE_ITEM_WIDTH_PX))
                        .h(px(spec::MODE_ITEM_HEIGHT_PX))
                        .rounded(px(radius::RADIUS_XS_PX))
                        .bg(if selected {
                            crate::composer::with_alpha(color, 0.18)
                        } else {
                            crate::composer::hsla_transparent()
                        })
                        .child(icon.render(spec::INLINE_ICON_PX, color)),
                );
            }
            group.into_any_element()
        } else {
            div()
                .flex()
                .items_center()
                .gap(px(spacing::SPACE_1_PX))
                .child(Icon::Keyboard.render(spec::INLINE_ICON_PX, palette.text_tertiary))
                .child(SharedString::from(copy::FOOTER_HINT))
                .into_any_element()
        };

        let stats_focus = self.focus_for("composer-stats", cx);
        let stats_control = div()
            .id(ElementId::Name(SharedString::from("composer-stats")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_5_PX))
            .px(px(spacing::SPACE_1_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .cursor_pointer()
            .aria_label(copy::STATS_ARIA)
            .hover(|style| style.bg(palette.interaction_hover))
            .child(stats::progress_ring(ring, palette))
            .child(
                div()
                    .text_color(if telemetry_empty {
                        palette.text_tertiary
                    } else {
                        ring_color
                    })
                    .child(if telemetry_empty {
                        SharedString::from(copy::STATS_EMPTY)
                    } else {
                        SharedString::from(ring.label())
                    }),
            )
            .when(!telemetry_empty, |row| {
                row.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(spacing::SPACE_1_PX))
                        .text_color(palette.text_tertiary)
                        .child(Icon::Clock.render(spec::INLINE_ICON_PX, palette.semantic_success))
                        .child(SharedString::from(readout.text())),
                )
            })
            .when(snap.menu == ComposerMenu::Stats, |row| {
                row.bg(palette.interaction_selected)
            });

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(spacing::SPACE_2_PX))
            .px(px(spacing::SPACE_3_PX))
            .py(px(spacing::SPACE_1_5_PX))
            .border_t_1()
            .border_color(palette.border_hairline)
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(palette.text_tertiary)
            .child(left)
            .child(activate_control(
                stats_control,
                true,
                307,
                &stats_focus,
                palette,
                cx,
                |this, _window, cx| this.toggle_menu(ComposerMenu::Stats, cx),
            ))
    }

    /// 主键行为：运行中空草稿 → 停止；否则按当前投递模式提交。
    pub(crate) fn activate_send(&mut self, cx: &mut gpui::Context<Self>) {
        if self.can_submit_quick_chat() {
            let draft = self.draft_text(cx);
            self.emit_quick_chat_submit(draft, cx);
            return;
        }
        let Some(session_id) = self.active_session.clone() else {
            cx.emit(ComposerEvent::Notice {
                message: support::status_no_session_stop(),
            });
            return;
        };
        let text = self.editor_entity().read(cx).value().to_string();
        let (phase, behavior) = self
            .sessions
            .get(&session_id)
            .map_or((TurnLifecycleState::Idle, ActiveTurnBehavior::Queue), |s| {
                (s.lifecycle, s.behavior)
            });
        if phase == TurnLifecycleState::Running && text.trim().is_empty() {
            self.emit_stop(&session_id, cx);
        } else if text.trim().is_empty() {
            self.inline_status = Some((false, support::status_empty()));
            cx.notify();
        } else {
            let intent = if phase == TurnLifecycleState::Running {
                match behavior {
                    ActiveTurnBehavior::Queue => SubmitIntent::Queue,
                    ActiveTurnBehavior::Steer => SubmitIntent::Steer,
                    ActiveTurnBehavior::Interrupt => SubmitIntent::Interrupt,
                }
            } else {
                SubmitIntent::NewTurn
            };
            self.emit_submit(intent, text, cx);
        }
    }
}

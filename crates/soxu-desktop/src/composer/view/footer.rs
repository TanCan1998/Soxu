//! 底部遥测微脚条与主键行为。
//!
//! `1px` hairline 分隔；左侧快捷投递提示（窄屏收拢模式组），右侧三色 `ProgressRing`、
//! 时钟速率读数与 `SessionStatsPopover` 触发器。主键按四态语义决定停止或提交。

use gpui::{
    Div, ElementId, ParentElement, Role, SharedString, Stateful, Styled, div, prelude::*, px,
};
use soxu_protocol::{ActiveTurnBehavior, SessionTelemetryStats, TurnLifecycleState};
use soxu_ui::{Icon, TypographyExt, rhythm};

use super::keys::activate_control;
use super::render::ViewSnapshot;
use super::{ComposerEvent, ComposerMenu, ComposerView, support};
use crate::composer::keys::SubmitIntent;
use crate::composer::spec;
use crate::composer::stats::{self, FooterReadout, UsageRing};
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing};

impl ComposerView {
    /// 底部遥测微脚条：`1px` hairline + 快捷键提示 + 三色圆环 + 速率/费用读数。
    pub(crate) fn footer_row(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        // 宽窄布局共用同一入口：投递方式只有主操控行右侧的可操作分组，
        // 脚条不再渲染重复（且不可操作）的模式图标组。
        let left = div()
            .debug_selector(|| "composer-footer-hint".into())
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(spacing::SPACE_1_PX))
            .child(
                div()
                    .flex_none()
                    .child(Icon::Keyboard.render(spec::INLINE_ICON_PX, palette.text_tertiary)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(copy::FOOTER_HINT)),
            );

        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(spacing::SPACE_2_PX))
            .px(px(if snap.geometry.content_width < 348.0 {
                rhythm::GAP_INNER_PX
            } else {
                rhythm::CARD_PAD_PX
            }))
            .py(px(rhythm::GAP_TIGHT_PX))
            .border_t_1()
            .border_color(palette.border_hairline)
            .text_meta_app(palette, cx)
            .child(left)
            .child(self.stats_control(
                &snap.stats,
                snap.geometry.content_width < 420.0,
                palette,
                cx,
            ))
    }

    pub(super) fn stats_control(
        &mut self,
        telemetry: &SessionTelemetryStats,
        compact: bool,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Stateful<Div> {
        let ring = UsageRing::from_stats(telemetry);
        let telemetry_empty = stats::is_empty_stats(telemetry);
        let ring_color = stats::ring::ring_color(ring, palette);
        let ring_label = if telemetry_empty {
            copy::STATS_EMPTY.text().to_owned()
        } else {
            ring.label()
        };
        let readout = FooterReadout::from_stats(telemetry, compact).text();
        let action_label = copy::STATS_ARIA.text();
        let name = if telemetry_empty {
            format!("{action_label}, {ring_label}")
        } else {
            format!("{action_label}, {ring_label} {readout}")
        };
        let stats_focus = self.focus_for(ComposerMenu::STATS_TRIGGER, cx);
        let stats_control = div()
            .id(ElementId::Name(SharedString::from(
                ComposerMenu::STATS_TRIGGER,
            )))
            .debug_selector(|| ComposerMenu::STATS_TRIGGER.into())
            .flex()
            .flex_none()
            .flex_row()
            .whitespace_nowrap()
            .items_center()
            .gap(px(spacing::SPACE_1_5_PX))
            .px(px(spacing::SPACE_1_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .border_1()
            .border_color(crate::composer::hsla_transparent())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(name)
            .aria_expanded(self.menu == ComposerMenu::Stats && self.autocomplete.is_none())
            .hover(|style| style.bg(palette.interaction_hover))
            .child(stats::progress_ring(ring, palette))
            .child(
                div()
                    .text_color(if telemetry_empty {
                        palette.text_tertiary
                    } else {
                        ring_color
                    })
                    .child(SharedString::from(ring_label)),
            )
            .when(!telemetry_empty, |row| {
                row.child(
                    div()
                        .debug_selector(|| format!("composer-readout:{readout}"))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(spacing::SPACE_1_PX))
                        .text_color(palette.text_tertiary)
                        .child(Icon::Clock.render(spec::INLINE_ICON_PX, palette.semantic_success))
                        .child(SharedString::from(readout)),
                )
            })
            .when(self.menu == ComposerMenu::Stats, |row| {
                row.bg(palette.interaction_selected)
            });

        activate_control(
            stats_control,
            true,
            307,
            &stats_focus,
            palette,
            cx,
            |this, _window, cx| this.toggle_menu(ComposerMenu::Stats, cx),
        )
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
            self.set_inline_status_source(false, support::status_empty_source(), cx);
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

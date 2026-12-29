//! 主操控行右半：一体化选择器、三态投递组与四态主发送 / 停止圆钮。

use gpui::{Div, ElementId, ParentElement, SharedString, Stateful, Styled, div, prelude::*, px};
use soxu_protocol::{ActiveTurnBehavior, TurnLifecycleState};
use soxu_ui::Icon;
use soxu_ui::components::{Spinner, TooltipExt};

use super::controls::send_look;
use super::keys::activate_control;
use super::render::ViewSnapshot;
use super::{ComposerMenu, ComposerView};
use crate::composer::spec;
use crate::composer::{hsla_transparent, text, with_alpha};
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

impl ComposerView {
    pub(super) fn control_right(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let mut right = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_5_PX))
            .flex_1()
            .min_w_0()
            .justify_end();

        right = right.child(self.picker_trigger(snap, palette, cx));
        right = right.child(self.behavior_group(snap, palette, cx));
        right = right.child(self.send_button(snap, palette, cx));
        right
    }

    fn picker_trigger(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Stateful<Div> {
        // 仅选择器文字与左栏之间的空白可以收缩，图标、尾箭头和其他按钮保留尺寸。
        let picker_focus = self.focus_for(ComposerMenu::PICKER_TRIGGER, cx);
        let full_label =
            crate::composer::picker::trigger_label(&snap.model_id, &snap.models, snap.thinking);
        let aria_label = format!("{}: {full_label}", copy::PICKER_TRIGGER_ARIA);
        let label = if snap.model_id.is_empty() {
            crate::i18n::tr("legacy.composer.picker_no_models_short").into()
        } else {
            full_label
        };
        let mut trigger = div()
            .id(ElementId::Name(SharedString::from(
                ComposerMenu::PICKER_TRIGGER,
            )))
            .role(gpui::Role::Button)
            .aria_expanded(snap.menu == ComposerMenu::Picker && self.autocomplete.is_none())
            .debug_selector(|| ComposerMenu::PICKER_TRIGGER.into())
            .flex()
            .flex_row()
            .min_w_0()
            .items_center()
            .gap(px(spacing::SPACE_1_PX))
            .h(px(spec::CONTROL_HEIGHT_PX))
            .px(px(spacing::SPACE_1_5_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .border_1()
            .border_color(hsla_transparent())
            .cursor_pointer()
            .aria_label(aria_label)
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(palette.text_secondary)
            .hover(|style| style.bg(palette.interaction_hover))
            .active(|style| style.bg(palette.interaction_pressed))
            .child(
                div()
                    .flex_none()
                    .debug_selector(|| "composer-picker-icon".into())
                    .child(match crate::composer::picker::brand_for(&snap.agent_id) {
                        Some(brand) => brand.render(spec::CONTROL_ICON_PX).into_any_element(),
                        None => Icon::Bot
                            .render(spec::CONTROL_ICON_PX, palette.text_secondary)
                            .into_any_element(),
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .debug_selector(|| "composer-picker-label".into())
                    .child(SharedString::from(label)),
            )
            .child(
                div()
                    .flex_none()
                    .debug_selector(|| "composer-picker-chevron".into())
                    .child(Icon::ChevronDown.render(spec::INLINE_ICON_PX, palette.text_tertiary)),
            );
        if snap.menu == ComposerMenu::Picker {
            trigger = trigger.bg(palette.interaction_selected);
        }
        activate_control(
            trigger,
            true,
            303,
            &picker_focus,
            palette,
            cx,
            |this, _window, cx| this.toggle_menu(ComposerMenu::Picker, cx),
        )
    }

    fn send_button(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Stateful<Div> {
        // 四态主发送 / 停止圆钮：准备期接线旋转 Spinner。
        let (icon, background, foreground) =
            send_look(snap.phase, snap.draft_empty, snap.behavior, palette);
        let can_send = snap.can_send;
        let send_focus = self.focus_for("composer-send", cx);
        let send_label = if snap.phase == TurnLifecycleState::Running && snap.draft_empty {
            text::stop_label()
        } else {
            text::send_label()
        };
        let send_tooltip: SharedString = send_label.clone();
        let send_icon = if snap.phase == TurnLifecycleState::Preparing {
            Spinner::new("composer-send-spinner")
                .size(spec::CONTROL_ICON_PX)
                .color(foreground)
                .into_any_element()
        } else {
            icon.render(spec::CONTROL_ICON_PX, foreground)
                .into_any_element()
        };
        let send = div()
            .id(ElementId::Name(SharedString::from("composer-send")))
            .debug_selector(|| "composer-send".into())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w(px(spec::SEND_SIZE_PX))
            .h(px(spec::SEND_SIZE_PX))
            .rounded(px(radius::RADIUS_PILL_PX))
            .border_1()
            .border_color(hsla_transparent())
            .bg(background)
            .opacity(if can_send { 1.0 } else { 0.55 })
            .cursor(if can_send {
                gpui::CursorStyle::PointingHand
            } else {
                gpui::CursorStyle::Arrow
            })
            .aria_label(send_label)
            .with_tooltip(send_tooltip)
            .when(can_send, |button| {
                button
                    .hover(|style| style.opacity(0.90))
                    .active(|style| style.opacity(0.80))
            })
            .child(send_icon);
        activate_control(
            send,
            can_send,
            306,
            &send_focus,
            palette,
            cx,
            |this, _window, cx| this.activate_send(cx),
        )
    }

    fn behavior_group(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Stateful<Div> {
        let mut group = div()
            .id(ElementId::Name(SharedString::from("composer-modes")))
            .debug_selector(|| "composer-modes".into())
            .flex()
            .flex_none()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_HALF_PX))
            .px(px(spacing::SPACE_HALF_PX))
            .h(px(spec::CONTROL_HEIGHT_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .bg(palette.surface_control)
            .aria_label(copy::FOOTER_MODE_ARIA);

        for (index, (behavior, icon, name, kbd)) in [
            (
                ActiveTurnBehavior::Steer,
                Icon::Zap,
                "composer-mode-steer",
                "Ctrl+Enter",
            ),
            (
                ActiveTurnBehavior::Queue,
                Icon::ListPlus,
                "composer-mode-queue",
                "Ctrl+Shift+Enter",
            ),
            (
                ActiveTurnBehavior::Interrupt,
                Icon::OctagonX,
                "composer-mode-interrupt",
                "Alt+Enter",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = snap.behavior == behavior;
            let color = match behavior {
                ActiveTurnBehavior::Steer => palette.semantic_running,
                ActiveTurnBehavior::Interrupt => palette.semantic_danger,
                ActiveTurnBehavior::Queue => palette.text_secondary,
            };
            let focus = self.focus_for(name, cx);
            let label = match behavior {
                ActiveTurnBehavior::Steer => text::msg(crate::i18n::MsgKey::ComposerModeSteer),
                ActiveTurnBehavior::Queue => text::msg(crate::i18n::MsgKey::ComposerModeQueue),
                ActiveTurnBehavior::Interrupt => {
                    text::msg(crate::i18n::MsgKey::ComposerModeInterrupt)
                }
            };
            let tip: SharedString = format!("{label} ({kbd})").into();
            let item = div()
                .id(ElementId::Name(SharedString::from(name)))
                .debug_selector(move || name.to_owned())
                .w(px(spec::MODE_ITEM_WIDTH_PX))
                .h(px(spec::MODE_ITEM_HEIGHT_PX))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius::RADIUS_XS_PX))
                .border_1()
                .border_color(hsla_transparent())
                .cursor(if snap.active_known {
                    gpui::CursorStyle::PointingHand
                } else {
                    gpui::CursorStyle::Arrow
                })
                .bg(if selected {
                    with_alpha(color, 0.18)
                } else {
                    hsla_transparent()
                })
                .border_color(if selected {
                    with_alpha(color, 0.55)
                } else {
                    hsla_transparent()
                })
                .aria_label(tip.clone())
                .with_tooltip(tip)
                .child(icon.render(spec::INLINE_ICON_PX, color));
            group = group.child(activate_control(
                item,
                snap.active_known,
                310 + index,
                &focus,
                palette,
                cx,
                move |this, _window, cx| {
                    if let Some(session) = this.current_session_mut() {
                        session.behavior = behavior;
                    }
                    cx.notify();
                },
            ));
        }
        group
    }
}

/// 运行中投递模式的外框描边：Steer 电光蓝、Interrupt 语义红、Queue 克制默认。
pub(super) fn running_mode_border(snap: &ViewSnapshot, palette: &Palette) -> Option<gpui::Hsla> {
    if snap.phase != TurnLifecycleState::Running || snap.draft_empty {
        return None;
    }
    match snap.behavior {
        ActiveTurnBehavior::Steer => Some(palette.semantic_running),
        ActiveTurnBehavior::Interrupt => Some(palette.semantic_danger),
        ActiveTurnBehavior::Queue => None,
    }
}

/// 当前代理不支持热纠偏时展示的降级提示徽标（复用能力矩阵）。
pub(super) fn steer_fallback_notice(palette: &Palette) -> Stateful<Div> {
    let label = crate::i18n::LocalizedStr::new("composer.steerFallback");
    let aria = crate::i18n::LocalizedStr::new("composer.steerFallbackAria");
    div()
        .id("composer-steer-fallback-badge")
        .debug_selector(|| "composer-steer-fallback".into())
        .role(gpui::Role::Note)
        .aria_label(aria)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_1_PX))
        .mx(px(spacing::SPACE_3_PX))
        .mb(px(spacing::SPACE_1_PX))
        .px(px(spacing::SPACE_2_PX))
        .py(px(spacing::SPACE_HALF_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(palette.semantic_warning_soft)
        .border_1()
        .border_color(with_alpha(palette.semantic_warning, 0.45))
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.semantic_warning)
        .child(
            Icon::RefreshCw
                .render(spec::INLINE_ICON_PX, palette.semantic_warning)
                .into_any_element(),
        )
        .child(SharedString::from(label.to_owned()))
}

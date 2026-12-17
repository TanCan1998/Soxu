//! 主操控行：`justify_between` 两端对齐、常驻权限按钮、一体化选择器与四态主键。
//!
//! 布局契约（`pages/02` §1/§3）：
//! - 左：`+` 附件/命令、常驻执行权限按钮（绝不折叠）、`@` 移交；
//! - 右：一体化 `Agent · 模型 · 思考` 轻触发器、纯图标三态投递组、四态主发送/停止圆钮。

use gpui::{
    Div, ElementId, Hsla, ParentElement, SharedString, Stateful, Styled, div, prelude::*, px,
};
use soxu_protocol::{ActiveTurnBehavior, PermissionTone, TurnLifecycleState};
use soxu_ui::Icon;

use super::keys::activate_control;
use super::render::ViewSnapshot;
use super::{ComposerMenu, ComposerView};
use crate::composer::picker;
use crate::composer::spec;
use crate::composer::{hsla_transparent, text, tone_color, with_alpha};
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

impl ComposerView {
    /// 主操控行：两端对齐，左常驻权限与移交，右选择器与发送键。
    pub(crate) fn control_row(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Stateful<Div> {
        let left = self.control_left(snap, palette, cx);
        let right = self.control_right(snap, palette, cx);
        div()
            .id(ElementId::Name(SharedString::from("composer-control-row")))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(spacing::SPACE_2_PX))
            .px(px(spacing::SPACE_3_PX))
            .pb(px(spacing::SPACE_2_PX))
            .debug_selector(|| "composer-control-row".into())
            .child(left)
            .child(right)
    }

    fn control_left(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let mut left = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_PX))
            .min_w_0();

        // `+` 附件与命令入口：透明热区圆钮 + SVG 图标。
        let plus_focus = self.focus_for("composer-plus", cx);
        left = left.child(activate_control(
            icon_button(
                "composer-plus",
                Icon::Plus,
                copy::PLUS_ARIA,
                palette.text_secondary,
                palette,
            )
            .debug_selector(|| "composer-plus".into()),
            true,
            300,
            &plus_focus,
            palette,
            cx,
            |this, _window, cx| this.toggle_menu(ComposerMenu::Plus, cx),
        ));

        // 常驻执行权限按钮：绝不折叠进「更多」，色调随风险档位变化。
        let permission_color = tone_color(snap.permission.meta().tone, palette);
        let permission_focus = self.focus_for("composer-permission", cx);
        let permission_enabled = !snap.switch_pending;
        // 超窄区间契约：`content_width < BREAKPOINT_ULTRA_COMPACT_PX` 时退化为纯图标钮，
        // 由 `PermissionState::show_label` 统一定夺，渲染层不得硬锁中文标签。
        let show_permission_label = snap.permission.show_label(&snap.geometry);
        let permission_button = div()
            .id(ElementId::Name(SharedString::from("composer-permission")))
            .role(gpui::Role::Button)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_PX))
            .h(px(spec::CONTROL_HEIGHT_PX))
            .px(px(spacing::SPACE_1_5_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .cursor(if permission_enabled {
                gpui::CursorStyle::PointingHand
            } else {
                gpui::CursorStyle::Arrow
            })
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(permission_color)
            // 常驻权限钮不参与收缩、不换行：宽屏展示中文标签，超窄区间按契约只留图标，
            // 因此任何视口下文字都不会被挤进相邻按钮。
            .flex_none()
            .whitespace_nowrap()
            .debug_selector(|| "composer-permission".into())
            .opacity(if permission_enabled { 1.0 } else { 0.55 })
            .aria_label(snap.permission.aria_label())
            .child(
                permission_icon(snap.permission.meta().tone)
                    .render(spec::CONTROL_ICON_PX, permission_color),
            )
            .when(show_permission_label, |control| {
                control.child(
                    div()
                        .debug_selector(|| "composer-permission-label".into())
                        .text_size(px(typography::TEXT_CAPTION_PX))
                        .whitespace_nowrap()
                        .child(SharedString::from(snap.permission.meta().label.to_owned())),
                )
            })
            .when(permission_enabled, |control| {
                control
                    .hover(|style| style.bg(palette.interaction_hover))
                    .active(|style| style.bg(palette.interaction_pressed))
            });
        left = left.child(activate_control(
            permission_button,
            permission_enabled,
            301,
            &permission_focus,
            palette,
            cx,
            |this, window, cx| {
                if !this
                    .active_session
                    .as_ref()
                    .is_some_and(|id| this.switch_pending.contains(id))
                {
                    if this.menu == ComposerMenu::Permission {
                        this.cycle_permission(window, cx);
                    } else {
                        this.toggle_menu(ComposerMenu::Permission, cx);
                    }
                }
            },
        ));

        // `@` 移交：选中后仅切自身选中态（紫罗兰柔底 + 描边），图标与文字不变。
        let handoff_focus = self.focus_for("composer-handoff", cx);
        let handoff_color = if snap.handoff_active {
            palette.semantic_handoff
        } else {
            palette.text_secondary
        };
        // 图标 + 「@移交」文字并列：必须走无文本底座并按内容自适应宽度，
        // 绝不复用固定 `28px` 的纯图标按钮（那会把文字与图标压在同一方盒里叠撞）。
        let handoff_button = button_shell(
            ElementId::Name(SharedString::from("composer-handoff")),
            copy::HANDOFF_ARIA,
            true,
            palette,
        )
        .flex_none()
        .gap(px(spacing::SPACE_1_PX))
        .px(px(spacing::SPACE_1_5_PX))
        .whitespace_nowrap()
        .text_color(handoff_color)
        .debug_selector(|| "composer-handoff".into())
        .child(Icon::AtSign.render(spec::CONTROL_ICON_PX, handoff_color))
        .child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .whitespace_nowrap()
                .debug_selector(|| "composer-handoff-label".into())
                .child(text::msg(crate::i18n::MsgKey::ComposerHandoff)),
        )
        .when(snap.handoff_active, |button| {
            button
                .bg(with_alpha(palette.semantic_handoff, 0.14))
                .border_color(with_alpha(palette.semantic_handoff, 0.38))
        });
        left = left.child(activate_control(
            handoff_button,
            true,
            302,
            &handoff_focus,
            palette,
            cx,
            |this, _window, cx| this.toggle_menu(ComposerMenu::Handoff, cx),
        ));
        left
    }

    fn control_right(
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
            .flex_shrink_0();

        // 一体化 Agent · 模型 · 思考轻触发器（无外框）。
        let picker_focus = self.focus_for("composer-picker", cx);
        let label = picker::trigger_label(&snap.model_id, &snap.models, snap.thinking);
        let mut trigger = div()
            .id(ElementId::Name(SharedString::from("composer-picker")))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_PX))
            .h(px(spec::CONTROL_HEIGHT_PX))
            .px(px(spacing::SPACE_1_5_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .cursor_pointer()
            .aria_label(copy::PICKER_TRIGGER_ARIA)
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(palette.text_secondary)
            .hover(|style| style.bg(palette.interaction_hover))
            .child(match picker::brand_for(&snap.agent_id) {
                Some(brand) => brand.render(spec::CONTROL_ICON_PX).into_any_element(),
                None => Icon::Bot
                    .render(spec::CONTROL_ICON_PX, palette.text_secondary)
                    .into_any_element(),
            })
            .child(SharedString::from(label))
            .child(Icon::ChevronDown.render(spec::INLINE_ICON_PX, palette.text_tertiary));
        if snap.menu == ComposerMenu::Picker {
            trigger = trigger.bg(palette.interaction_selected);
        }
        right = right.child(activate_control(
            trigger,
            true,
            303,
            &picker_focus,
            palette,
            cx,
            |this, _window, cx| this.toggle_menu(ComposerMenu::Picker, cx),
        ));

        right = right.child(self.behavior_group(snap, palette, cx));

        // 四态主发送/停止圆钮。
        let (icon, background, foreground) = send_look(snap.phase, snap.draft_empty, palette);
        let can_send = snap.can_send;
        let send_focus = self.focus_for("composer-send", cx);
        let send = div()
            .id(ElementId::Name(SharedString::from("composer-send")))
            .flex()
            .items_center()
            .justify_center()
            .w(px(spec::SEND_SIZE_PX))
            .h(px(spec::SEND_SIZE_PX))
            .rounded(px(radius::RADIUS_PILL_PX))
            .bg(background)
            .opacity(if can_send { 1.0 } else { 0.55 })
            .cursor(if can_send {
                gpui::CursorStyle::PointingHand
            } else {
                gpui::CursorStyle::Arrow
            })
            .aria_label(
                if snap.phase == TurnLifecycleState::Running && snap.draft_empty {
                    text::stop_label()
                } else {
                    text::send_label()
                },
            )
            .when(can_send, |button| {
                button
                    .hover(|style| style.opacity(0.90))
                    .active(|style| style.opacity(0.80))
            })
            .child(icon.render(spec::CONTROL_ICON_PX, foreground));
        right = right.child(activate_control(
            send,
            can_send,
            306,
            &send_focus,
            palette,
            cx,
            |this, _window, cx| this.activate_send(cx),
        ));
        right
    }

    fn behavior_group(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::Stateful<Div> {
        let mut group = div()
            .id(ElementId::Name(SharedString::from("composer-modes")))
            .debug_selector(|| "composer-modes".into())
            .flex()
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
            let item = div()
                .id(ElementId::Name(SharedString::from(name)))
                .debug_selector(move || name.to_owned())
                .w(px(spec::MODE_ITEM_WIDTH_PX))
                .h(px(spec::MODE_ITEM_HEIGHT_PX))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius::RADIUS_XS_PX))
                .cursor(if snap.active_known {
                    gpui::CursorStyle::PointingHand
                } else {
                    gpui::CursorStyle::Arrow
                })
                .bg(if selected {
                    with_alpha(color, 0.18)
                } else {
                    crate::composer::hsla_transparent()
                })
                .aria_label(format!("{label} ({kbd})"))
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

/// 纯图标按钮：固定方形热区，只画图标。
///
/// 尺寸恒为 `CONTROL_HEIGHT_PX` 见方，因此内部**只能**放图标元素；
/// 任何需要并排文字的控件都必须改用 [`button_shell`] 自适应宽度。
fn icon_button(
    id: &'static str,
    icon: Icon,
    aria: impl AsRef<str>,
    color: Hsla,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    button_shell(
        ElementId::Name(SharedString::from(id)),
        SharedString::from(aria.as_ref()),
        true,
        palette,
    )
    .flex_none()
    .w(px(spec::CONTROL_HEIGHT_PX))
    .px(px(spacing::SPACE_HALF_PX))
    .child(icon.render(spec::CONTROL_ICON_PX, color))
}

/// 权限色调 → 语义图标（警示/危险档用 `shield-alert`）。
fn permission_icon(tone: PermissionTone) -> Icon {
    match tone {
        PermissionTone::Neutral | PermissionTone::Accent => Icon::Shield,
        PermissionTone::Warning | PermissionTone::Danger => Icon::ShieldAlert,
    }
}

/// 四态主键外观：`(图标, 底色, 前景色)`。
fn send_look(
    phase: TurnLifecycleState,
    draft_empty: bool,
    palette: &Palette,
) -> (Icon, Hsla, Hsla) {
    match phase {
        TurnLifecycleState::Preparing => (
            Icon::LoaderCircle,
            palette.action_disabled_bg,
            palette.semantic_running,
        ),
        TurnLifecycleState::Running if draft_empty => (
            Icon::Square,
            palette.action_inverse,
            palette.action_on_inverse,
        ),
        _ if draft_empty => (
            Icon::ArrowUp,
            palette.action_disabled_bg,
            palette.action_disabled_fg,
        ),
        _ => (
            Icon::ArrowUp,
            palette.action_inverse,
            palette.action_on_inverse,
        ),
    }
}

/// 无文本底座：只装配 id、语义角色、ARIA 文案与交互外观。
///
/// **绝不在底座内追加 `aria` 文本子节点**：`aria` 只用于无障碍朗读，
/// 由调用方决定是否另外渲染可见文字（纯图标按钮就只放图标）。
pub(super) fn button_shell(
    id: impl Into<gpui::ElementId>,
    aria: impl Into<SharedString>,
    enabled: bool,
    palette: &Palette,
) -> Stateful<Div> {
    let aria = aria.into();
    gpui::div()
        .id(id)
        .role(gpui::Role::Button)
        .aria_label(aria)
        .flex()
        .items_center()
        .justify_center()
        .h(px(spec::CONTROL_HEIGHT_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .border_1()
        .border_color(hsla_transparent())
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(if enabled {
            palette.text_secondary
        } else {
            palette.action_disabled_fg
        })
        .bg(hsla_transparent())
        .cursor(if enabled {
            gpui::CursorStyle::PointingHand
        } else {
            gpui::CursorStyle::Arrow
        })
        .when(enabled, |button| {
            button
                .hover(|style| style.bg(palette.interaction_hover))
                .active(|style| style.bg(palette.interaction_pressed))
        })
}

/// 通用文本按钮：无文本底座 + 可见文字标签，`28px` 高、`8px` 圆角。
pub(crate) fn button_base(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    enabled: bool,
    palette: &Palette,
) -> Stateful<Div> {
    let label = label.into();
    button_shell(id, label.clone(), enabled, palette)
        .px(px(spacing::SPACE_2_PX))
        .child(label)
}

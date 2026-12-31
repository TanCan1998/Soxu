//! 主操控行：`justify_between` 两端对齐、常驻权限按钮、一体化选择器与四态主键。
//!
//! 布局契约（`pages/02` §1/§3）：
//! - 左：`+` 附件/命令、常驻执行权限按钮（绝不折叠）、`@` 移交；
//! - 右：一体化 `Agent · 模型 · 思考` 轻触发器、纯图标三态投递组、四态主发送/停止圆钮。

use gpui::{
    Div, ElementId, Hsla, ParentElement, SharedString, Stateful, Styled, div, prelude::*, px,
};
use soxu_protocol::{PermissionTone, TurnLifecycleState};
use soxu_ui::components::TooltipExt;
use soxu_ui::{Icon, TypographyExt, rhythm};

use super::keys::activate_control;
use super::render::ViewSnapshot;
use super::{ComposerMenu, ComposerView};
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
            .px(px(if snap.geometry.content_width < 348.0 {
                rhythm::GAP_INNER_PX
            } else {
                rhythm::CARD_PAD_PX
            }))
            .pb(px(rhythm::GAP_CARD_PX))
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
            .flex_none();

        // `+` 附件与命令入口：透明热区圆钮 + SVG 图标。
        let plus_focus = self.focus_for(ComposerMenu::PLUS_TRIGGER, cx);
        left = left.child(activate_control(
            icon_button(
                ComposerMenu::PLUS_TRIGGER,
                Icon::Plus,
                copy::PLUS_ARIA,
                palette.text_secondary,
                palette,
            )
            .debug_selector(|| ComposerMenu::PLUS_TRIGGER.into()),
            true,
            300,
            &plus_focus,
            palette,
            cx,
            |this, _window, cx| this.toggle_menu(ComposerMenu::Plus, cx),
        ));

        // 常驻执行权限按钮：绝不折叠进「更多」，色调随风险档位变化。
        let permission_color = tone_color(snap.permission.meta().tone, palette);
        let permission_focus = self.focus_for(ComposerMenu::PERMISSION_TRIGGER, cx);
        let permission_enabled = !snap.switch_pending;
        let show_permission_label = snap.permission.show_label(&snap.geometry);
        let permission_tooltip: SharedString = snap.permission.aria_label().into();
        let permission_button = div()
            .id(ElementId::Name(SharedString::from(
                ComposerMenu::PERMISSION_TRIGGER,
            )))
            .role(gpui::Role::Button)
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_PX))
            .h(px(spec::CONTROL_HEIGHT_PX))
            .px(px(spacing::SPACE_1_5_PX))
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(hsla_transparent())
            .cursor(if permission_enabled {
                gpui::CursorStyle::PointingHand
            } else {
                gpui::CursorStyle::Arrow
            })
            .text_meta_app(palette, cx)
            .text_color(permission_color)
            // 按输入舱宽度收掉文字，热区不参与挤压。
            .flex_none()
            .whitespace_nowrap()
            .debug_selector(|| ComposerMenu::PERMISSION_TRIGGER.into())
            .opacity(if permission_enabled { 1.0 } else { 0.55 })
            .aria_label(snap.permission.aria_label())
            .when(!show_permission_label, |control| {
                control.with_tooltip(permission_tooltip.clone())
            })
            .child(
                permission_icon(snap.permission.meta().tone)
                    .render(spec::CONTROL_ICON_PX, permission_color),
            )
            .when(!show_permission_label, icon_only)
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
                if !this.switch_pending() {
                    if this.menu == ComposerMenu::Permission {
                        this.cycle_permission(window, cx);
                    } else {
                        this.toggle_menu(ComposerMenu::Permission, cx);
                    }
                }
            },
        ));

        // `@` 移交：收拢只省略可见文字，选中态、图标及辅助名称不变。
        let handoff_focus = self.focus_for(ComposerMenu::HANDOFF_TRIGGER, cx);
        let handoff_color = if snap.handoff_active {
            palette.semantic_handoff
        } else {
            palette.text_secondary
        };
        let show_handoff_label = snap.geometry.show_handoff_label();
        let handoff_tooltip: SharedString = copy::HANDOFF_ARIA.into();
        let handoff_button = button_shell(
            ElementId::Name(SharedString::from(ComposerMenu::HANDOFF_TRIGGER)),
            copy::HANDOFF_ARIA,
            true,
            palette,
        )
        .flex_none()
        .gap(px(spacing::SPACE_1_PX))
        .px(px(spacing::SPACE_1_5_PX))
        .whitespace_nowrap()
        .text_color(handoff_color)
        .debug_selector(|| ComposerMenu::HANDOFF_TRIGGER.into())
        .when(!show_handoff_label, |button| {
            button.with_tooltip(handoff_tooltip.clone())
        })
        .child(Icon::AtSign.render(spec::CONTROL_ICON_PX, handoff_color))
        .when(!show_handoff_label, icon_only)
        .when(show_handoff_label, |button| {
            button.child(
                div()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .whitespace_nowrap()
                    .debug_selector(|| "composer-handoff-label".into())
                    .child(text::msg(crate::i18n::MsgKey::ComposerHandoff)),
            )
        })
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
}

/// 纯图标按钮：固定方形热区，只画图标。
///
/// 尺寸恒为 `CONTROL_HEIGHT_PX` 见方，因此内部**只能**放图标元素；
/// 任何需要并排文字的控件都必须改用 [`button_shell`] 自适应宽度。
fn icon_button(
    id: &'static str,
    icon: Icon,
    aria: impl Into<SharedString>,
    color: Hsla,
    palette: &Palette,
) -> gpui::Stateful<Div> {
    let aria = aria.into();
    icon_only(button_shell(
        ElementId::Name(SharedString::from(id)),
        aria.clone(),
        true,
        palette,
    ))
    .with_tooltip(aria)
    .child(icon.render(spec::CONTROL_ICON_PX, color))
}

pub(super) fn icon_only(button: Stateful<Div>) -> Stateful<Div> {
    button
        .flex_none()
        .w(px(spec::CONTROL_HEIGHT_PX))
        .px(px(spacing::SPACE_HALF_PX))
}

/// 权限色调 → 语义图标（警示/危险档用 `shield-alert`）。
fn permission_icon(tone: PermissionTone) -> Icon {
    match tone {
        PermissionTone::Neutral | PermissionTone::Accent => Icon::Shield,
        PermissionTone::Warning | PermissionTone::Danger => Icon::ShieldAlert,
    }
}

/// 运行中投递模式的三态主键外观：`(图标, 底色, 前景色)`。
///
/// - `Steer`：电光蓝 + 闪电图标（不支持热纠偏时仍由降级徽标说明将中断续接）；
/// - `Interrupt`：语义红 + 打断图标；
/// - `Queue`：默认纯白箭头（克制边框由外框负责）。
pub(super) fn send_look(
    phase: TurnLifecycleState,
    draft_empty: bool,
    behavior: soxu_protocol::ActiveTurnBehavior,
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
        TurnLifecycleState::Running => match behavior {
            soxu_protocol::ActiveTurnBehavior::Steer => (
                Icon::Zap,
                palette.semantic_running,
                palette.action_on_inverse,
            ),
            soxu_protocol::ActiveTurnBehavior::Interrupt => (
                Icon::OctagonX,
                palette.semantic_danger,
                palette.action_on_inverse,
            ),
            soxu_protocol::ActiveTurnBehavior::Queue => (
                Icon::ArrowUp,
                palette.action_inverse,
                palette.action_on_inverse,
            ),
        },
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
    cx: &gpui::App,
) -> Stateful<Div> {
    let label = label.into();
    button_shell(id, label.clone(), enabled, palette)
        .px(px(rhythm::PILL_PAD_X_PX))
        .text_meta_app(palette, cx)
        .text_color(if enabled {
            palette.text_secondary
        } else {
            palette.action_disabled_fg
        })
        .child(label)
}

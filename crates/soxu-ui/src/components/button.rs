//! 按钮：四种语义变体、多档尺寸（含胶囊与导航档）、前导 / 尾随图标与快捷键徽标。

use gpui::FontWeight;

use super::common::*;
use crate::theme::rhythm;

/// 按钮高度档位：保留 `Sm(28)` / `Md(32)` / `Lg(40)` 零回归，补充方向一目标档位。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonSize {
    /// `28px` 紧凑按钮（状态栏、侧栏行、工具坞入口）。
    Sm,
    /// `30px` 紧凑胶囊按钮（工具条与辅助胶囊操作）。
    Compact,
    /// `32px` 中等按钮（标题栏搜索触发条等）。
    Md,
    /// `34px` 常规胶囊按钮（过滤芯片、次级行动胶囊）。
    Pill,
    /// `38px` 导航 / 表单舒适按钮（侧栏导航行、表单行内操作）。
    Nav,
    /// `40px` 默认按钮（保留全部既有调用点）。
    #[default]
    Lg,
}

impl ButtonSize {
    /// 按钮高度（px）。
    pub const fn height_px(self) -> f32 {
        match self {
            Self::Sm => 28.0,
            Self::Compact => rhythm::PILL_HEIGHT_PX,
            Self::Md => 32.0,
            Self::Pill => rhythm::PILL_HEIGHT_LG_PX,
            Self::Nav => rhythm::NAV_ROW_COMFORT_HEIGHT_PX,
            Self::Lg => tokens::sizing::DOCK_PILL_HEIGHT_PX,
        }
    }

    /// 按钮水平内边距（px）：`Lg` / `Nav` / `Pill` 为 `14px`，其余按档位收窄。
    pub const fn horizontal_padding_px(self) -> f32 {
        match self {
            Self::Sm => 8.0,
            Self::Compact | Self::Md => rhythm::PILL_PAD_X_PX,
            Self::Pill | Self::Nav | Self::Lg => rhythm::INPUT_PAD_X_PX,
        }
    }
}

/// 按钮的语义样式，决定背景、前景和悬停色。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    /// 反色主操作。
    #[default]
    Primary,
    /// 有底色的次要操作。
    Secondary,
    /// 透明底色的轻量操作。
    Ghost,
    /// 需要危险语义的操作。
    Danger,
}
/// 主按钮：`leading` / `trailing` / `kbd` 徽标与四种变体。
#[derive(gpui::IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    variant: ButtonVariant,
    size: ButtonSize,
    pill: bool,
    align_left: bool,
    full_width: bool,
    border: Option<Hsla>,
    leading: Option<Icon>,
    trailing: Option<Icon>,
    kbd: Option<SharedString>,
    focus: Option<FocusHandle>,
    disabled: bool,
    click: Option<ClickHandler>,
}

impl Button {
    /// 以稳定 id 和可见文案创建主按钮。
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: ButtonVariant::default(),
            size: ButtonSize::default(),
            pill: false,
            align_left: false,
            full_width: false,
            border: None,
            leading: None,
            trailing: None,
            kbd: None,
            focus: None,
            disabled: false,
            click: None,
        }
    }

    /// 设置按钮的语义样式。
    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    /// 设置按钮高度档位（默认 [`ButtonSize::Lg`]）。
    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    /// 切换为全圆角胶囊外形（`rounded_full()`）。
    pub fn pill(mut self) -> Self {
        self.pill = true;
        self
    }

    /// 文字与内容靠左排列（侧栏行、设置导航与列表按钮）。
    pub fn align_left(mut self) -> Self {
        self.align_left = true;
        self
    }

    /// 撑满父容器宽度（与 [`Self::align_left`] 组合为整行左对齐按钮）。
    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// 指定常态描边色；缺省保持透明边，悬停统一切换为 `border_subtle`。
    pub fn bordered(mut self, color: Hsla) -> Self {
        self.border = Some(color);
        self
    }

    /// 在文案前显示图标。
    pub fn leading(mut self, icon: Icon) -> Self {
        self.leading = Some(icon);
        self
    }

    /// 在文案后显示图标。
    pub fn trailing(mut self, icon: Icon) -> Self {
        self.trailing = Some(icon);
        self
    }

    /// 附加可见的快捷键提示。
    pub fn kbd(mut self, kbd: impl Into<SharedString>) -> Self {
        self.kbd = Some(kbd.into());
        self
    }

    /// 使用宿主提供的稳定焦点句柄，供浮层关闭时还焦。
    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// 设置禁用状态；禁用时忽略激活。
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 设置按下按钮后调用的处理器。
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.click = Some(Rc::new(handler));
        self
    }
}
/// 交互态明度微调：深色模式提亮、浅色模式压暗，保证 hover 与常态有可见色差。
fn interaction_shift(color: Hsla, is_dark: bool, delta: f32) -> Hsla {
    let l = if is_dark {
        (color.l + delta).min(1.0)
    } else {
        (color.l - delta).max(0.0)
    };
    Hsla { l, ..color }
}

fn variant_colors(palette: &Palette, variant: ButtonVariant) -> (Hsla, Hsla, Hsla) {
    match variant {
        ButtonVariant::Primary => (
            palette.action_inverse,
            palette.action_on_inverse,
            palette.action_inverse_hover,
        ),
        // 常态为卡片面、悬停升到 raised：深色更亮、浅色略沉，绝不比常态更暗/更糊。
        ButtonVariant::Secondary => (
            palette.surface_card,
            palette.text_primary,
            palette.surface_raised,
        ),
        ButtonVariant::Ghost => (
            transparent_black(),
            palette.text_secondary,
            palette.interaction_hover,
        ),
        ButtonVariant::Danger => (
            palette.semantic_danger,
            palette.action_on_inverse,
            interaction_shift(palette.semantic_danger, palette.is_dark, 0.06),
        ),
    }
}
impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let ui_family = crate::theme::typography::current(cx).ui_family;
        record_button_family(&ui_family);
        let state = control_state_with_focus(&self.id, self.focus, window, cx);
        let focus = state.read(cx).focus.clone();
        let (bg, fg, hover_bg) = variant_colors(&palette, self.variant);
        let size = self.size;
        let pill = self.pill;
        let align_left = self.align_left;
        let full_width = self.full_width;
        let rest_border = self.border.unwrap_or_else(transparent_black);
        let disabled = self.disabled;
        let click = self.click.clone();
        let pressed = state.read(cx).pressed;
        let label = self.label.clone();
        let kbd = self.kbd.clone();
        let leading = self.leading;
        let trailing = self.trailing;
        let icon_fg = if disabled {
            palette.action_disabled_fg
        } else {
            fg
        };

        let mut button = div()
            .id(self.id)
            .flex()
            .items_center()
            .when(align_left, |button| button.justify_start())
            .when(!align_left, |button| button.justify_center())
            .when(full_width, |button| button.w_full())
            .gap(px(6.0))
            .h(px(size.height_px()))
            .px(px(size.horizontal_padding_px()))
            .when(pill, |button| button.rounded_full())
            .when(!pill, |button| {
                button.rounded(px(tokens::radius::RADIUS_MD_PX))
            })
            // 1px 透明边：悬停只换颜色，绝不改变布局。
            .border_1()
            .border_color(rest_border)
            .bg(if disabled {
                palette.action_disabled_bg
            } else if pressed {
                hover_bg
            } else {
                bg
            })
            .text_color(if disabled {
                palette.action_disabled_fg
            } else {
                fg
            })
            .text_size(px(tokens::typography::TEXT_BODY_PX))
            .font_weight(FontWeight::MEDIUM)
            .font_family(ui_family)
            .track_focus(&focus.clone().tab_stop(!disabled))
            .debug_selector(|| focused_control_selector(&focus, window))
            .a11y_button(label.clone());

        button = pressable(button, &state, palette.border_focus_ring, disabled);
        if !disabled {
            button =
                button.hover(move |style| style.bg(hover_bg).border_color(palette.border_subtle));
        }
        if let Some(click) = click
            && !disabled
        {
            button = button.on_activate(move |window, cx| click(window, cx));
        }
        if let Some(icon) = leading {
            button = button.child(icon.render(16.0, icon_fg));
        }
        button = button.child(label);
        if let Some(icon) = trailing {
            button = button.child(icon.render(16.0, icon_fg));
        }
        if let Some(kbd) = kbd {
            button = button.child(
                div()
                    .px(px(4.0))
                    .rounded(px(tokens::radius::RADIUS_XS_PX))
                    .border_1()
                    .border_color(palette.border_subtle)
                    .text_size(px(tokens::typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(kbd),
            );
        }
        button
    }
}

fn record_button_family(family: &SharedString) {
    #[cfg(test)]
    test_hooks::record(family);
    #[cfg(not(test))]
    let _ = family;
}

#[cfg(test)]
pub(super) fn last_rendered_button_family() -> Option<String> {
    test_hooks::last_rendered_family()
}

#[cfg(test)]
mod test_hooks {
    use std::cell::RefCell;

    use gpui::SharedString;

    thread_local! {
        static RENDERED_BUTTON_FAMILY: RefCell<Option<SharedString>> = const { RefCell::new(None) };
    }

    pub(super) fn record(family: &SharedString) {
        RENDERED_BUTTON_FAMILY.with_borrow_mut(|slot| *slot = Some(family.clone()));
    }

    pub(super) fn last_rendered_family() -> Option<String> {
        RENDERED_BUTTON_FAMILY.with_borrow(|slot| slot.as_ref().map(ToString::to_string))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn button_sizes_cover_three_fixed_heights_with_lg_default() {
        assert_eq!(ButtonSize::default(), ButtonSize::Lg);
        assert_eq!(ButtonSize::Sm.height_px(), 28.0);
        assert_eq!(ButtonSize::Compact.height_px(), 30.0);
        assert_eq!(ButtonSize::Md.height_px(), 32.0);
        assert_eq!(ButtonSize::Pill.height_px(), 34.0);
        assert_eq!(ButtonSize::Nav.height_px(), 38.0);
        assert_eq!(ButtonSize::Lg.height_px(), 40.0);
        assert_eq!(ButtonSize::Compact.horizontal_padding_px(), 12.0);
        assert_eq!(ButtonSize::Pill.horizontal_padding_px(), 14.0);
        assert_eq!(ButtonSize::Nav.horizontal_padding_px(), 14.0);
        assert_eq!(ButtonSize::Lg.horizontal_padding_px(), 14.0);
    }

    #[test]
    fn secondary_hover_brightens_in_dark_and_danger_hover_has_visible_delta() {
        let dark = Palette::dark();
        let (bg, _, hover) = variant_colors(&dark, ButtonVariant::Secondary);
        assert_eq!(bg, dark.surface_card);
        assert_eq!(hover, dark.surface_raised);
        assert!(
            hover.l > bg.l + 0.03,
            "深色 Secondary 悬停必须比常态提亮：bg={bg:?} hover={hover:?}"
        );

        let light = Palette::light();
        let (bg, _, hover) = variant_colors(&light, ButtonVariant::Secondary);
        assert_eq!(bg, light.surface_card);
        assert_eq!(hover, light.surface_raised);
        assert!(
            (bg.l - hover.l).abs() > 0.01,
            "浅色 Secondary 悬停也必须有清晰色差：bg={bg:?} hover={hover:?}"
        );

        for palette in [dark, light] {
            let (bg, _, hover) = variant_colors(&palette, ButtonVariant::Danger);
            assert!(
                (hover.l - bg.l).abs() > 0.03,
                "Danger 悬停必须与常态有可见色差：bg={bg:?} hover={hover:?}"
            );
            // 显式不透明色：避免经 opacity 透底破坏毛玻璃背景。
            assert_eq!(bg.a, 1.0);
            assert_eq!(hover.a, 1.0);
        }
    }
}

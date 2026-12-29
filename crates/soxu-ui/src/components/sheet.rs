//! 页签项与侧滑面板：40px 页签条、未读角标与 Sheet 抽屉。

use super::common::*;
use crate::assets::Icon;
use crate::motion::{Presence, PresenceClock};
use crate::theme::tokens;

/// 抽屉入场时长。
pub const SHEET_ENTER_MS: u64 = 220;
/// 抽屉退场时长。
pub const SHEET_EXIT_MS: u64 = 160;
/// 页签左右内边距。
const TAB_PADDING_X_PX: f32 = 10.0;
/// 页签最大宽度（超出后截断标题）。
const TAB_MAX_WIDTH_PX: f32 = 200.0;
/// 角标左右内边距。
const BADGE_PADDING_X_PX: f32 = 5.0;

/// 40px 页签条中的单个页签。
#[derive(gpui::IntoElement)]
pub struct TabItem {
    id: ElementId,
    label: SharedString,
    selected: bool,
    dirty: bool,
    badge: Option<SharedString>,
    close: Option<ClickHandler>,
    select: Option<ClickHandler>,
}

impl TabItem {
    /// 以稳定 id 与标题创建页签。
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            selected: false,
            dirty: false,
            badge: None,
            close: None,
            select: None,
        }
    }

    /// 选中态。
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 未保存标记（显示为圆点）。
    pub fn dirty(mut self, dirty: bool) -> Self {
        self.dirty = dirty;
        self
    }

    /// 未读 / 计数角标。
    pub fn badge(mut self, badge: impl Into<SharedString>) -> Self {
        self.badge = Some(badge.into());
        self
    }

    /// 关闭回调；提供后显示关闭按钮。
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.close = Some(Rc::new(handler));
        self
    }

    /// 切换回调。
    pub fn on_select(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for TabItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let labels = crate::labels::current(cx);
        let id = self.id.clone();
        let mut tab = div()
            .id(id.clone())
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(40.0))
            .px(px(TAB_PADDING_X_PX))
            .max_w(px(TAB_MAX_WIDTH_PX))
            .rounded(px(tokens::radius::RADIUS_SM_PX))
            .role(gpui::Role::Tab)
            .aria_label(self.label.clone())
            .aria_selected(self.selected)
            .text_size(px(tokens::typography::TEXT_CAPTION_PX))
            .text_color(if self.selected {
                palette.text_primary
            } else {
                palette.text_secondary
            })
            .when(self.selected, |tab| tab.bg(palette.interaction_selected))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.label.clone()),
            );
        if self.dirty {
            tab = tab.child(
                div()
                    .size(px(6.0))
                    .rounded_full()
                    .bg(palette.semantic_accent),
            );
        }
        if let Some(badge) = self.badge {
            tab = tab.child(
                div()
                    .px(px(BADGE_PADDING_X_PX))
                    .rounded_full()
                    .bg(palette.semantic_accent_soft)
                    .text_size(px(tokens::typography::TEXT_MICRO_PX))
                    .text_color(palette.semantic_accent)
                    .child(badge),
            );
        }
        if let Some(select) = self.select {
            tab = tab
                .cursor_pointer()
                .hover(|style| style.bg(palette.interaction_hover))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    select(window, cx);
                });
        }
        if let Some(close) = self.close {
            tab = tab.child(
                div()
                    .id(SharedString::from(format!("tab-close-{id:?}")))
                    .size(px(16.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .rounded(px(tokens::radius::RADIUS_XS_PX))
                    .a11y_button(labels.close.clone())
                    .hover(|style| style.bg(palette.interaction_pressed))
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        close(window, cx);
                    })
                    .child(Icon::X.render(12.0, palette.text_tertiary)),
            );
        }
        tab
    }
}

/// 侧滑抽屉的停靠方向。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SheetSide {
    /// 右侧（默认，配合右栏使用）。
    #[default]
    Right,
    /// 左侧。
    Left,
}

struct SheetFocus {
    focus: FocusHandle,
    previously_focused: Option<FocusHandle>,
    open: bool,
}

/// 侧滑抽屉：遮罩 + 面板 + 焦点闭环；退场期间由 `inert()` 阻断穿透。
#[derive(gpui::IntoElement)]
pub struct Sheet {
    id: ElementId,
    open: bool,
    side: SheetSide,
    width: f32,
    pane: Option<AnyElement>,
    on_dismiss: Option<ClickHandler>,
    label: Option<SharedString>,
}

impl Sheet {
    /// 以稳定 id 创建抽屉。
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            open: false,
            side: SheetSide::default(),
            width: 320.0,
            pane: None,
            on_dismiss: None,
            label: None,
        }
    }

    /// 开关状态。
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// 停靠方向。
    pub fn side(mut self, side: SheetSide) -> Self {
        self.side = side;
        self
    }

    /// 面板宽度。
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// 面板内容。
    pub fn pane(mut self, pane: impl IntoElement) -> Self {
        self.pane = Some(pane.into_any_element());
        self
    }

    /// 无障碍名称；缺省使用组件库对话框文案。
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// 点遮罩关闭。
    pub fn on_dismiss(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_dismiss = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Sheet {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let labels = crate::labels::current(cx);
        let focus_state = window.use_keyed_state(
            SharedString::from(format!("sheet-focus-{:?}", self.id)),
            cx,
            |_, cx| SheetFocus {
                focus: cx.focus_handle(),
                previously_focused: None,
                open: false,
            },
        );
        let focus = focus_state.read(cx).focus.clone();
        if focus_state.read(cx).open != self.open {
            focus_state.update(cx, |state, cx| {
                state.open = self.open;
                if self.open {
                    state.previously_focused = window.focused(cx);
                    let owner = focus_state.downgrade();
                    crate::popup::focus_after_layout_if(focus.clone(), window, move |cx| {
                        owner.upgrade().is_some_and(|owner| owner.read(cx).open)
                    });
                } else if let Some(previous) = state.previously_focused.take()
                    && (focus.contains_focused(window, cx) || window.focused(cx).is_none())
                {
                    previous.focus(window, cx);
                }
            });
        }

        let now = cx.background_executor().now();
        let presence = window.use_keyed_state(
            SharedString::from(format!("sheet-presence-{:?}", self.id)),
            cx,
            |_, _| PresenceClock::new_at(self.open, SHEET_ENTER_MS, SHEET_EXIT_MS, now),
        );
        let reduced = cx.reduce_motion();
        let phase = presence.update(cx, |clock, _| {
            clock.sync(self.open, now);
            clock.phase(now, reduced)
        });
        if matches!(phase, Presence::Entering(_) | Presence::Leaving(_)) {
            window.request_animation_frame();
        }
        if matches!(phase, Presence::Hidden) {
            return div().id(self.id).size_0();
        }

        let label = self
            .label
            .unwrap_or_else(|| labels.dialog_aria_label.clone());
        let amount = phase.amount();
        let slide = (1.0 - amount) * self.width;
        let signed_slide = if self.side == SheetSide::Right {
            slide
        } else {
            -slide
        };
        let panel = div()
            .id(SharedString::from(format!("sheet-panel-{:?}", self.id)))
            .debug_selector(|| "sheet-panel".into())
            .occlude()
            // 面板内点击不得冒泡到遮罩，否则抽屉会被误关。
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .relative()
            .left(px(signed_slide))
            .flex()
            .flex_col()
            .flex_none()
            .w(px(self.width))
            .h_full()
            .min_h_0()
            .bg(palette.surface_floating)
            .border_1()
            .border_color(palette.border_strong)
            .shadow(crate::theme::elevation::dialog_elevation(&palette))
            .a11y(gpui::Role::Dialog, label)
            .track_focus(&focus)
            .tab_group()
            .child(self.pane.unwrap_or_else(|| div().into_any_element()));

        let mut scrim_color = palette.surface_scrim;
        scrim_color.a *= amount;
        let dismiss = self.on_dismiss;
        let mut scrim = div()
            .id(SharedString::from(format!("sheet-scrim-{:?}", self.id)))
            .absolute()
            .inset_0()
            .flex()
            .overflow_hidden()
            .bg(scrim_color)
            .occlude()
            .when(self.side == SheetSide::Right, |scrim| scrim.justify_end())
            .child(panel);
        if phase.is_leaving() {
            scrim = scrim.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .debug_selector(|| "sheet-inert".into()),
            );
        }
        if !phase.is_leaving()
            && let Some(dismiss) = dismiss
        {
            scrim = scrim.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                dismiss(window, cx);
            });
        }
        scrim
    }
}

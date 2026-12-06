//! 右键上下文菜单：以指针位置为锚点、边缘吸附、键盘导航与 `Esc` 关闭。

use std::rc::Rc;

use gpui::{
    App, Bounds, ElementId, IntoElement, ParentElement, Pixels, Point, RenderOnce, SharedString,
    Size, Styled, Window, div, px,
};

use super::menu::{Menu, MenuItem, MenuState};
use super::popover::{PopupState, PopupSurface};

/// 上下文菜单默认宽度。
const CONTEXT_MENU_WIDTH_PX: f32 = 240.0;
/// 上下文菜单默认估测高度（用于四边翻转）。
const CONTEXT_MENU_HEIGHT_PX: f32 = 320.0;

type SelectHandler = Rc<dyn Fn(&ElementId, &mut Window, &mut App)>;

/// 上下文菜单：`PopupSurface`（指针锚点、无触发器矩形）+ `Menu` 的组合封装。
///
/// 定位完全交给 [`PopupSurface`] 的 `place()`：右下角自动向上 / 向左翻转并钳制在
/// 工作区内；条目超出可用高度时由内部滚动容器承接。
#[derive(gpui::IntoElement)]
pub struct ContextMenu {
    id: ElementId,
    state: gpui::Entity<PopupState>,
    menu_state: gpui::Entity<MenuState>,
    items: Vec<MenuItem>,
    position: Point<Pixels>,
    size: Size<Pixels>,
    trigger_bounds: Option<Bounds<Pixels>>,
    title: Option<gpui::SharedString>,
    on_select: Option<SelectHandler>,
    debug: Option<String>,
}

impl ContextMenu {
    /// 以稳定 id、浮层状态、菜单游标与条目创建上下文菜单。
    pub fn new(
        id: impl Into<ElementId>,
        state: &gpui::Entity<PopupState>,
        menu_state: &gpui::Entity<MenuState>,
        items: Vec<MenuItem>,
    ) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
            menu_state: menu_state.clone(),
            items,
            position: Point::default(),
            size: Size {
                width: px(CONTEXT_MENU_WIDTH_PX),
                height: px(CONTEXT_MENU_HEIGHT_PX),
            },
            trigger_bounds: None,
            title: None,
            on_select: None,
            debug: None,
        }
    }

    /// 指针锚点（通常是右键按下位置）。
    pub fn at(mut self, position: Point<Pixels>) -> Self {
        self.position = position;
        self
    }

    /// 估测面板尺寸，用于四边翻转。
    pub fn size(mut self, size: Size<Pixels>) -> Self {
        self.size = size;
        self
    }

    /// 可选触发器矩形；上下文菜单通常为 `None`（点外即关闭）。
    pub fn trigger_bounds(mut self, bounds: Option<Bounds<Pixels>>) -> Self {
        self.trigger_bounds = bounds;
        self
    }

    /// 分组标题。
    pub fn title(mut self, title: impl Into<gpui::SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// 条目确认回调。
    pub fn on_select(
        mut self,
        handler: impl Fn(&ElementId, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

    /// 登记测试用调试选择器（同时透传给浮层壳）。
    pub fn debug_selector(mut self, selector: impl Into<String>) -> Self {
        self.debug = Some(selector.into());
        self
    }
}

impl RenderOnce for ContextMenu {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state.clone();
        if let Some(bounds) = self.trigger_bounds {
            state.update(cx, |state, _| state.set_trigger_bounds(Some(bounds)));
        }
        let menu_state = self.menu_state.clone();
        let items = self.items;
        let title = self.title;
        let on_select = self.on_select;
        let id = self.id.clone();
        let menu_id = SharedString::from(format!("context-menu-{:?}", id));
        let mut surface = PopupSurface::new(id, state, self.position, self.size, move |_, _| {
            let mut menu = Menu::new(menu_id.clone(), items.clone(), menu_state.clone());
            if let Some(handler) = on_select.clone() {
                menu = menu.on_select(move |entry, window, cx| handler(entry, window, cx));
            }
            let mut column = div().flex().flex_col().min_w_0();
            if let Some(title) = title.clone() {
                column = column.child(
                    div()
                        .px(px(12.0))
                        .py(px(4.0))
                        .text_size(px(crate::theme::tokens::typography::TEXT_MICRO_PX))
                        .child(title),
                );
            }
            column.child(menu).into_any_element()
        });
        if let Some(debug) = self.debug {
            surface = surface.debug_selector(debug);
        }
        surface
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup::{KeyOutcome, PopupKey};
    use gpui::{AppContext as _, Context, IntoElement, Render, div, point, px, size};

    struct Host {
        state: gpui::Entity<PopupState>,
        menu: gpui::Entity<MenuState>,
        items: Vec<MenuItem>,
    }

    impl Host {
        fn new(cx: &mut gpui::Context<Self>, items: Vec<MenuItem>) -> Self {
            Self {
                state: cx.new(PopupState::new),
                menu: cx.new(|_| MenuState::new()),
                items,
            }
        }
    }

    impl Render for Host {
        fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let viewport = window.viewport_size();
            let anchor = point(viewport.width - px(6.0), viewport.height - px(6.0));
            div().size_full().child(
                ContextMenu::new("ctx-test", &self.state, &self.menu, self.items.clone())
                    .at(anchor)
                    .size(size(px(200.0), px(400.0)))
                    .debug_selector("ctx-surface"),
            )
        }
    }

    fn items(count: usize) -> Vec<MenuItem> {
        (0..count)
            .map(|index| MenuItem::entry(("ctx-item", index), format!("条目 {index}")))
            .collect()
    }

    #[gpui::test]
    fn context_menu_snaps_inside_the_viewport_and_closes_on_escape(cx: &mut gpui::TestAppContext) {
        let (host, cx) = cx.add_window_view(|_, cx| Host::new(cx, items(6)));
        let state = host.read_with(cx, |host, _| host.state.clone());
        cx.update(|_, app| state.update(app, |state, cx| state.open_at(None, None, cx)));
        cx.run_until_parked();
        // 首帧布局提交后才登记取焦请求，随后还需两帧让焦点稳定落入浮层。
        for _ in 0..4 {
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        let surface = cx
            .debug_bounds("ctx-surface")
            .expect("上下文菜单必须渲染出来");
        let viewport = cx.update(|window, _| window.viewport_size());
        assert!(surface.right() <= viewport.width, "右下角必须向左吸附");
        assert!(surface.bottom() <= viewport.height, "右下角必须向上翻转");
        assert!(surface.left() >= px(0.0) && surface.top() >= px(0.0));

        let focus = state.read_with(cx, |state, _| state.focus_handle());
        assert!(
            cx.update(|window, _| focus.is_focused(window)),
            "打开后两帧内焦点必须落入浮层（诊断断言）"
        );
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(
            !state.read_with(cx, |state, _| state.is_open()),
            "Esc 必须关闭上下文菜单"
        );
    }

    #[gpui::test]
    fn oversized_context_menu_scrolls_inside_the_work_area(cx: &mut gpui::TestAppContext) {
        let (host, cx) = cx.add_window_view(|_, cx| Host::new(cx, items(40)));
        let state = host.read_with(cx, |host, _| host.state.clone());
        cx.update(|_, app| state.update(app, |state, cx| state.open_at(None, None, cx)));
        cx.run_until_parked();
        // 首帧布局提交后才登记取焦请求，随后还需两帧让焦点稳定落入浮层。
        for _ in 0..4 {
            cx.update(|window, cx| window.simulate_next_frame(cx));
            cx.run_until_parked();
        }
        let surface = cx.debug_bounds("ctx-surface").expect("必须渲染");
        let viewport = cx.update(|window, _| window.viewport_size());
        assert!(
            surface.size.height <= viewport.height,
            "超长菜单必须被视口高度约束并启用内部滚动"
        );
        assert!(cx.debug_bounds("popup-scroll").is_some());
    }

    #[gpui::test]
    fn context_menu_key_states_stay_inside_the_popup(cx: &mut gpui::TestAppContext) {
        let (host, cx) = cx.add_window_view(|_, cx| Host::new(cx, items(3)));
        let state = host.read_with(cx, |host, _| host.state.clone());
        cx.update(|_, app| {
            state.update(app, |state, cx| {
                state.open_at(None, None, cx);
                state.set_ime_marked(true);
            })
        });
        assert_eq!(
            cx.update(
                |_, app| state.update(app, |state, cx| state.handle_key(PopupKey::Escape, cx))
            ),
            KeyOutcome::Ignored,
            "IME 组合态下 Esc 不得关闭菜单"
        );
        cx.update(|_, app| state.update(app, |state, _| state.set_ime_marked(false)));
        assert_eq!(
            cx.update(
                |_, app| state.update(app, |state, cx| state.handle_key(PopupKey::Escape, cx))
            ),
            KeyOutcome::Dismissed
        );
    }
}

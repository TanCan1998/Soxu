//! 完整菜单：`Entry` / `Submenu` / `Header` / `Separator` / `Custom` 与键盘导航。

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, Entity, InteractiveElement, IntoElement, KeyBinding, ParentElement,
    RenderOnce, SharedString, StatefulInteractiveElement, Styled, Window, actions, div,
    prelude::FluentBuilder, px,
};

use crate::a11y::A11yExt;
use crate::assets::{BrandIcon, Icon};
use crate::theme::{state as theme_state, tokens};

actions!(
    soxu_menu,
    [
        /// 高亮上移一项。
        MenuUp,
        /// 高亮下移一项。
        MenuDown,
        /// 跳到首个可选项。
        MenuHome,
        /// 跳到末个可选项。
        MenuEnd,
        /// 进入子菜单。
        MenuEnterSubmenu,
        /// 退回父菜单。
        MenuLeaveSubmenu,
        /// 确认当前项。
        MenuConfirm,
        /// 关闭当前菜单层。
        MenuEscape
    ]
);

/// 自绘条目的渲染闭包。
type CustomRender = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// 菜单项类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItemKind {
    /// 可点击条目。
    Entry,
    /// 含子菜单的条目。
    Submenu,
    /// 分组标题（不可聚焦）。
    Header,
    /// 分隔线（不可聚焦）。
    Separator,
    /// 宿主自绘条目。
    Custom,
}

/// 一个菜单项；`children` 仅在 [`MenuItemKind::Submenu`] 下有意义。
#[derive(Clone)]
pub struct MenuItem {
    /// 稳定身份，用于选择回调与测试断言。
    pub id: ElementId,
    /// 可见文案。
    pub label: SharedString,
    /// 类别。
    pub kind: MenuItemKind,
    /// 前导线性图标。
    pub icon: Option<Icon>,
    /// 前导品牌矢量（与 `icon` 互斥，优先渲染 `brand`）。
    pub brand: Option<BrandIcon>,
    /// 右侧快捷键徽标。
    pub kbd: Option<SharedString>,
    /// 禁用：保持占位、跳过键盘高亮。
    pub disabled: bool,
    /// 当前选中（如已启用的开关项）。
    pub selected: bool,
    /// 危险语义（绯红前景）。
    pub destructive: bool,
    /// 子项。
    pub children: Vec<Self>,
    /// 自绘内容。
    pub custom: Option<CustomRender>,
}

impl MenuItem {
    fn blank(id: impl Into<ElementId>, label: impl Into<SharedString>, kind: MenuItemKind) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            kind,
            icon: None,
            brand: None,
            kbd: None,
            disabled: false,
            selected: false,
            destructive: false,
            children: Vec::new(),
            custom: None,
        }
    }

    /// 可点击条目。
    pub fn entry(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self::blank(id, label, MenuItemKind::Entry)
    }

    /// 含子菜单的条目。
    pub fn submenu(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        children: Vec<Self>,
    ) -> Self {
        let mut item = Self::blank(id, label, MenuItemKind::Submenu);
        item.children = children;
        item
    }

    /// 分组标题。
    pub fn header(label: impl Into<SharedString>) -> Self {
        Self::blank("menu-header", label, MenuItemKind::Header)
    }

    /// 分隔线。
    pub fn separator(id: impl Into<ElementId>) -> Self {
        Self::blank(id, "", MenuItemKind::Separator)
    }

    /// 宿主自绘条目。
    pub fn custom(
        id: impl Into<ElementId>,
        render: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        let mut item = Self::blank(id, "", MenuItemKind::Custom);
        item.custom = Some(Rc::new(render));
        item
    }

    /// 前导线性图标。
    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// 前导品牌矢量。
    pub fn brand(mut self, brand: BrandIcon) -> Self {
        self.brand = Some(brand);
        self
    }

    /// 右侧快捷键提示。
    pub fn kbd(mut self, kbd: impl Into<SharedString>) -> Self {
        self.kbd = Some(kbd.into());
        self
    }

    /// 标记禁用（保持占位）。
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 标记选中。
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 标记危险语义。
    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// 该项能否成为键盘高亮目标。
    pub fn is_focusable(&self) -> bool {
        if self.disabled {
            return false;
        }
        matches!(
            self.kind,
            MenuItemKind::Entry | MenuItemKind::Submenu | MenuItemKind::Custom
        )
    }
}

/// 菜单选择状态：高亮游标与子菜单栈。
pub struct MenuState {
    active: Option<usize>,
    stack: Vec<usize>,
}

impl MenuState {
    /// 以空游标创建。
    pub fn new() -> Self {
        Self {
            active: None,
            stack: Vec::new(),
        }
    }

    /// 当前高亮项下标。
    pub fn active(&self) -> Option<usize> {
        self.active
    }

    /// 当前所在的子菜单路径（父项下标序列）。
    pub fn path(&self) -> &[usize] {
        &self.stack
    }

    /// 重置到给定项集合的首个可选项。
    pub fn reset(&mut self, items: &[MenuItem]) {
        self.stack.clear();
        self.active = first_focusable(items, 0);
    }

    /// 相对移动高亮，跳过禁用项、标题与分隔线。
    pub fn move_by(&mut self, items: &[MenuItem], delta: isize) {
        self.active = step(items, self.active, delta);
    }

    /// 跳到首个可选项。
    pub fn home(&mut self, items: &[MenuItem]) {
        self.active = first_focusable(items, 0);
    }

    /// 跳到末个可选项。
    pub fn end(&mut self, items: &[MenuItem]) {
        self.active = items.iter().rposition(MenuItem::is_focusable);
    }

    /// 当前层实际生效的条目集合（跟随子菜单路径）。
    pub fn current_items<'a>(&self, items: &'a [MenuItem]) -> &'a [MenuItem] {
        let mut current = items;
        for index in &self.stack {
            match current.get(*index) {
                Some(item) => current = &item.children,
                None => return current,
            }
        }
        current
    }

    /// 尝试进入当前项的子菜单；成功时返回子项列表长度。
    pub fn enter_submenu(&mut self, items: &[MenuItem]) -> Option<usize> {
        let index = self.active?;
        let item = self.current_items(items).get(index)?;
        if item.kind != MenuItemKind::Submenu || item.children.is_empty() {
            return None;
        }
        self.stack.push(index);
        self.active = first_focusable(&item.children, 0);
        Some(item.children.len())
    }

    /// 退出当前子菜单；返回退回到的父项下标。
    pub fn leave_submenu(&mut self, items: &[MenuItem]) -> Option<usize> {
        let parent = self.stack.pop()?;
        self.active = Some(parent);
        items.get(parent).is_some().then_some(parent)
    }

    /// 确认当前项：返回被激活条目的稳定 id。
    pub fn confirm(&self, items: &[MenuItem]) -> Option<ElementId> {
        let index = self.active?;
        let item = self.current_items(items).get(index)?;
        if item.is_focusable() && item.kind != MenuItemKind::Submenu {
            Some(item.id.clone())
        } else {
            None
        }
    }
}

impl Default for MenuState {
    fn default() -> Self {
        Self::new()
    }
}

fn first_focusable(items: &[MenuItem], from: usize) -> Option<usize> {
    items
        .iter()
        .enumerate()
        .skip(from)
        .find(|(_, item)| item.is_focusable())
        .map(|(index, _)| index)
}

fn step(items: &[MenuItem], from: Option<usize>, delta: isize) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    let len = items.len() as isize;
    let mut index = from.map_or(-1, |index| index as isize);
    for _ in 0..len {
        index = (index + delta).rem_euclid(len);
        if let Some(item) = items.get(index as usize)
            && item.is_focusable()
        {
            return Some(index as usize);
        }
    }
    from
}

type SelectHandler = Rc<dyn Fn(&ElementId, &mut Window, &mut App)>;

/// 菜单面板：键盘可导航、禁用项保留占位、危险项绯红前景。
/// 菜单面板最小宽度。
const MENU_MIN_WIDTH_PX: f32 = 220.0;

#[derive(gpui::IntoElement)]
pub struct Menu {
    id: ElementId,
    items: Vec<MenuItem>,
    state: Entity<MenuState>,
    on_select: Option<SelectHandler>,
}

impl Menu {
    /// 以稳定 id、条目集合与宿主持有的游标状态创建菜单。
    pub fn new(id: impl Into<ElementId>, items: Vec<MenuItem>, state: Entity<MenuState>) -> Self {
        Self {
            id: id.into(),
            items,
            state,
            on_select: None,
        }
    }

    /// 条目被确认（点击或键盘 `Enter` / `Space`）时的回调。
    pub fn on_select(
        mut self,
        handler: impl Fn(&ElementId, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Menu {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let items = self.items;
        let state = self.state;
        if state.read(cx).active().is_none() {
            state.update(cx, |state, _| state.reset(&items));
        }
        let active = state.read(cx).active();
        let on_select = self.on_select;
        let select_handler = on_select.clone();

        let mut panel = div()
            .id(self.id)
            .flex()
            .flex_col()
            .min_w(px(MENU_MIN_WIDTH_PX))
            .py(px(4.0))
            .role(gpui::Role::Menu)
            .key_context("SoxuMenu");

        let nav = state.clone();
        let nav_items = items.clone();
        panel = panel.on_action(move |_: &MenuUp, _, cx| {
            nav.update(cx, |state, cx| {
                state.move_by(&nav_items, -1);
                cx.notify();
            });
        });
        let nav = state.clone();
        let nav_items = items.clone();
        panel = panel.on_action(move |_: &MenuDown, _, cx| {
            nav.update(cx, |state, cx| {
                state.move_by(&nav_items, 1);
                cx.notify();
            });
        });
        let nav = state.clone();
        let nav_items = items.clone();
        panel = panel.on_action(move |_: &MenuHome, _, cx| {
            nav.update(cx, |state, cx| {
                state.home(&nav_items);
                cx.notify();
            });
        });
        let nav = state.clone();
        let nav_items = items.clone();
        panel = panel.on_action(move |_: &MenuEnd, _, cx| {
            nav.update(cx, |state, cx| {
                state.end(&nav_items);
                cx.notify();
            });
        });
        let nav = state.clone();
        let nav_items = items.clone();
        panel = panel.on_action(move |_: &MenuEnterSubmenu, _, cx| {
            nav.update(cx, |state, cx| {
                let _ = state.enter_submenu(&nav_items);
                cx.notify();
            });
        });
        let nav = state.clone();
        let nav_items = items.clone();
        panel = panel.on_action(move |_: &MenuLeaveSubmenu, _, cx| {
            nav.update(cx, |state, cx| {
                let _ = state.leave_submenu(&nav_items);
                cx.notify();
            });
        });
        let activate_handler = select_handler.clone();
        let nav = state.clone();
        let nav_items = items.clone();
        panel = panel.on_action(move |_: &MenuConfirm, window, cx| {
            let Some(id) = nav.read(cx).confirm(&nav_items) else {
                return;
            };
            if let Some(activate) = activate_handler.as_ref() {
                activate(&id, window, cx);
            }
        });

        for (index, item) in items.into_iter().enumerate() {
            match item.kind {
                MenuItemKind::Separator => {
                    panel = panel.child(
                        div()
                            .id(("menu-separator", index))
                            .h(px(1.0))
                            .mx(px(8.0))
                            .my(px(4.0))
                            .bg(palette.border_hairline),
                    );
                }
                MenuItemKind::Header => {
                    panel = panel.child(
                        div()
                            .id(("menu-header-row", index))
                            .px(px(12.0))
                            .py(px(4.0))
                            .text_size(px(tokens::typography::TEXT_MICRO_PX))
                            .text_color(palette.text_tertiary)
                            .child(item.label),
                    );
                }
                _ => {
                    let fg = if item.disabled {
                        palette.action_disabled_fg
                    } else if item.destructive {
                        palette.semantic_danger
                    } else {
                        palette.text_primary
                    };
                    let highlighted = active == Some(index) && !item.disabled;
                    let id = item.id.clone();
                    let activate = select_handler.clone();
                    let mut row = div()
                        .id(("menu-row", index))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .mx(px(4.0))
                        .px(px(8.0))
                        .h(px(32.0))
                        .rounded(px(tokens::radius::RADIUS_SM_PX))
                        .text_color(fg)
                        .a11y(gpui::Role::MenuItem, item.label.clone())
                        .a11y_disabled(item.disabled)
                        .when(highlighted, |row| row.bg(palette.interaction_hover))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(16.0))
                                .flex_shrink_0()
                                .when_some(item.brand, |slot, brand| slot.child(brand.render(16.0)))
                                .when_some(item.icon, |slot, icon| {
                                    slot.child(icon.render(16.0, fg))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(item.label.clone()),
                        )
                        .when(item.selected, |row| {
                            row.child(Icon::Check.render(14.0, palette.semantic_accent))
                        })
                        .when_some(item.kbd.clone(), |row, kbd| {
                            row.child(
                                div()
                                    .text_size(px(tokens::typography::TEXT_MICRO_PX))
                                    .text_color(palette.text_tertiary)
                                    .child(kbd),
                            )
                        })
                        .when(item.kind == MenuItemKind::Submenu, |row| {
                            row.child(Icon::ChevronRight.render(14.0, palette.text_tertiary))
                        });
                    if item.disabled {
                        row = row.cursor_default();
                    } else {
                        let activate = activate;
                        row = row
                            .cursor_pointer()
                            .hover(|style| style.bg(palette.interaction_hover));
                        if let Some(activate) = activate {
                            let target = id;
                            row = row.on_click(move |_, window, cx| activate(&target, window, cx));
                        }
                    }
                    panel = panel.child(row);
                }
            }
        }

        panel
    }
}

/// 注册菜单键位：`SoxuMenu` 与 `SoxuMenu > TextInput` / `SoxuMenu > Input`。
///
/// 全部使用字面平台键名，绝不向 `KeyBinding::new` 传 `"secondary-"`（会在解析期 panic）。
/// GPUI 按 `KeyContext` **深度优先**匹配、同深度才看注册顺序；`SoxuMenu > Input` 因
/// 上下文更深而天然优先于菜单层，无需依赖本函数的注册时机。
pub fn init(cx: &mut App) {
    let mut bindings = Vec::new();
    for context in ["SoxuMenu", "SoxuMenu > TextInput", "SoxuMenu > Input"] {
        bindings.extend([
            KeyBinding::new("up", MenuUp, Some(context)),
            KeyBinding::new("down", MenuDown, Some(context)),
            KeyBinding::new("home", MenuHome, Some(context)),
            KeyBinding::new("end", MenuEnd, Some(context)),
            KeyBinding::new("right", MenuEnterSubmenu, Some(context)),
            KeyBinding::new("left", MenuLeaveSubmenu, Some(context)),
            KeyBinding::new("enter", MenuConfirm, Some(context)),
            KeyBinding::new("escape", MenuEscape, Some(context)),
        ]);
    }
    cx.bind_keys(bindings);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items() -> Vec<MenuItem> {
        vec![
            MenuItem::header("会话"),
            MenuItem::entry("rename", "重命名"),
            MenuItem::entry("archive", "归档").disabled(true),
            MenuItem::submenu("more", "更多", vec![MenuItem::entry("copy-id", "复制 ID")]),
            MenuItem::separator("sep"),
            MenuItem::entry("delete", "删除").destructive(true),
        ]
    }

    #[test]
    fn navigation_skips_headers_separators_and_disabled_items() {
        let items = items();
        let mut state = MenuState::new();
        state.reset(&items);
        assert_eq!(state.active(), Some(1), "首个可选项是第一条 Entry");
        state.move_by(&items, 1);
        assert_eq!(state.active(), Some(3), "必须跳过禁用项");
        state.move_by(&items, 1);
        assert_eq!(state.active(), Some(5), "必须跳过分隔线");
        state.move_by(&items, 1);
        assert_eq!(state.active(), Some(1), "末尾回到首个可选项");
        state.end(&items);
        assert_eq!(state.active(), Some(5));
        state.home(&items);
        assert_eq!(state.active(), Some(1));
    }

    #[test]
    fn submenu_entry_and_leave_track_the_path() {
        let items = items();
        let mut state = MenuState::new();
        state.reset(&items);
        state.move_by(&items, 1);
        assert_eq!(state.active(), Some(3));
        assert_eq!(state.enter_submenu(&items), Some(1));
        assert_eq!(state.path(), &[3]);
        assert_eq!(state.confirm(&items), Some("copy-id".into()));
        assert_eq!(state.leave_submenu(&items), Some(3));
        assert!(state.path().is_empty());
    }

    #[test]
    fn confirm_ignores_disabled_and_submenu_rows() {
        let items = items();
        let mut state = MenuState::new();
        state.reset(&items);
        state.active = Some(2);
        assert_eq!(state.confirm(&items), None, "禁用项不得确认");
        state.active = Some(3);
        assert_eq!(state.confirm(&items), None, "子菜单父项只负责展开");
    }

    #[test]
    fn empty_menu_has_no_focusable_item_and_does_not_divide_by_zero() {
        let items: Vec<MenuItem> = vec![MenuItem::separator("only")];
        let mut state = MenuState::new();
        state.reset(&items);
        assert_eq!(state.active(), None);
        state.move_by(&items, 1);
        assert_eq!(state.active(), None);
        assert_eq!(state.confirm(&items), None);
        assert_eq!(state.enter_submenu(&items), None);
    }
}

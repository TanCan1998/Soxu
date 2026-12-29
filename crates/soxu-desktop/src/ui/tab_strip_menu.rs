//! 页签上下文菜单：条目构造、打开与选择（从 `tab_strip.rs` 拆分，保持渲染文件 ≤ 500 行）。

use gpui::{
    App, ClipboardItem, Context, ElementId, Entity, FocusHandle, IntoElement, Point, Subscription,
    WeakEntity,
};
use soxu_ui::Icon as IconName;
use soxu_ui::popup::{ContextMenu, MenuItem, MenuState, PopupState, activate_popover};

use crate::i18n::{I18n, MsgKey};
use crate::ui::state::WorkbenchAction;
use crate::ui::views::WorkbenchHost;

/// 菜单条目稳定 ID。
const CLOSE_ID: &str = "tab-menu:close";
const CLOSE_OTHERS_ID: &str = "tab-menu:close-others";
const COPY_TITLE_ID: &str = "tab-menu:copy-title";
const SWITCH_ID: &str = "tab-menu:switch";

/// 页签上下文菜单打开目标。
#[derive(Clone)]
pub(super) struct TabMenuTarget {
    pub(super) session_id: String,
    pub(super) title: String,
    pub(super) position: Point<gpui::Pixels>,
    pub(super) selected: bool,
}

/// 页签上下文菜单宿主状态（每个页签条一份，keyed state 跨帧持有）。
pub(super) struct TabMenuState {
    pub(super) popup: Entity<PopupState>,
    pub(super) menu: Entity<MenuState>,
    pub(super) target: Option<TabMenuTarget>,
    pub(super) others: Vec<String>,
    pub(super) popup_sub: Option<Subscription>,
}

pub(super) fn element_id_name(id: &ElementId) -> Option<&str> {
    match id {
        ElementId::Name(name) => Some(name.as_ref()),
        _ => None,
    }
}

fn tab_menu_items(i18n: &I18n, target: &TabMenuTarget, has_others: bool) -> Vec<MenuItem> {
    vec![
        MenuItem::entry(CLOSE_ID, i18n.msg(MsgKey::TabsCloseTab)).icon(IconName::X),
        MenuItem::entry(CLOSE_OTHERS_ID, i18n.msg(MsgKey::ShellWindowClose))
            .icon(IconName::Archive)
            .disabled(!has_others),
        MenuItem::separator("tab-menu-sep"),
        MenuItem::entry(COPY_TITLE_ID, i18n.msg(MsgKey::CommonCopy)).icon(IconName::Copy),
        MenuItem::entry(SWITCH_ID, i18n.msg(MsgKey::LegacyE2InboxJump))
            .icon(IconName::GitBranch)
            .disabled(target.selected),
    ]
}

pub(super) struct TabMenuRequest<'a, V: WorkbenchHost> {
    pub(super) i18n: &'a I18n,
    pub(super) menu_state: &'a Entity<TabMenuState>,
    pub(super) weak: &'a WeakEntity<V>,
    pub(super) session_id: &'a str,
    pub(super) title: &'a str,
    pub(super) selected: bool,
    pub(super) others: Vec<String>,
    pub(super) position: Point<gpui::Pixels>,
    pub(super) restore: Option<FocusHandle>,
}

pub(super) fn open_tab_context_menu<V: WorkbenchHost>(
    request: TabMenuRequest<'_, V>,
    cx: &mut App,
) {
    let target = TabMenuTarget {
        session_id: request.session_id.to_owned(),
        title: request.title.to_owned(),
        position: request.position,
        selected: request.selected,
    };
    let items = tab_menu_items(request.i18n, &target, !request.others.is_empty());
    let restore = request.restore;
    request.menu_state.update(cx, |state, cx| {
        state.target = Some(target);
        state.others = request.others.clone();
        state.menu.update(cx, |menu, cx| {
            menu.reset(&items);
            cx.notify();
        });
        state.popup.update(cx, |popup, cx| {
            popup.open_at(None, restore, cx);
            cx.notify();
        });
        activate_popover(cx, &state.popup);
        cx.notify();
    });
    let _ = request.weak.update(cx, |_, cx| cx.notify());
}

pub(super) fn render_tab_context_menu<V: WorkbenchHost>(
    menu_state: &Entity<TabMenuState>,
    weak: &WeakEntity<V>,
    i18n: &I18n,
    cx: &Context<V>,
) -> Option<gpui::AnyElement> {
    let visible = {
        let state = menu_state.read(cx);
        let popup = state.popup.read(cx);
        popup.is_open() || popup.is_leaving()
    };
    if !visible {
        return None;
    }
    let (popup, menu, target, others) = {
        let state = menu_state.read(cx);
        (
            state.popup.clone(),
            state.menu.clone(),
            state.target.clone()?,
            state.others.clone(),
        )
    };
    let items = tab_menu_items(i18n, &target, !others.is_empty());
    let popup_for_menu = popup.clone();
    let popup_action = popup;
    let weak_action = weak.clone();
    let session_id = target.session_id.clone();
    let title = target.title.clone();
    Some(
        ContextMenu::new("tab-context-menu", &popup_for_menu, &menu, items)
            .at(target.position)
            .debug_selector("tab-context-menu")
            .on_select(move |id, window, app| {
                if let Some(name) = element_id_name(id) {
                    match name {
                        CLOSE_ID => {
                            let action = WorkbenchAction::CloseTab(session_id.clone());
                            let _ = weak_action.update(app, |shell, cx| {
                                shell.dispatch_workbench(action.clone(), window, cx);
                            });
                        }
                        CLOSE_OTHERS_ID => {
                            for other in &others {
                                let action = WorkbenchAction::CloseTab(other.clone());
                                let _ = weak_action.update(app, |shell, cx| {
                                    shell.dispatch_workbench(action.clone(), window, cx);
                                });
                            }
                        }
                        COPY_TITLE_ID => {
                            app.write_to_clipboard(ClipboardItem::new_string(title.clone()));
                        }
                        SWITCH_ID => {
                            let action = WorkbenchAction::ActivateSession(session_id.clone());
                            let _ = weak_action.update(app, |shell, cx| {
                                shell.dispatch_workbench(action.clone(), window, cx);
                            });
                        }
                        _ => return,
                    }
                }
                popup_action.update(app, |state, cx| state.begin_close(cx));
                let _ = weak_action.update(app, |_, cx| cx.notify());
            })
            .into_any_element(),
    )
}

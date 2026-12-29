//! Diff 补丁行右键上下文菜单（鼠标右击 + `Shift+F10`）：复制行内容、复制 `path:line`、折叠/展开块。

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext, Context, ElementId, Entity, IntoElement, Pixels, Point,
    SharedString, Subscription, WeakEntity, Window,
};
use soxu_ui::Icon;
use soxu_ui::popup::{ContextMenu, MenuItem, MenuState, PopupState, activate_popover};

use super::parse::DiffSide;
use super::virtualize::FoldedHunks;
use crate::right_panel::PanelHost;

/// 菜单条目稳定 ID。
const COPY_LINE_ID: &str = "diff-menu:copy-line";
const COPY_PATH_LINE_ID: &str = "diff-menu:copy-path-line";
const TOGGLE_FOLD_ID: &str = "diff-menu:toggle-fold";

/// 上下文菜单触发时携带的行语义（由虚拟列表可见行构造）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowMenuPayload {
    /// 原始补丁行下标。
    pub line_index: usize,
    /// 行所属侧别（统一视图为 `None`）。
    pub side: Option<DiffSide>,
    /// 所属区段 `(头行下标, 结束下标)`。
    pub hunk: Option<(usize, usize)>,
    /// 当前选中文件路径。
    pub path: Option<String>,
    /// 用于 `path:line` 的行号。
    pub line_number: Option<u32>,
    /// 原始行文本（不含增删前缀标记）。
    pub text: String,
}

/// 行级菜单打开回调：`(payload, 指针位置, window, app)`。
pub(crate) type RowMenuHandler = Rc<dyn Fn(RowMenuPayload, Point<Pixels>, &mut Window, &mut App)>;

/// 当前打开的补丁行菜单内容。
#[derive(Clone, Debug)]
struct DiffMenuTarget {
    position: Point<Pixels>,
    path: Option<String>,
    line_number: Option<u32>,
    line_text: String,
    hunk_header: Option<usize>,
    hunk_lines: usize,
    /// 打开时的视图代数；切换文件/基准/补丁后视为过期目标。
    generation: u64,
}

#[derive(Default)]
struct DiffMenuInner {
    popup: Option<Entity<PopupState>>,
    menu: Option<Entity<MenuState>>,
    open: Option<DiffMenuTarget>,
    generation: u64,
    _popup_sub: Option<Subscription>,
}

/// 补丁行上下文菜单宿主状态：跨克隆共享（Rc），由右栏状态持有。
#[derive(Clone, Default)]
pub(crate) struct DiffMenuHost(Rc<RefCell<DiffMenuInner>>);

impl std::fmt::Debug for DiffMenuHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.0.borrow();
        f.debug_struct("DiffMenuHost")
            .field("has_open", &inner.open.is_some())
            .finish()
    }
}

impl PartialEq for DiffMenuHost {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for DiffMenuHost {}

impl DiffMenuHost {
    /// 确保浮层与菜单游标实体已创建（首帧在视图上下文中惰性创建）。
    pub(crate) fn ensure_entities<V: PanelHost>(
        &self,
        cx: &mut Context<V>,
    ) -> (Entity<PopupState>, Entity<MenuState>) {
        let existing = {
            let inner = self.0.borrow();
            match (&inner.popup, &inner.menu) {
                (Some(popup), Some(menu)) => Some((popup.clone(), menu.clone())),
                _ => None,
            }
        };
        if let Some(pair) = existing {
            return pair;
        }
        let popup = cx.new(PopupState::new);
        let menu = cx.new(|_| MenuState::new());
        let popup_sub = cx.observe(&popup, |_, _, cx| cx.notify());
        let mut inner = self.0.borrow_mut();
        inner.popup = Some(popup.clone());
        inner.menu = Some(menu.clone());
        inner._popup_sub = Some(popup_sub);
        (popup, menu)
    }

    /// 开始退场清算（切换文件/基准/工作区时调用）；保留目标直到 `PopupSurface`
    /// 完成 `finish_close`，绝不直接清空 `open` 绕过退场动画与还焦。
    pub(crate) fn reset(&self, cx: &mut App) {
        let (popup, open) = {
            let inner = self.0.borrow();
            (inner.popup.clone(), inner.open.is_some())
        };
        if let Some(popup) = popup {
            let (is_open, is_leaving) = {
                let state = popup.read(cx);
                (state.is_open(), state.is_leaving())
            };
            if is_open || is_leaving {
                popup.update(cx, |state, cx| state.begin_close(cx));
                return;
            }
        }
        if open {
            self.0.borrow_mut().open = None;
        }
    }

    /// 标记当前菜单目标已过期（切换文件/基准/补丁时调用），下一渲染帧正常退场。
    pub(crate) fn invalidate(&self) {
        let mut inner = self.0.borrow_mut();
        inner.generation = inner.generation.wrapping_add(1);
    }

    /// 目标过期时触发退场清算（由具备 `App` 上下文的渲染帧调用）。
    pub(crate) fn reset_if_stale(&self, cx: &mut App) {
        let stale = {
            let inner = self.0.borrow();
            inner
                .open
                .as_ref()
                .is_some_and(|target| target.generation != inner.generation)
        };
        if stale {
            self.reset(cx);
        }
    }

    /// 浮层是否仍处于打开或退场阶段。
    fn popup_visible(&self, cx: &App) -> bool {
        self.0.borrow().popup.as_ref().is_some_and(|popup| {
            let state = popup.read(cx);
            state.is_open() || state.is_leaving()
        })
    }

    /// 退场清算完毕后清理陈旧目标。
    fn clear_if_closed(&self, cx: &App) {
        let has_target = self.0.borrow().open.is_some();
        if has_target && !self.popup_visible(cx) {
            self.0.borrow_mut().open = None;
        }
    }
}

fn element_id_name(id: &ElementId) -> Option<&str> {
    match id {
        ElementId::Name(name) => Some(name.as_ref()),
        _ => None,
    }
}

fn diff_menu_items(target: &DiffMenuTarget, folded: &FoldedHunks) -> Vec<MenuItem> {
    let copy_label = SharedString::from(crate::i18n::tr("common.copy"));
    let path_line_label =
        SharedString::from(format!("{} path:line", crate::i18n::tr("common.copy")));
    let fold_label = match target.hunk_header {
        Some(header) => {
            let hidden = target.hunk_lines;
            if folded.contains(header) {
                crate::i18n::timeline_text::diff_expand_label(hidden)
            } else {
                crate::i18n::timeline_text::diff_collapse_label(hidden)
            }
        }
        None => crate::i18n::timeline_text::diff_collapse_label(0),
    };
    vec![
        MenuItem::entry(COPY_LINE_ID, copy_label).icon(Icon::Copy),
        MenuItem::entry(COPY_PATH_LINE_ID, path_line_label)
            .icon(Icon::Hash)
            .disabled(target.path.is_none() || target.line_number.is_none()),
        MenuItem::separator("diff-menu-sep"),
        MenuItem::entry(TOGGLE_FOLD_ID, SharedString::from(fold_label))
            .icon(Icon::ChevronDown)
            .disabled(target.hunk_header.is_none()),
    ]
}

fn target_from_payload(payload: RowMenuPayload, position: Point<Pixels>) -> DiffMenuTarget {
    let (hunk_header, hunk_lines) = match payload.hunk {
        Some((header, end)) => (Some(header), end.saturating_sub(header).saturating_sub(1)),
        None => (None, 0),
    };
    DiffMenuTarget {
        position,
        path: payload.path,
        line_number: payload.line_number,
        line_text: payload.text,
        hunk_header,
        hunk_lines,
        generation: 0,
    }
}

/// 以指定指针锚点打开补丁行上下文菜单：重置游标、登记单活互斥并取焦到浮层。
pub(crate) fn open_diff_menu_at<V: PanelHost>(
    host: &DiffMenuHost,
    folded: &FoldedHunks,
    weak: &WeakEntity<V>,
    payload: RowMenuPayload,
    position: Point<Pixels>,
    window: &mut Window,
    app: &mut App,
) {
    let mut target = target_from_payload(payload, position);
    let items = diff_menu_items(&target, folded);
    let restore = window.focused(app);
    let (popup, menu) = {
        let mut inner = host.0.borrow_mut();
        let Some(popup) = inner.popup.clone() else {
            return;
        };
        let Some(menu) = inner.menu.clone() else {
            return;
        };
        target.generation = inner.generation;
        inner.open = Some(target);
        (popup, menu)
    };
    menu.update(app, |state, cx| {
        state.reset(&items);
        cx.notify();
    });
    popup.update(app, |state, cx| {
        state.open_at(None, restore, cx);
        cx.notify();
    });
    activate_popover(app, &popup);
    let _ = weak.update(app, |_, cx| cx.notify());
}

/// 渲染当前打开的补丁行上下文菜单（未打开时返回 `None`）。
pub(crate) fn diff_context_menu<V: PanelHost>(
    host: &DiffMenuHost,
    folded: &FoldedHunks,
    weak: &WeakEntity<V>,
    cx: &App,
) -> Option<AnyElement> {
    host.clear_if_closed(cx);
    if !host.popup_visible(cx) {
        return None;
    }
    let (popup, menu, target) = {
        let inner = host.0.borrow();
        (
            inner.popup.clone()?,
            inner.menu.clone()?,
            inner.open.clone()?,
        )
    };
    let items = diff_menu_items(&target, folded);
    let folded_action = folded.clone();
    let host_action = host.clone();
    let weak_action = weak.clone();
    Some(
        ContextMenu::new("diff-context-menu", &popup, &menu, items)
            .at(target.position)
            .debug_selector("diff-context-menu")
            .on_select(move |id, _window, app| {
                if let Some(name) = element_id_name(id)
                    && let Some(active) = host_action.0.borrow().open.clone()
                {
                    match name {
                        COPY_LINE_ID => {
                            app.write_to_clipboard(gpui::ClipboardItem::new_string(
                                active.line_text.clone(),
                            ));
                        }
                        COPY_PATH_LINE_ID => {
                            if let (Some(path), Some(line)) =
                                (active.path.as_ref(), active.line_number)
                            {
                                app.write_to_clipboard(gpui::ClipboardItem::new_string(format!(
                                    "{path}:{line}"
                                )));
                            }
                        }
                        TOGGLE_FOLD_ID => {
                            if let Some(header) = active.hunk_header {
                                folded_action.toggle(header);
                                let _ = weak_action.update(app, |_, cx| cx.notify());
                            }
                        }
                        _ => return,
                    }
                }
                popup.update(app, |state, cx| state.begin_close(cx));
                let _ = weak_action.update(app, |_, cx| cx.notify());
            })
            .into_any_element(),
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn menu_items_expose_copy_and_fold_labels() {
        let folded = FoldedHunks::new();
        let target = target_from_payload(
            RowMenuPayload {
                line_index: 2,
                side: None,
                hunk: Some((0, 5)),
                path: Some("src/lib.rs".to_owned()),
                line_number: Some(12),
                text: "let x = 1;".to_owned(),
            },
            Point::default(),
        );
        let items = diff_menu_items(&target, &folded);
        let names: Vec<String> = items
            .iter()
            .filter_map(|item| match &item.id {
                ElementId::Name(name) => Some(name.to_string()),
                _ => None,
            })
            .collect();
        assert!(names.contains(&COPY_LINE_ID.to_owned()));
        assert!(names.contains(&COPY_PATH_LINE_ID.to_owned()));
        assert!(names.contains(&TOGGLE_FOLD_ID.to_owned()));
        assert!(!items[0].disabled && !items[1].disabled && !items[3].disabled);
        assert!(items[3].label.contains('4'), "折叠标签应包含隐藏行数");
        folded.toggle(0);
        let expanded = diff_menu_items(&target, &folded);
        assert!(
            expanded[3].label.contains('4'),
            "展开态仍应按隐藏行数生成提示"
        );
    }
}

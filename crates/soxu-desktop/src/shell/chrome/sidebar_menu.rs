//! 左栏上下文菜单与置顶状态实现（从 `sidebar_rows.rs` 拆分，保持渲染文件 ≤ 500 行）。

use gpui::{
    AnyElement, ClipboardItem, Context, ElementId, Entity, FocusHandle, IntoElement, Pixels, Point,
    SharedString, WeakEntity,
};
use soxu_ui::Icon;
use soxu_ui::popup::{ContextMenu, MenuItem, MenuState, PopupState, activate_popover};

use crate::i18n::LocalizedStr;
use crate::shell::chrome::ChromeActions;
use crate::ui::state::WorkbenchAction;
use crate::ui::tree::{SidebarRow, SidebarRowKind};

use super::SidebarView;

/// 菜单条目稳定 ID。
const PIN_ID: &str = "sidebar-menu:pin";
const OPEN_ID: &str = "sidebar-menu:open";
const ARCHIVE_ID: &str = "sidebar-menu:archive";
const RESTORE_ID: &str = "sidebar-menu:restore";
const FORGET_ID: &str = "sidebar-menu:forget";
const COPY_PATH_ID: &str = "sidebar-menu:copy-path";
const TOGGLE_ID: &str = "sidebar-menu:toggle";

const PIN_ACTION: LocalizedStr = LocalizedStr::new("sidebar.pinAction");
const UNPIN_ACTION: LocalizedStr = LocalizedStr::new("sidebar.unpinAction");
const OPEN_SESSION_ACTION: LocalizedStr = LocalizedStr::new("legacy.e2.inbox_jump");
const ARCHIVE_ACTION: LocalizedStr = LocalizedStr::new("sidebar.archiveAction");
const RESTORE_ACTION: LocalizedStr = LocalizedStr::new("sidebar.restore");
const COPY_ACTION: LocalizedStr = LocalizedStr::new("common.copy");
const OPEN_TREE_ACTION: LocalizedStr = LocalizedStr::new("shell.sidebar.open_worktree");
pub(super) const RECOVERY_STATUS: LocalizedStr = LocalizedStr::new("status.failed");
pub(super) const RECOVERY_DIAG: LocalizedStr = LocalizedStr::new("legacy.e2.diagnostics_title");

/// 左栏上下文菜单打开目标。
#[derive(Clone)]
pub(super) struct SidebarMenuTarget {
    pub(super) row: SidebarRow,
    pub(super) position: Point<Pixels>,
    pub(super) pinned: bool,
}

/// 非归档工作区的稳定标识（置顶集合键）。
pub(super) fn workspace_id(row: &SidebarRow) -> Option<&str> {
    match &row.kind {
        SidebarRowKind::Workspace { workspace_id, .. } => Some(workspace_id.as_str()),
        _ => None,
    }
}

fn element_id_name(id: &ElementId) -> Option<&str> {
    match id {
        ElementId::Name(name) => Some(name.as_ref()),
        _ => None,
    }
}

fn menu_entry(id: &'static str, label: LocalizedStr, icon: Icon) -> MenuItem {
    MenuItem::entry(id, SharedString::from(label.text())).icon(icon)
}

/// 为树行构造上下文菜单条目（按行语义给出可用动作，空行/分组不提供菜单）。
pub(super) fn menu_items(row: &SidebarRow, pinned: bool) -> Vec<MenuItem> {
    match &row.kind {
        SidebarRowKind::Workspace { .. } => {
            let pin = if pinned {
                menu_entry(PIN_ID, UNPIN_ACTION, Icon::Star)
            } else {
                menu_entry(PIN_ID, PIN_ACTION, Icon::Star)
            };
            vec![
                pin,
                menu_entry(OPEN_ID, OPEN_SESSION_ACTION, Icon::GitBranch),
                menu_entry(ARCHIVE_ID, ARCHIVE_ACTION, Icon::Archive),
                MenuItem::separator("sidebar-menu-sep"),
                copy_path_item(row),
                menu_entry(
                    FORGET_ID,
                    LocalizedStr::new(crate::i18n::MsgKey::WorkspaceForgetAction.as_str()),
                    Icon::Trash2,
                ),
            ]
        }
        SidebarRowKind::Project { .. } => vec![
            menu_entry(TOGGLE_ID, OPEN_TREE_ACTION, Icon::Folder),
            copy_path_item(row),
        ],
        SidebarRowKind::QuickChat { .. } => vec![
            menu_entry(OPEN_ID, OPEN_SESSION_ACTION, Icon::MessageSquare),
            menu_entry(ARCHIVE_ID, ARCHIVE_ACTION, Icon::Archive),
        ],
        SidebarRowKind::ArchivedWorkspace { .. } => {
            vec![menu_entry(RESTORE_ID, RESTORE_ACTION, Icon::Archive)]
        }
        SidebarRowKind::ArchivedQuickChat { .. } | SidebarRowKind::ArchivedSession { .. } => {
            vec![menu_entry(RESTORE_ID, RESTORE_ACTION, Icon::Archive)]
        }
        SidebarRowKind::QuickChatGroup
        | SidebarRowKind::ArchivedGroup
        | SidebarRowKind::Empty { .. } => Vec::new(),
    }
}

fn copy_path_item(row: &SidebarRow) -> MenuItem {
    let item = menu_entry(COPY_PATH_ID, COPY_ACTION, Icon::Copy);
    item.disabled(row.subtitle.is_none())
}

fn open_action(row: &SidebarRow) -> Option<WorkbenchAction> {
    match &row.kind {
        SidebarRowKind::Workspace { workspace_id, .. } => {
            Some(WorkbenchAction::ActivateWorkspace(workspace_id.clone()))
        }
        SidebarRowKind::QuickChat { chat_id } => {
            Some(WorkbenchAction::ActivateSession(chat_id.clone()))
        }
        _ => None,
    }
}

fn archive_action(row: &SidebarRow) -> Option<WorkbenchAction> {
    match &row.kind {
        SidebarRowKind::Workspace { workspace_id, .. } => {
            Some(WorkbenchAction::SetWorkspaceArchived {
                workspace_id: workspace_id.clone(),
                archived: true,
            })
        }
        SidebarRowKind::QuickChat { chat_id } => Some(WorkbenchAction::SetArchived {
            target: soxu_protocol::SessionTarget::QuickChat {
                chat_id: chat_id.clone(),
            },
            archived: true,
        }),
        _ => None,
    }
}

fn restore_action(row: &SidebarRow) -> Option<WorkbenchAction> {
    match &row.kind {
        SidebarRowKind::ArchivedWorkspace { workspace_id } => {
            Some(WorkbenchAction::SetWorkspaceArchived {
                workspace_id: workspace_id.clone(),
                archived: false,
            })
        }
        SidebarRowKind::ArchivedQuickChat { chat_id } => Some(WorkbenchAction::SetArchived {
            target: soxu_protocol::SessionTarget::QuickChat {
                chat_id: chat_id.clone(),
            },
            archived: false,
        }),
        SidebarRowKind::ArchivedSession { session_id } => {
            Some(WorkbenchAction::SetSessionArchived {
                session_id: session_id.clone(),
                archived: false,
            })
        }
        _ => None,
    }
}

fn toggle_action(row: &SidebarRow) -> Option<WorkbenchAction> {
    match &row.kind {
        SidebarRowKind::Project { project_id } => Some(WorkbenchAction::ToggleTreeNode(format!(
            "project:{project_id}"
        ))),
        _ => None,
    }
}

/// 渲染当前打开的上下文菜单；选择后派发动作并关闭浮层。
pub(super) fn render_context_menu(
    target: &SidebarMenuTarget,
    popup: &Entity<PopupState>,
    menu_state: &Entity<MenuState>,
    actions: &ChromeActions,
    weak: &WeakEntity<SidebarView>,
) -> AnyElement {
    let items = menu_items(&target.row, target.pinned);
    let popup_for_menu = popup.clone();
    let popup = popup.clone();
    let row = target.row.clone();
    let actions = actions.clone();
    let weak_action = weak.clone();
    ContextMenu::new("sidebar-context-menu", &popup_for_menu, menu_state, items)
        .at(target.position)
        .debug_selector("sidebar-context-menu")
        .on_select(move |id, window, app| {
            if let Some(name) = element_id_name(id) {
                match name {
                    PIN_ID => {
                        let _ = weak_action.update(app, |view, cx| {
                            view.toggle_pin(row.clone());
                            cx.notify();
                        });
                    }
                    OPEN_ID => {
                        if let Some(action) = open_action(&row) {
                            actions.send(action, window, app);
                        }
                    }
                    ARCHIVE_ID => {
                        if let Some(action) = archive_action(&row) {
                            actions.send(action, window, app);
                        }
                    }
                    FORGET_ID => {
                        if let Some(id) = workspace_id(&row) {
                            actions.send(
                                WorkbenchAction::ForgetWorkspace(id.to_owned()),
                                window,
                                app,
                            );
                        }
                    }
                    RESTORE_ID => {
                        if let Some(action) = restore_action(&row) {
                            actions.send(action, window, app);
                        }
                    }
                    TOGGLE_ID => {
                        if let Some(action) = toggle_action(&row) {
                            actions.send(action, window, app);
                        }
                    }
                    COPY_PATH_ID => {
                        if let Some(path) = row.subtitle.clone() {
                            app.write_to_clipboard(ClipboardItem::new_string(path));
                        }
                    }
                    _ => {}
                }
            }
            popup.update(app, |state, cx| state.begin_close(cx));
            let _ = weak_action.update(app, |_, cx| cx.notify());
        })
        .into_any_element()
}

impl SidebarView {
    /// 打开树行上下文菜单并取焦到浮层，记录原焦点供关闭后归还。
    pub(super) fn open_context_menu(
        &mut self,
        row: SidebarRow,
        pinned: bool,
        position: Point<Pixels>,
        restore: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        let items = menu_items(&row, pinned);
        self.menu_target = Some(SidebarMenuTarget {
            row,
            position,
            pinned,
        });
        self.menu_state.update(cx, |menu, cx| {
            menu.reset(&items);
            cx.notify();
        });
        self.popup.update(cx, |popup, cx| {
            popup.open_at(None, restore, cx);
            cx.notify();
        });
        activate_popover(cx, &self.popup);
        cx.notify();
    }

    /// 列表刷新或目标节点被移除时正常退场清算（保留目标直到 `finish_close`）。
    pub(super) fn close_context_menu(&mut self, cx: &mut Context<Self>) {
        let popup = self.popup.read(cx);
        if popup.is_open() || popup.is_leaving() {
            self.popup.update(cx, |popup, cx| popup.begin_close(cx));
        }
    }

    /// 浮层是否仍可见（打开或退场中）。
    pub(super) fn menu_visible(&self, cx: &Context<Self>) -> bool {
        let popup = self.popup.read(cx);
        popup.is_open() || popup.is_leaving()
    }

    /// 退场清算完成后清空陈旧菜单目标。
    pub(super) fn clear_closed_menu_target(&mut self, cx: &Context<Self>) {
        if self.menu_target.is_some() && !self.menu_visible(cx) {
            self.menu_target = None;
        }
    }

    /// 切换工作区置顶状态（即时重排左栏顶部「已置顶」分区）。
    pub(super) fn toggle_pin(&mut self, row: SidebarRow) {
        let Some(workspace_id) = workspace_id(&row).map(str::to_owned) else {
            return;
        };
        if let Some(index) = self
            .pinned
            .iter()
            .position(|pinned| workspace_id_of(pinned) == Some(workspace_id.as_str()))
        {
            self.pinned.remove(index);
            return;
        }
        let mut row = row;
        row.depth = 0;
        row.archived = false;
        self.pinned.push(row);
    }

    /// 快照刷新后同步已置顶行的最新状态（保持置顶区顺序不变），并剔除已归档或已删除项。
    pub(super) fn sync_pinned(&mut self, rows: &[SidebarRow]) {
        self.pinned = sync_pinned_rows(rows, std::mem::take(&mut self.pinned));
    }
}

/// 仅保留快照中仍存在且未归档的工作区置顶行，防止僵尸项同时出现在「已置顶」与「已归档」。
pub(super) fn sync_pinned_rows(rows: &[SidebarRow], pinned: Vec<SidebarRow>) -> Vec<SidebarRow> {
    let mut kept = Vec::with_capacity(pinned.len());
    for row in pinned {
        let Some(id) = workspace_id(&row).map(str::to_owned) else {
            continue;
        };
        let Some(fresh) = rows
            .iter()
            .find(|candidate| workspace_id(candidate) == Some(id.as_str()) && !candidate.archived)
        else {
            continue;
        };
        let mut replaced = fresh.clone();
        replaced.depth = 0;
        kept.push(replaced);
    }
    kept
}

fn workspace_id_of(row: &SidebarRow) -> Option<&str> {
    workspace_id(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tabs::TabStatus;

    fn workspace_row(workspace_id: &str, label: &str, archived: bool) -> SidebarRow {
        SidebarRow {
            kind: SidebarRowKind::Workspace {
                workspace_id: workspace_id.to_owned(),
                project_id: "project".to_owned(),
            },
            label: label.to_owned(),
            subtitle: None,
            intent: None,
            status: TabStatus::Idle,
            depth: 1,
            expandable: false,
            expanded: false,
            badge: None,
            active: false,
            archived,
            needs_recovery: false,
            recovery_reason: None,
        }
    }

    fn archived_workspace_row(workspace_id: &str) -> SidebarRow {
        SidebarRow {
            kind: SidebarRowKind::ArchivedWorkspace {
                workspace_id: workspace_id.to_owned(),
            },
            label: workspace_id.to_owned(),
            subtitle: None,
            intent: None,
            status: TabStatus::Idle,
            depth: 1,
            expandable: false,
            expanded: false,
            badge: None,
            active: false,
            archived: true,
            needs_recovery: false,
            recovery_reason: None,
        }
    }

    #[test]
    fn workspace_menu_exposes_registration_removal() {
        let items = menu_items(&workspace_row("local", "fixture", false), false);
        assert!(
            items
                .iter()
                .any(|item| element_id_name(&item.id) == Some(FORGET_ID) && !item.disabled)
        );
    }

    #[test]
    fn sync_pinned_rows_drops_archived_and_deleted_workspaces() {
        let pinned = vec![
            workspace_row("w-active", "旧标签", false),
            workspace_row("w-archived", "已归档", false),
            workspace_row("w-deleted", "已删除", false),
        ];
        let rows = vec![
            workspace_row("w-active", "新标签", false),
            archived_workspace_row("w-archived"),
        ];
        let synced = sync_pinned_rows(&rows, pinned);
        assert_eq!(synced.len(), 1, "已归档与快照中已删除的置顶项必须剔除");
        assert_eq!(workspace_id(&synced[0]), Some("w-active"));
        assert_eq!(synced[0].label, "新标签", "保留项应刷新为快照最新标签");
        assert_eq!(synced[0].depth, 0, "置顶行始终以根层级展示");
    }
}

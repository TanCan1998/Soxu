//! 侧栏、工作区选择、页签及通用工作台操作。

use super::*;
use crate::i18n::text::state as copy;

impl WorkbenchState {
    pub(super) fn dispatch_navigation(
        &mut self,
        action: WorkbenchAction,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        match action {
            WorkbenchAction::ToggleSidebar => {
                if ctx.sidebar_narrow {
                    return self.toggle_sidebar_drawer(ctx.now_ms);
                }
                self.sidebar.visible = !self.sidebar.visible;
                Vec::new()
            }
            WorkbenchAction::ToggleInspector => {
                // 窄屏：右栏是**抽屉覆盖层**，不参与并排布局，也不改并排可见性。
                if ctx.narrow {
                    match self
                        .overlay
                        .toggle_right_drawer(FocusReturn::InspectorToggle)
                    {
                        OverlayOpen::Opened => {
                            let mut effects = vec![Effect::Focus(FocusTarget::RightPanelRoot)];
                            effects.extend(self.ensure_active_tab_loaded());
                            return effects;
                        }
                        OverlayOpen::AlreadyOpen => return Vec::new(),
                        OverlayOpen::RejectedModalLock => {
                            self.warn_locked(copy::RIGHT_DRAWER, ctx.now_ms);
                            return Vec::new();
                        }
                    }
                }
                self.inspector.visible = !self.inspector.visible;
                if self.inspector.visible {
                    // 唤出右栏同时把键盘焦点送进去（`Ctrl/Cmd+J` 的完整语义），
                    // 并确保当前页签的数据已发起过请求。
                    let mut effects = vec![Effect::Focus(FocusTarget::RightPanelRoot)];
                    effects.extend(self.ensure_active_tab_loaded());
                    effects
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::SetPanelWidth { panel, width } => {
                self.panel_mut(panel).set_width(panel, width);
                Vec::new()
            }
            WorkbenchAction::ResetPanelWidth(panel) => {
                self.panel_mut(panel).reset_width(panel);
                vec![Effect::ApplyPreferences]
            }
            WorkbenchAction::ToggleTreeNode(key) => {
                if !self.expanded.remove(&key) {
                    self.expanded.insert(key);
                }
                Vec::new()
            }
            WorkbenchAction::ActivateWorkspace(workspace_id) => self.select_workspace(workspace_id),
            WorkbenchAction::ActivateSession(session_id) => self.activate_session(&session_id, ctx),
            WorkbenchAction::OpenTab(tab) => {
                self.tabs.open(tab);
                Vec::new()
            }
            WorkbenchAction::CloseTab(session_id) => self.close_tabs(vec![session_id], ctx),
            WorkbenchAction::CloseTabs(ids) => self.close_tabs(ids, ctx),
            WorkbenchAction::CloseActiveTab => self.close_tabs(
                self.tabs
                    .active_id()
                    .map(str::to_owned)
                    .into_iter()
                    .collect(),
                ctx,
            ),
            WorkbenchAction::CycleTab(delta) => {
                self.tabs.cycle_active(delta);
                Vec::new()
            }
            WorkbenchAction::RefreshSnapshot => vec![Effect::ResyncSnapshot],
            _ => unreachable!("action routed to the wrong domain"),
        }
    }

    fn close_tabs(&mut self, ids: Vec<String>, ctx: &ActionContext<'_>) -> Vec<Effect> {
        if self.allow_close_tabs(&ids, ctx) {
            for id in ids {
                self.tabs.close(&id);
            }
        }
        Vec::new()
    }

    pub(super) fn toggle_sidebar_drawer(&mut self, now_ms: u64) -> Vec<Effect> {
        match self.overlay.toggle_left_drawer(FocusReturn::SidebarToggle) {
            OverlayOpen::Opened if self.overlay.left_drawer_open() => {
                vec![Effect::Focus(FocusTarget::LeftDrawer)]
            }
            OverlayOpen::Opened => vec![Effect::RestoreLeftDrawerFocus],
            OverlayOpen::AlreadyOpen => Vec::new(),
            OverlayOpen::RejectedModalLock => {
                self.warn_locked(copy::LEFT_DRAWER, now_ms);
                Vec::new()
            }
        }
    }

    pub(super) fn panel_mut(&mut self, panel: PanelId) -> &mut PanelState {
        match panel {
            PanelId::Sidebar => &mut self.sidebar,
            PanelId::Inspector => &mut self.inspector,
        }
    }
}

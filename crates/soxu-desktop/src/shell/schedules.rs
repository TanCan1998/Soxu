//! 标题栏调度列表，按当前工作区读取守护进程权威数据。

use gpui::{Context, IntoElement, ParentElement, Styled, Window, div, prelude::*, px};
use soxu_protocol::{DaemonFeature, ListSchedulesRequest, RpcCommand, ScheduleSummary};
use soxu_ui::components::{Button, ButtonVariant, Dialog};
use soxu_ui::sp;

use super::WorkbenchShell;
use crate::i18n::{MsgKey, text::shell as copy};
use crate::layout::PanelVisibility;
use crate::ui::requests::{PendingRequestKind, RequestContext};
use crate::ui::state::WorkbenchAction;
use crate::ui::views::WorkbenchHost;

pub(super) enum SchedulePanel {
    Loading(String),
    Loaded(Vec<ScheduleSummary>),
    Failed(String),
}

impl WorkbenchShell {
    pub(super) fn open_schedules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.modal_open() || self.schedule_panel.is_some() {
            return;
        }
        self.schedule_return_focus = window.focused(cx);
        let Some(workspace_id) = self.active_workspace_id() else {
            self.schedule_panel = Some(SchedulePanel::Failed(copy::SELECT_WORKSPACE.to_owned()));
            cx.notify();
            return;
        };
        if !self.daemon.status.supports(DaemonFeature::Schedules) {
            self.schedule_panel = Some(SchedulePanel::Failed(
                copy::SCHEDULES_UNAVAILABLE.to_owned(),
            ));
            cx.notify();
            return;
        }
        self.schedule_panel = Some(SchedulePanel::Loading(workspace_id.clone()));
        self.send_request_with_context(
            PendingRequestKind::ListSchedules,
            RpcCommand::ListSchedules(ListSchedulesRequest {
                workspace_id: workspace_id.clone(),
            }),
            Some(RequestContext::Schedules { workspace_id }),
            cx,
        );
        cx.notify();
    }

    pub(super) fn set_schedule_result(
        &mut self,
        workspace_id: &str,
        panel: SchedulePanel,
        cx: &mut Context<Self>,
    ) {
        if matches!(&self.schedule_panel, Some(SchedulePanel::Loading(id)) if id == workspace_id)
            && self.active_workspace_id().as_deref() == Some(workspace_id)
        {
            self.schedule_panel = Some(panel);
            cx.notify();
        }
    }

    pub(super) fn close_schedules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.schedule_panel = None;
        if let Some(focus) = self.schedule_return_focus.take() {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn schedules_dialog(&self, cx: &Context<Self>) -> Option<Dialog> {
        let panel = self.schedule_panel.as_ref()?;
        let shell = cx.weak_entity();
        let dismiss = move |window: &mut Window, app: &mut gpui::App| {
            let _ = shell.update(app, |shell, cx| shell.close_schedules(window, cx));
        };
        let body = match panel {
            SchedulePanel::Loading(_) => div()
                .child(self.i18n.msg(MsgKey::CommonLoading))
                .into_any_element(),
            SchedulePanel::Failed(reason) => div().child(reason.clone()).into_any_element(),
            SchedulePanel::Loaded(schedules) if schedules.is_empty() => div()
                .child(self.i18n.msg(MsgKey::SchedulesEmpty))
                .into_any_element(),
            SchedulePanel::Loaded(schedules) => div()
                .id("schedule-results")
                .max_h(px(crate::tokens::layout::BREAKPOINT_ULTRA_COMPACT_PX))
                .overflow_y_scroll()
                .children(schedules.iter().map(|schedule| {
                    div()
                        .p(sp(8.0))
                        .child(schedule.name.as_str().to_owned())
                        .children(schedule.next_run_at.map(|at| div().child(at.to_rfc3339())))
                }))
                .into_any_element(),
        };
        Some(
            Dialog::new("schedule-list-dialog")
                .on_dismiss(dismiss.clone())
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .gap(sp(12.0))
                        .p(sp(20.0))
                        .child(self.i18n.msg(MsgKey::SchedulesTitle))
                        .child(body)
                        .child(
                            Button::new("schedule-list-close", self.i18n.msg(MsgKey::CommonCancel))
                                .variant(ButtonVariant::Ghost)
                                .on_click(dismiss),
                        ),
                ),
        )
    }

    pub(super) fn open_history_from_titlebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.modal_open() {
            return;
        }
        if self.current_plan().sidebar == PanelVisibility::Docked {
            if !self.state.sidebar.visible {
                self.dispatch_workbench(WorkbenchAction::ToggleSidebar, window, cx);
            }
        } else if !self.state.overlay.left_drawer_open() {
            self.dispatch_workbench(WorkbenchAction::ToggleSidebar, window, cx);
        }
        if !self.state.import_history_open {
            self.dispatch_workbench(WorkbenchAction::ToggleImportHistory, window, cx);
        }
    }
}

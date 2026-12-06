//! 标题栏调度看板：读取/新建/停用/删除/立即运行，全部走权威 RPC。

use crate::i18n::wave_e2_text as e2;
use gpui::{Context, ParentElement, Styled, WeakEntity, Window, div, px};
use soxu_protocol::{
    DaemonFeature, IdempotencyKey, ListSchedulesRequest, RpcCommand, ScheduleRetryPolicy,
    ScheduleState, ScheduleSummary, ScheduleTrigger, ScheduleValidityWindow,
};
use soxu_ui::components::{Button, ButtonVariant, Dialog};
use soxu_ui::sp;

use super::WorkbenchShell;
use crate::i18n::{MsgKey, text::shell as copy};
use crate::layout::PanelVisibility;
use crate::schedules::{CadenceKind, SCHEDULE_HIT_TARGET_MIN_PX, ScheduleForm, view};
use crate::ui::requests::{PendingRequestKind, RequestContext, ScheduleWriteAction};
use crate::ui::state::WorkbenchAction;
use crate::ui::views::WorkbenchHost;

/// 调度看板状态（数据来自守护进程；表单在内存中）。
pub(super) struct SchedulePanel {
    workspace_id: String,
    rows: Option<Vec<ScheduleSummary>>,
    error: Option<String>,
    form_open: bool,
    kind: CadenceKind,
    selected: Option<String>,
}

impl SchedulePanel {
    fn new(workspace_id: String) -> Self {
        Self {
            workspace_id,
            rows: None,
            error: None,
            form_open: false,
            kind: CadenceKind::default(),
            selected: None,
        }
    }

    /// 列表回填。
    pub(super) fn set_loaded(&mut self, rows: Vec<ScheduleSummary>) {
        self.error = None;
        self.rows = Some(rows);
    }

    /// 失败回填（保留已加载列表）。
    pub(super) fn set_failed(&mut self, reason: String) {
        self.error = Some(reason);
    }
}

impl WorkbenchShell {
    pub(super) fn open_schedules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.modal_open() || self.schedule_panel.is_some() {
            return;
        }
        self.schedule_return_focus = window.focused(cx);
        let Some(workspace_id) = self.state.active_workspace().map(str::to_owned) else {
            let mut panel = SchedulePanel::new(String::new());
            panel.set_failed(copy::SELECT_WORKSPACE.to_owned());
            self.schedule_panel = Some(panel);
            cx.notify();
            return;
        };
        if !self.daemon.status.supports(DaemonFeature::Schedules) {
            let mut panel = SchedulePanel::new(workspace_id);
            panel.set_failed(copy::SCHEDULES_UNAVAILABLE.to_owned());
            self.schedule_panel = Some(panel);
            cx.notify();
            return;
        }
        self.schedule_panel = Some(SchedulePanel::new(workspace_id));
        self.reload_schedules(cx);
        cx.notify();
    }

    /// 重新拉取当前工作区的调度清单。
    pub(super) fn reload_schedules(&mut self, cx: &mut Context<Self>) {
        let Some(workspace_id) = self
            .schedule_panel
            .as_ref()
            .map(|panel| panel.workspace_id.clone())
        else {
            return;
        };
        self.send_request_with_context(
            PendingRequestKind::ListSchedules,
            RpcCommand::ListSchedules(ListSchedulesRequest {
                workspace_id: workspace_id.clone(),
            }),
            Some(RequestContext::Schedules { workspace_id }),
            cx,
        );
    }

    /// 列表结局回填（按工作区避免串台）。
    pub(super) fn set_schedule_result(
        &mut self,
        workspace_id: &str,
        rows: Result<Vec<ScheduleSummary>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.schedule_panel.as_mut() else {
            return;
        };
        if panel.workspace_id != workspace_id {
            return;
        }
        match rows {
            Ok(rows) => panel.set_loaded(rows),
            Err(reason) => panel.set_failed(reason),
        }
        cx.notify();
    }

    pub(super) fn close_schedules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.schedule_panel = None;
        if let Some(focus) = self.schedule_return_focus.take() {
            focus.focus(window, cx);
        }
        cx.notify();
    }

    fn toggle_schedule_form(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.schedule_panel.as_mut() {
            panel.form_open = !panel.form_open;
            if panel.form_open {
                let kind = panel.kind;
                let value = kind.default_value().to_owned();
                let (name, value_field, agent, prompt) =
                    self.overlay_host.read(cx).schedule_fields();
                name.update(cx, |field, cx| field.set_value("", cx));
                value_field.update(cx, |field, cx| field.set_value(&value, cx));
                agent.update(cx, |field, cx| field.set_value("", cx));
                prompt.update(cx, |field, cx| field.set_value("", cx));
            }
        }
        cx.notify();
    }

    fn set_schedule_kind(&mut self, kind: CadenceKind, cx: &mut Context<Self>) {
        if let Some(panel) = self.schedule_panel.as_mut() {
            panel.kind = kind;
            let value = kind.default_value().to_owned();
            let (_, value_field, _, _) = self.overlay_host.read(cx).schedule_fields();
            value_field.update(cx, |field, cx| field.set_value(&value, cx));
        }
        cx.notify();
    }

    /// 用表单控件当前文本提交新建。
    fn submit_schedule(&mut self, cx: &mut Context<Self>) {
        let Some(workspace_id) = self
            .schedule_panel
            .as_ref()
            .map(|panel| panel.workspace_id.clone())
        else {
            return;
        };
        let (name_field, value_field, agent_field, prompt_field) =
            self.overlay_host.read(cx).schedule_fields();
        let mut form = ScheduleForm {
            name: name_field.read(cx).text().trim().to_owned(),
            kind: self
                .schedule_panel
                .as_ref()
                .map_or(CadenceKind::default(), |panel| panel.kind),
            value: value_field.read(cx).text().trim().to_owned(),
            agent_id: agent_field.read(cx).text().trim().to_owned(),
            prompt: prompt_field.read(cx).text().trim().to_owned(),
            paused: false,
        };
        form.name = form.name.trim().to_owned();
        if !form.filled() {
            if let Some(panel) = self.schedule_panel.as_mut() {
                panel.set_failed(e2::SCHEDULE_FIELDS_REQUIRED.to_owned());
            }
            cx.notify();
            return;
        }
        let (cadence, name) = match (form.cadence(), form.schedule_name()) {
            (Ok(cadence), Ok(name)) => (cadence, name),
            (Err(reason), _) | (_, Err(reason)) => {
                if let Some(panel) = self.schedule_panel.as_mut() {
                    panel.set_failed(reason);
                }
                cx.notify();
                return;
            }
        };
        let Ok(idempotency_key) =
            IdempotencyKey::try_from(format!("schedule-{}-{}", form.name, self.now_ms))
        else {
            return;
        };
        self.send_request_with_context(
            PendingRequestKind::ScheduleCreate,
            RpcCommand::CreateSchedule(soxu_protocol::CreateScheduleRequest {
                workspace_id: workspace_id.clone(),
                name,
                cadence,
                trigger: ScheduleTrigger {
                    agent_id: form.agent_id.clone(),
                    model_id: None,
                    permission: None,
                    text: form.prompt.clone(),
                },
                validity: ScheduleValidityWindow {
                    starts_at: None,
                    expires_at: None,
                },
                retry: ScheduleRetryPolicy {
                    max_attempts: 1,
                    backoff_seconds: 30,
                },
                idempotency_key,
                paused: form.paused,
            }),
            Some(RequestContext::ScheduleCreate {
                workspace_id: workspace_id.clone(),
            }),
            cx,
        );
        if let Some(panel) = self.schedule_panel.as_mut() {
            panel.form_open = false;
        }
        cx.notify();
    }

    fn dispatch_schedule_action(
        &mut self,
        summary: ScheduleSummary,
        action: ScheduleWriteAction,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace_id) = self
            .schedule_panel
            .as_ref()
            .map(|panel| panel.workspace_id.clone())
        else {
            return;
        };
        let schedule_id = summary.schedule_id.clone();
        let command = match action {
            ScheduleWriteAction::Pause => {
                RpcCommand::DisableSchedule(soxu_protocol::PauseScheduleRequest {
                    schedule_id: schedule_id.clone(),
                    paused: summary.state == ScheduleState::Active,
                })
            }
            ScheduleWriteAction::Delete => {
                RpcCommand::DeleteSchedule(soxu_protocol::DeleteScheduleRequest {
                    schedule_id: schedule_id.clone(),
                })
            }
            ScheduleWriteAction::Trigger => {
                let Ok(key) = IdempotencyKey::try_from(format!(
                    "trigger-{}-{}",
                    schedule_id.as_str(),
                    self.now_ms
                )) else {
                    return;
                };
                RpcCommand::TriggerSchedule(soxu_protocol::TriggerScheduleRequest {
                    schedule_id: schedule_id.clone(),
                    idempotency_key: key,
                })
            }
        };
        self.send_request_with_context(
            PendingRequestKind::ScheduleAction,
            command,
            Some(RequestContext::ScheduleAction {
                workspace_id,
                schedule_id: schedule_id.as_str().to_owned(),
                action,
            }),
            cx,
        );
    }

    pub(super) fn schedules_dialog(&self, cx: &Context<Self>) -> Option<Dialog> {
        let panel = self.schedule_panel.as_ref()?;
        let shell: WeakEntity<Self> = cx.weak_entity();
        let dismiss = {
            let shell = shell.clone();
            move |window: &mut Window, app: &mut gpui::App| {
                let _ = shell.update(app, |shell, cx| shell.close_schedules(window, cx));
            }
        };
        let rows = panel.rows.clone().unwrap_or_default();
        let selected = panel.selected.clone();
        let error = panel.error.clone();
        let form_preview = panel.form_open.then(|| {
            let kind = panel.kind;
            let form = ScheduleForm {
                kind,
                value: {
                    let (_, value_field, _, _) = self.overlay_host.read(cx).schedule_fields();
                    value_field.read(cx).text().trim().to_owned()
                },
                name: String::new(),
                agent_id: String::new(),
                prompt: String::new(),
                paused: false,
            };
            (kind, form.next_runs(chrono::Utc::now()))
        });
        let (name, value, agent, prompt) = self.overlay_host.read(cx).schedule_fields();
        let fields = view::BoardFields {
            name: &name,
            value: &value,
            agent: &agent,
            prompt: &prompt,
        };
        let handlers = {
            let select_shell = shell.clone();
            let pause_shell = shell.clone();
            let trigger_shell = shell.clone();
            let delete_shell = shell.clone();
            let form_shell = shell.clone();
            let kind_shell = shell.clone();
            let submit_shell = shell.clone();
            view::BoardHandlers {
                select: std::rc::Rc::new(move |id, _, app| {
                    let _ = select_shell.update(app, |shell, cx| {
                        if let Some(panel) = shell.schedule_panel.as_mut() {
                            panel.selected = Some(id);
                        }
                        cx.notify();
                    });
                }),
                toggle_pause: std::rc::Rc::new(move |summary, _, app| {
                    let _ = pause_shell.update(app, |shell, cx| {
                        shell.dispatch_schedule_action(summary, ScheduleWriteAction::Pause, cx)
                    });
                }),
                trigger: std::rc::Rc::new(move |summary, _, app| {
                    let _ = trigger_shell.update(app, |shell, cx| {
                        shell.dispatch_schedule_action(summary, ScheduleWriteAction::Trigger, cx)
                    });
                }),
                delete: std::rc::Rc::new(move |summary, _, app| {
                    let _ = delete_shell.update(app, |shell, cx| {
                        shell.dispatch_schedule_action(summary, ScheduleWriteAction::Delete, cx)
                    });
                }),
                toggle_form: std::rc::Rc::new(move |window, app| {
                    let _ =
                        form_shell.update(app, |shell, cx| shell.toggle_schedule_form(window, cx));
                }),
                set_kind: std::rc::Rc::new(move |kind, _, app| {
                    let _ = kind_shell.update(app, |shell, cx| shell.set_schedule_kind(kind, cx));
                }),
                submit: std::rc::Rc::new(move |_, app| {
                    let _ = submit_shell.update(app, |shell, cx| shell.submit_schedule(cx));
                }),
            }
        };
        let board = view::render(
            &rows,
            selected.as_deref(),
            error.as_deref(),
            form_preview,
            &fields,
            &handlers,
            &crate::theme::theme_state::current(cx).palette(),
        );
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
                        .child(div().min_h(px(SCHEDULE_HIT_TARGET_MIN_PX)).child(board))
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

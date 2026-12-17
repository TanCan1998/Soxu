//! 标题栏调度看板：读取/新建/停用/删除/立即运行，全部走权威 RPC。

use crate::i18n::wave_e2_text as e2;
use gpui::{Context, Window};
use soxu_protocol::{
    DaemonFeature, IdempotencyKey, ListSchedulesRequest, RpcCommand, ScheduleRetryPolicy,
    ScheduleState, ScheduleSummary, ScheduleTrigger, ScheduleValidityWindow,
};

use super::WorkbenchShell;
use crate::i18n::text::shell as copy;
use crate::schedules::{CadenceKind, ScheduleForm, view};
use crate::ui::requests::{PendingRequestKind, RequestContext, ScheduleWriteAction};
use crate::ui::state::WorkbenchAction;
use crate::ui::views::WorkbenchHost;

/// 调度看板状态（数据来自守护进程；表单在内存中）。
pub(super) struct SchedulePanel {
    pub(in crate::shell) workspace_id: String,
    pub(in crate::shell) rows: Option<Vec<ScheduleSummary>>,
    pub(in crate::shell) error: Option<String>,
    /// `error` 的显式 UI 结构化来源；外部文本为 `None`。
    pub(in crate::shell) error_source: Option<crate::i18n::LocalizedSource>,
    pub(in crate::shell) form_open: bool,
    pub(in crate::shell) kind: CadenceKind,
    pub(in crate::shell) selected: Option<String>,
    /// 正在编辑的定义标识（`None` 为新建）。
    pub(in crate::shell) editing: Option<String>,
    /// 列表代次：旧工作区/旧代次的回包不得覆盖新列表。
    pub(in crate::shell) generation: u64,
    /// 当前能力位（新建/提交与心跳栏共用）。
    pub(in crate::shell) caps: view::BoardCaps,
}

impl SchedulePanel {
    fn new(workspace_id: String) -> Self {
        Self {
            workspace_id,
            rows: None,
            error: None,
            error_source: None,
            form_open: false,
            kind: CadenceKind::default(),
            selected: None,
            editing: None,
            generation: 0,
            caps: view::BoardCaps::default(),
        }
    }

    /// 列表回填。
    pub(super) fn set_loaded(&mut self, rows: Vec<ScheduleSummary>) {
        self.error = None;
        self.error_source = None;
        self.rows = Some(rows);
    }

    /// 推进代次并返回新值（每次发起列表请求）。
    pub(super) fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    /// 失败回填（原始外部文本，保留已加载列表）。
    pub(super) fn set_failed(&mut self, reason: String) {
        self.error = Some(reason);
        self.error_source = None;
    }

    /// 失败回填（UI 结构化来源）。
    pub(super) fn set_failed_source(&mut self, source: crate::i18n::LocalizedSource) {
        self.error = Some(source.render());
        self.error_source = Some(source);
    }
}

impl WorkbenchShell {
    pub(super) fn open_schedules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.modal_open() || self.schedule_panel.is_some() {
            return;
        }
        self.schedule_return_focus = window.focused(cx);
        if self.daemon.status.state != crate::daemon::ConnectionState::Online {
            let mut panel = SchedulePanel::new(String::new());
            panel.set_failed_source(crate::i18n::LocalizedSource::from_localized(
                crate::i18n::text::OFFLINE_HINT,
            ));
            self.schedule_panel = Some(panel);
            cx.notify();
            return;
        }
        let Some(workspace_id) = self.state.active_workspace().map(str::to_owned) else {
            let mut panel = SchedulePanel::new(String::new());
            panel.set_failed_source(crate::i18n::LocalizedSource::from_localized(
                copy::SELECT_WORKSPACE,
            ));
            self.schedule_panel = Some(panel);
            cx.notify();
            return;
        };
        if !self.daemon.status.supports(DaemonFeature::Schedules) {
            let mut panel = SchedulePanel::new(workspace_id);
            panel.set_failed_source(crate::i18n::LocalizedSource::from_localized(
                copy::SCHEDULES_UNAVAILABLE,
            ));
            self.schedule_panel = Some(panel);
            cx.notify();
            return;
        }
        self.schedule_panel = Some(SchedulePanel::new(workspace_id));
        let caps = view::BoardCaps {
            schedules: self.daemon.status.supports(DaemonFeature::Schedules),
            heartbeats: self.daemon.status.supports(DaemonFeature::Heartbeats),
        };
        if let Some(panel) = self.schedule_panel.as_mut() {
            panel.caps = caps;
        }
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
        let generation = self
            .schedule_panel
            .as_mut()
            .map_or(0, SchedulePanel::next_generation);
        self.send_request_with_context(
            PendingRequestKind::ListSchedules,
            RpcCommand::ListSchedules(ListSchedulesRequest {
                workspace_id: workspace_id.clone(),
            }),
            Some(RequestContext::Schedules {
                workspace_id,
                generation,
            }),
            cx,
        );
    }

    /// 列表结局回填（按工作区与代次避免串台）。
    pub(super) fn set_schedule_result(
        &mut self,
        workspace_id: &str,
        generation: Option<u64>,
        rows: Result<Vec<ScheduleSummary>, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.schedule_panel.as_mut() else {
            return;
        };
        if panel.workspace_id != workspace_id {
            return;
        }
        if generation.is_some_and(|value| value < panel.generation) {
            // 旧代次回包绝不得覆盖更新的列表。
            return;
        }
        match rows {
            Ok(rows) => panel.set_loaded(rows),
            Err(reason) => panel.set_failed(reason),
        }
        cx.notify();
    }

    /// 列表请求失败（带显式 UI 结构化来源）。
    pub(super) fn set_schedule_failure_source(
        &mut self,
        workspace_id: &str,
        generation: Option<u64>,
        source: crate::i18n::LocalizedSource,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.schedule_panel.as_mut() else {
            return;
        };
        if panel.workspace_id != workspace_id {
            return;
        }
        if generation.is_some_and(|value| value < panel.generation) {
            return;
        }
        panel.set_failed_source(source);
        cx.notify();
    }

    pub(super) fn close_schedules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.schedule_panel = None;
        let previous = self.schedule_return_focus.take();
        soxu_ui::popup::restore_focus(previous.as_ref(), window, cx);
        cx.notify();
    }

    pub(in crate::shell) fn toggle_schedule_form(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.schedule_panel.as_mut() {
            panel.form_open = !panel.form_open;
            if panel.form_open {
                panel.editing = None;
                let kind = panel.kind;
                let value = kind.default_value().to_owned();
                let (name, value_field, agent, prompt) =
                    self.overlay_host.read(cx).schedule_fields();
                name.update(cx, |field, cx| field.set_value("", cx));
                value_field.update(cx, |field, cx| field.set_value(&value, cx));
                agent.update(cx, |field, cx| field.set_value("", cx));
                prompt.update(cx, |field, cx| field.set_value("", cx));
            } else {
                panel.editing = None;
            }
        }
        cx.notify();
    }

    /// 编辑已有定义：预填表单并将接下来的提交路由到 `UpdateSchedule`。
    pub(in crate::shell) fn begin_edit_schedule(
        &mut self,
        summary: ScheduleSummary,
        cx: &mut Context<Self>,
    ) {
        let kind = CadenceKind::from_cadence(&summary.cadence);
        if let Some(panel) = self.schedule_panel.as_mut() {
            panel.form_open = true;
            panel.editing = Some(summary.schedule_id.as_str().to_owned());
            panel.kind = kind;
            panel.selected = Some(summary.schedule_id.as_str().to_owned());
        }
        let value = match &summary.cadence {
            soxu_protocol::ScheduleCadence::Interval { every_seconds }
            | soxu_protocol::ScheduleCadence::Heartbeat { every_seconds, .. } => {
                every_seconds.to_string()
            }
            soxu_protocol::ScheduleCadence::Cron { expression, .. } => {
                expression.as_str().to_owned()
            }
        };
        let (name, value_field, agent, prompt) = self.overlay_host.read(cx).schedule_fields();
        name.update(cx, |field, cx| field.set_value(summary.name.as_str(), cx));
        value_field.update(cx, |field, cx| field.set_value(&value, cx));
        agent.update(cx, |field, cx| {
            field.set_value(&summary.trigger.agent_id, cx)
        });
        prompt.update(cx, |field, cx| field.set_value(&summary.trigger.text, cx));
        cx.notify();
    }

    /// 模板一键预填（不提交，不伪造服务端状态）。
    pub(in crate::shell) fn apply_schedule_template(
        &mut self,
        template: view::BoardTemplate,
        cx: &mut Context<Self>,
    ) {
        let (name, kind, value, prompt) = template.prefill();
        if let Some(panel) = self.schedule_panel.as_mut() {
            panel.form_open = true;
            panel.editing = None;
            panel.kind = kind;
        }
        let (name_field, value_field, agent_field, prompt_field) =
            self.overlay_host.read(cx).schedule_fields();
        name_field.update(cx, |field, cx| field.set_value(name.text(), cx));
        value_field.update(cx, |field, cx| field.set_value(value, cx));
        agent_field.update(cx, |field, cx| field.set_value("", cx));
        prompt_field.update(cx, |field, cx| field.set_value(prompt.text(), cx));
        cx.notify();
    }

    #[allow(dead_code)]
    /// 写操作失败：保留列表与表单草稿，只把原因显在错误行。
    pub(super) fn fail_schedule_write(
        &mut self,
        workspace_id: &str,
        reason: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.schedule_panel.as_mut()
            && panel.workspace_id == workspace_id
        {
            panel.set_failed(reason);
        }
        cx.notify();
    }

    /// 写操作失败（带显式 UI 结构化来源）。
    pub(super) fn fail_schedule_write_source(
        &mut self,
        workspace_id: &str,
        source: crate::i18n::LocalizedSource,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.schedule_panel.as_mut()
            && panel.workspace_id == workspace_id
        {
            panel.set_failed_source(source);
        }
        cx.notify();
    }

    pub(in crate::shell) fn set_schedule_kind(
        &mut self,
        kind: CadenceKind,
        cx: &mut Context<Self>,
    ) {
        if let Some(panel) = self.schedule_panel.as_mut() {
            panel.kind = kind;
            let value = kind.default_value().to_owned();
            let (_, value_field, _, _) = self.overlay_host.read(cx).schedule_fields();
            value_field.update(cx, |field, cx| field.set_value(&value, cx));
        }
        cx.notify();
    }

    /// 用表单控件当前文本提交新建。
    pub(in crate::shell) fn submit_schedule(&mut self, cx: &mut Context<Self>) {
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
                panel.set_failed_source(crate::i18n::LocalizedSource::from_localized(
                    e2::SCHEDULE_FIELDS_REQUIRED,
                ));
            }
            cx.notify();
            return;
        }
        let (cadence, name) = match (form.cadence_source(), form.schedule_name_source()) {
            (Ok(cadence), Ok(name)) => (cadence, name),
            (Err(reason), _) | (_, Err(reason)) => {
                if let Some(panel) = self.schedule_panel.as_mut() {
                    panel.set_failed_source(reason);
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
        let editing = self
            .schedule_panel
            .as_ref()
            .and_then(|panel| panel.editing.clone());
        if let Some(schedule_id) = editing {
            let Ok(schedule_id) = soxu_protocol::ScheduleId::try_from(schedule_id) else {
                return;
            };
            self.send_request_with_context(
                PendingRequestKind::ScheduleAction,
                RpcCommand::UpdateSchedule(soxu_protocol::UpdateScheduleRequest {
                    schedule_id: schedule_id.clone(),
                    name: Some(name),
                    cadence: Some(cadence),
                    trigger: Some(ScheduleTrigger {
                        agent_id: form.agent_id.clone(),
                        model_id: None,
                        permission: None,
                        text: form.prompt.clone(),
                    }),
                    validity: None,
                    retry: None,
                }),
                Some(RequestContext::ScheduleAction {
                    workspace_id,
                    schedule_id: schedule_id.as_str().to_owned(),
                    action: ScheduleWriteAction::Update,
                }),
                cx,
            );
            // 表单保持打开：失败时草稿不丢，成功的收起由回包路径统一处理。
            cx.notify();
            return;
        }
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
        // 不再提前关闭表单：失败要能就地修正，成功后由回包路径收起。
        cx.notify();
    }

    pub(in crate::shell) fn dispatch_schedule_action(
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
            // 编辑走 `submit_schedule` 的统一表单路径，不在此重复实现。
            ScheduleWriteAction::Update => return,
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

    /// 写成功后收起表单并清空编辑态（失败路径不动草稿）。
    pub(super) fn settle_schedule_form(&mut self) {
        if let Some(panel) = self.schedule_panel.as_mut() {
            panel.form_open = false;
            panel.editing = None;
        }
    }

    pub(super) fn open_history_from_titlebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state.modal_open() {
            return;
        }
        // 统一入口：不再展开旧的左抽屉导入面板，而是打开新版诊断/历史模态并请求权威历史。
        self.dispatch_workbench(
            WorkbenchAction::OpenModal(crate::modals::ModalKind::Inspector),
            window,
            cx,
        );
        self.overlay_host.update(cx, |host, cx| {
            host.inspector_mut().show_history = true;
            cx.notify();
        });
        self.load_native_history(None, cx);
        if self.state.import_history_open {
            self.dispatch_workbench(WorkbenchAction::ToggleImportHistory, window, cx);
        }
    }
}

//! 浮层 → 壳层动作：发起带上下文的 RPC、回填本地状态与可执行反馈。

use crate::i18n::wave_e2_text as e2;
use gpui::ClipboardItem;
use soxu_protocol::{RpcCommand, RpcResultData};

use super::data::{InboxFilter, RewindScope};
use super::{RequestInputs, diagnostics_supported, native_history_supported};
use crate::daemon::ConnectionState;
use crate::ui::requests::{PendingRequestKind, RequestContext};
use crate::ui::state::{ToastLevel, WorkbenchAction};
use crate::ui::views::WorkbenchHost;

impl super::super::WorkbenchShell {
    /// 每次动作/快照后按打开的模态补齐权威数据（幂等）。
    pub(crate) fn sync_overlay_data(&mut self, cx: &mut gpui::Context<Self>) {
        let rewind_target = self.active_workspace_session();
        let workspace = self.active_workspace_id();
        let diff = &self.state.right_panel.diff;
        let commit_files = if matches!(diff.load, crate::right_panel::DiffLoadState::Ready) {
            diff.files
                .iter()
                .map(|file| crate::modals::CommitFile {
                    path: file.change.path.clone(),
                    staged: true,
                    additions: file.additions,
                    deletions: file.deletions,
                })
                .collect()
        } else {
            Vec::new()
        };
        let inputs = RequestInputs {
            connected: matches!(self.daemon.status.state, ConnectionState::Online),
            diagnostics: diagnostics_supported(self.daemon.status.capabilities.as_ref()),
            native_history: native_history_supported(self.daemon.status.capabilities.as_ref()),
            workspace_id: workspace,
            rewind_target,
            commit_files,
        };
        let plan = self.overlay_host.update(cx, |host, cx| {
            let plan = host.plan_requests(&inputs);
            if !plan.is_empty() {
                cx.notify();
            }
            plan
        });
        for (kind, command, context) in plan {
            self.send_request_with_context(kind, command, Some(context), cx);
        }
    }

    /// 重新探测启动环境（透视器与设置第 3 分区共用）。
    pub(crate) fn load_environment_diagnostics(&mut self, cx: &mut gpui::Context<Self>) {
        if !self.environment_capability(cx) {
            return;
        }
        let (kind, command, context) = self.overlay_host.update(cx, |host, cx| {
            let planned = host.diagnostics_request();
            cx.notify();
            planned
        });
        self.send_request_with_context(kind, command, Some(context), cx);
    }

    /// 读取原生历史（`agent` 为空表示全部 CLI）。
    pub(crate) fn load_native_history(
        &mut self,
        agent: Option<String>,
        cx: &mut gpui::Context<Self>,
    ) {
        if !self.native_history_capability(cx) {
            return;
        }
        let planned = self.overlay_host.update(cx, |host, cx| {
            host.inspector_mut().force_history();
            let planned = host.history_request(agent.clone());
            cx.notify();
            planned
        });
        if let Some((kind, command, context)) = planned {
            self.send_request_with_context(kind, command, Some(context), cx);
        }
    }

    /// 环境诊断能力门控：手动重扫与自动计划共用同一判据。
    fn environment_capability(&mut self, cx: &mut gpui::Context<Self>) -> bool {
        let allowed = matches!(self.daemon.status.state, ConnectionState::Online)
            && diagnostics_supported(self.daemon.status.capabilities.as_ref());
        if !allowed {
            self.toasts_push(
                ToastLevel::Warning,
                e2::DIAGNOSTICS_UNAVAILABLE.to_owned(),
                Some(e2::CAPABILITY_HINT.to_owned()),
                cx,
            );
        }
        allowed
    }

    /// 原生历史能力门控。
    fn native_history_capability(&mut self, cx: &mut gpui::Context<Self>) -> bool {
        let allowed = matches!(self.daemon.status.state, ConnectionState::Online)
            && native_history_supported(self.daemon.status.capabilities.as_ref());
        if !allowed {
            self.toasts_push(
                ToastLevel::Warning,
                e2::HISTORY_UNAVAILABLE.to_owned(),
                Some(e2::CAPABILITY_HINT.to_owned()),
                cx,
            );
        }
        allowed
    }

    /// 复制环境摘要（脱敏后的纯文本，便于贴进 Issue）。
    pub(crate) fn copy_environment_summary(&mut self, cx: &mut gpui::Context<Self>) {
        let summary = self.overlay_host.read(cx).environment_summary();
        if summary.is_empty() {
            self.toasts_push(
                ToastLevel::Warning,
                e2::DIAGNOSTICS_COPY_EMPTY.to_owned(),
                Some(e2::DIAGNOSTICS_COPY_HINT.to_owned()),
                cx,
            );
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(summary));
        self.toasts_push(
            ToastLevel::Success,
            e2::DIAGNOSTICS_COPIED.to_owned(),
            None,
            cx,
        );
    }

    /// 切换提交类型。
    pub(crate) fn set_commit_kind(
        &mut self,
        kind: crate::modals::CommitKind,
        cx: &mut gpui::Context<Self>,
    ) {
        self.overlay_host.update(cx, |host, cx| {
            let commit = host.commit_mut();
            if commit.draft.kind != kind {
                commit.draft.kind = kind;
                commit.invalidate();
                cx.notify();
            }
        });
    }

    /// 勾选/取消一行变更。
    pub(crate) fn toggle_commit_file(&mut self, path: &str, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            if host.commit_mut().toggle(path) {
                cx.notify();
            }
        });
    }

    pub(crate) fn set_commit_scope(&mut self, scope: &str, cx: &mut gpui::Context<Self>) {
        let field = self.overlay_host.read(cx).fields.commit_scope.clone();
        field.update(cx, |field, cx| field.set_value(scope, cx));
    }

    /// 生成提交计划。
    pub(crate) fn preview_commit(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let planned = self.overlay_host.update(cx, |host, cx| {
            host.sync_commit_fields(cx);
            let planned = host.commit_preview_request();
            if planned.is_some() {
                cx.notify();
            }
            planned
        });
        match planned {
            Some((kind, command, context)) => {
                self.send_request_with_context(kind, command, Some(context), cx)
            }
            None => self.toasts_push(
                ToastLevel::Warning,
                e2::COMMIT_GATE_FAILED.to_owned(),
                Some(e2::COMMIT_GATE_HINT.to_owned()),
                cx,
            ),
        }
    }

    /// 执行提交（只接受预演票据）。
    pub(crate) fn execute_commit(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let planned = self.overlay_host.read(cx).commit_execute_request();
        match planned {
            Some((kind, command, context)) => {
                self.send_request_with_context(kind, command, Some(context), cx)
            }
            None => self.toasts_push(
                ToastLevel::Warning,
                e2::COMMIT_PLAN_STALE.to_owned(),
                Some(e2::GIT_REPREVIEW_HINT.to_owned()),
                cx,
            ),
        }
    }

    /// 选中回退目标检查点。
    pub(crate) fn select_rewind_checkpoint(&mut self, id: &str, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            if host.rewind_mut().select(id) {
                cx.notify();
            }
        });
    }

    pub(in crate::shell) fn set_rewind_scope(
        &mut self,
        scope: RewindScope,
        cx: &mut gpui::Context<Self>,
    ) {
        self.overlay_host.update(cx, |host, cx| {
            if host.rewind_mut().set_scope(scope) {
                cx.notify();
            }
        });
    }

    /// 生成回退计划。
    pub(crate) fn preview_rewind(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let target = self.active_workspace_session();
        let planned = self.overlay_host.update(cx, |host, cx| {
            let (workspace, session) = target.as_ref()?;
            if host.rewind_mut().set_target(Some((workspace, session))) {
                cx.notify();
            }
            let planned = host.rewind_preview_request();
            if planned.is_some() {
                cx.notify();
            }
            planned
        });
        match planned {
            Some((kind, command, context)) => {
                self.send_request_with_context(kind, command, Some(context), cx)
            }
            None => self.toasts_push(
                ToastLevel::Warning,
                e2::REWIND_SELECT_FIRST.to_owned(),
                None,
                cx,
            ),
        }
    }

    /// 执行回退。
    pub(crate) fn execute_rewind(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let planned = self.overlay_host.read(cx).rewind_execute_request();
        match planned {
            Some((kind, command, context)) => {
                self.send_request_with_context(kind, command, Some(context), cx)
            }
            None => self.toasts_push(
                ToastLevel::Warning,
                e2::REWIND_PLAN_UNAVAILABLE.to_owned(),
                Some(e2::REWIND_REPREVIEW_HINT.to_owned()),
                cx,
            ),
        }
    }

    /// 确认已阅读影响范围。
    pub(crate) fn acknowledge_rewind(&mut self, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            if host.rewind_mut().acknowledge() {
                cx.notify();
            }
        });
    }

    /// 重新生成配对载荷。
    pub(crate) fn refresh_pairing_offer(&mut self, cx: &mut gpui::Context<Self>) {
        let planned = self.overlay_host.update(cx, |host, cx| {
            let planned = host.request_pairing_offer();
            cx.notify();
            planned
        });
        if let Some((kind, command, context)) = planned {
            self.send_request_with_context(kind, command, Some(context), cx);
        }
    }

    /// 吊销一台已配对设备。
    pub(crate) fn revoke_paired_device(
        &mut self,
        device_id: &str,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let online = matches!(self.daemon.status.state, ConnectionState::Online);
        if !online {
            self.toasts_push(
                ToastLevel::Warning,
                e2::DEVICE_REVOKE_FAILED.to_owned(),
                Some(e2::DEVICE_REVOKE_OFFLINE_HINT.to_owned()),
                cx,
            );
            return;
        }
        let accepted = self.overlay_host.update(cx, |host, cx| {
            let accepted = host.pairing_mut().begin_revoke(device_id);
            cx.notify();
            accepted
        });
        if !accepted {
            self.toasts_push(
                ToastLevel::Warning,
                e2::DEVICE_REVOKE_FAILED.to_owned(),
                Some(e2::DEVICE_REVOKE_BUSY_HINT.to_owned()),
                cx,
            );
            return;
        }
        self.send_request_with_context(
            PendingRequestKind::PairingRevoke,
            RpcCommand::RevokePairedDevice {
                device_id: device_id.to_owned(),
            },
            Some(RequestContext::PairingRevoke {
                device_id: device_id.to_owned(),
            }),
            cx,
        );
    }

    /// 标记一条待处理为已读。
    pub(crate) fn acknowledge_inbox(&mut self, key: &str, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            host.inbox_mut().acknowledge(key);
            cx.notify();
        });
    }

    /// 切换分诊过滤。
    pub(in crate::shell) fn set_inbox_filter(
        &mut self,
        filter: InboxFilter,
        cx: &mut gpui::Context<Self>,
    ) {
        self.overlay_host.update(cx, |host, cx| {
            let context = host.context().clone();
            host.inbox_mut().set_filter(filter, &context);
            cx.notify();
        });
    }

    /// 引导下一步。
    pub(crate) fn onboarding_next(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let error = self.overlay_host.update(cx, |host, cx| {
            let error = host.onboarding_mut().advance();
            cx.notify();
            error
        });
        self.report_onboarding_persist(error, cx);
    }

    /// 引导上一步。
    pub(crate) fn onboarding_back(&mut self, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            host.onboarding_mut().retreat();
            cx.notify();
        });
    }

    /// 跳过引导（同时落盘完成标记，写失败必须可见）。
    pub(crate) fn onboarding_skip(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let error = self.overlay_host.update(cx, |host, cx| {
            let error = host.onboarding_mut().skip();
            cx.notify();
            error
        });
        self.report_onboarding_persist(error, cx);
    }

    /// 重开引导（设置第 7 分区）。
    pub(crate) fn reopen_onboarding(&mut self, cx: &mut gpui::Context<Self>) {
        let error = self
            .overlay_host
            .update(cx, |host, cx| host.reopen_onboarding(cx));
        self.report_onboarding_persist(error, cx);
        cx.notify();
    }

    /// 完成标记写入失败的可见反馈（弹窗内已同步展示，这里再做一次全局提示）。
    fn report_onboarding_persist(&mut self, error: Option<String>, cx: &mut gpui::Context<Self>) {
        let Some(message) = error else {
            return;
        };
        self.toasts_push(ToastLevel::Danger, message, None, cx);
    }

    /// 应用设置补丁：写入草稿后走统一的偏好下发/落盘通道。
    pub(crate) fn apply_settings_patch(
        &mut self,
        patch: crate::settings::SettingsPatch,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.state.overlay.settings_mut().apply_patch(patch);
        self.dispatch_workbench(WorkbenchAction::PersistPreferences, window, cx);
    }

    /// 执行结果不确定时只回查同一操作，避免重复写入。
    pub(in crate::shell) fn query_git_operation_status(
        &mut self,
        context: Option<&RequestContext>,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(RequestContext::CommitExecute {
            workspace_id,
            operation_id,
            ..
        }) = context
        else {
            return;
        };
        if self.active_workspace_id().as_ref() != Some(workspace_id) || self.connection.is_none() {
            return;
        }
        let query = soxu_protocol::GitOperationStatusQuery {
            workspace_id: workspace_id.clone(),
            session_id: None,
            kind: soxu_protocol::GitOperationKind::StructuredCommit,
            lookup: soxu_protocol::GitOperationLookup::OperationId {
                operation_id: soxu_protocol::GitOperationId(operation_id.clone()),
            },
        };
        self.send_request_with_context(
            PendingRequestKind::GitOperationStatus,
            RpcCommand::GetGitOperationStatus(query.clone()),
            Some(RequestContext::GitOperationStatus(query)),
            cx,
        );
    }

    /// 把浮层结局分派到对应域；未识别时返回 `false` 交回通用分支。
    pub(crate) fn apply_overlay_result(
        &mut self,
        kind: PendingRequestKind,
        context: Option<&RequestContext>,
        result: &RpcResultData,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        self.overlay_host
            .update(cx, |host, cx| host.apply_result(kind, context, result, cx))
    }

    /// 把失败原因回填到浮层对应域。
    pub(crate) fn apply_overlay_failure(
        &mut self,
        kind: PendingRequestKind,
        context: Option<&RequestContext>,
        message: &str,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        self.overlay_host.update(cx, |host, cx| {
            host.apply_failure(kind, context, message, cx)
        })
    }
}

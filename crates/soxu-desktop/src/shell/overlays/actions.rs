//! 浮层 → 壳层动作：发起带上下文的 RPC、回填本地状态与可执行反馈。

use crate::i18n::wave_e2_text as e2;
use gpui::ClipboardItem;
use soxu_protocol::{DaemonFeature, RpcCommand, RpcResultData};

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
        self.request_environment_diagnostics(true, cx);
    }

    /// 首屏自动探测不依赖当前打开的浮层，也不对缺失能力弹出警告。
    pub(in crate::shell) fn request_environment_diagnostics(
        &mut self,
        manual: bool,
        cx: &mut gpui::Context<Self>,
    ) {
        if !matches!(self.daemon.status.state, ConnectionState::Online)
            || !diagnostics_supported(self.daemon.status.capabilities.as_ref())
        {
            return;
        }
        let planned = self.overlay_host.update(cx, |host, cx| {
            let planned = host.diagnostics_request(manual);
            if planned.is_some() {
                cx.notify();
            }
            planned
        });
        if let Some((kind, command, context)) = planned {
            self.send_request_with_context(kind, command, Some(context), cx);
            self.sync_chrome(cx);
        }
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

    /// 原生历史恢复/分叉：离线、缺能力、非法句柄或在途时显式拒绝并提示原因。
    pub(crate) fn native_history_action(
        &mut self,
        entry_id: &str,
        action: crate::ui::requests::NativeHistoryAction,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use crate::i18n::LocalizedSource;
        let reason = if !matches!(self.daemon.status.state, ConnectionState::Online) {
            Some((
                LocalizedSource::new("history.action_offline"),
                Some(LocalizedSource::from_localized(e2::CAPABILITY_HINT)),
            ))
        } else if !self
            .daemon
            .status
            .supports(DaemonFeature::NativeHistoryActions)
        {
            Some((
                LocalizedSource::new("history.action_capability_missing"),
                Some(LocalizedSource::from_localized(e2::CAPABILITY_HINT)),
            ))
        } else {
            None
        };
        if let Some((summary, detail)) = reason {
            self.toasts_push_ui(ToastLevel::Warning, summary, detail, cx);
            return;
        }
        let Ok(handle) = soxu_protocol::NativeHistoryEntryId::try_from(entry_id.to_owned()) else {
            self.toasts_push_ui(
                ToastLevel::Warning,
                LocalizedSource::new("history.action_invalid_handle"),
                None,
                cx,
            );
            return;
        };
        let generation = self.overlay_host.read(cx).connection_generation();
        let accepted = self.overlay_host.update(cx, |host, cx| {
            let accepted =
                host.inspector_mut()
                    .begin_history_action(entry_id.to_owned(), action, generation);
            if accepted {
                cx.notify();
            }
            accepted
        });
        if !accepted {
            self.toasts_push_ui(
                ToastLevel::Warning,
                LocalizedSource::new("history.action_in_progress"),
                None,
                cx,
            );
            return;
        }
        let workspace_id = self.active_workspace_id();
        let action_request = soxu_protocol::NativeHistoryActionRequest {
            entry_id: handle,
            workspace_id: workspace_id.clone(),
            title: None,
        };
        let (kind, command) = match action {
            crate::ui::requests::NativeHistoryAction::Resume => (
                PendingRequestKind::NativeHistoryResume,
                RpcCommand::ResumeNativeHistory(action_request),
            ),
            crate::ui::requests::NativeHistoryAction::Fork => (
                PendingRequestKind::NativeHistoryFork,
                RpcCommand::ForkNativeHistory(action_request),
            ),
        };
        self.send_request_with_context(
            kind,
            command,
            Some(RequestContext::NativeHistoryAction {
                workspace_id,
                entry_id: entry_id.to_owned(),
                action,
                generation,
            }),
            cx,
        );
    }

    /// 环境诊断能力门控：手动重扫与自动计划共用同一判据。
    fn environment_capability(&mut self, cx: &mut gpui::Context<Self>) -> bool {
        let allowed = matches!(self.daemon.status.state, ConnectionState::Online)
            && diagnostics_supported(self.daemon.status.capabilities.as_ref());
        if !allowed {
            self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(e2::DIAGNOSTICS_UNAVAILABLE),
                Some(crate::i18n::LocalizedSource::from_localized(
                    e2::CAPABILITY_HINT,
                )),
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
            self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(e2::HISTORY_UNAVAILABLE),
                Some(crate::i18n::LocalizedSource::from_localized(
                    e2::CAPABILITY_HINT,
                )),
                cx,
            );
        }
        allowed
    }

    /// 复制环境摘要（脱敏后的纯文本，便于贴进 Issue）。
    pub(crate) fn copy_environment_summary(&mut self, cx: &mut gpui::Context<Self>) {
        let summary = self.environment_summary_for_preferences(cx);
        if summary.is_empty() {
            self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(e2::DIAGNOSTICS_COPY_EMPTY),
                Some(crate::i18n::LocalizedSource::from_localized(
                    e2::DIAGNOSTICS_COPY_HINT,
                )),
                cx,
            );
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(summary));
        self.toasts_push_ui(
            ToastLevel::Success,
            crate::i18n::LocalizedSource::from_localized(e2::DIAGNOSTICS_COPIED),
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
            if commit.execution.is_none() && commit.draft.kind != kind {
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
        if self.overlay_host.read(cx).commit.execution.is_some() {
            return;
        }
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
            None => self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(e2::COMMIT_GATE_FAILED),
                Some(crate::i18n::LocalizedSource::from_localized(
                    e2::COMMIT_GATE_HINT,
                )),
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
        let planned = self.overlay_host.update(cx, |host, cx| {
            let planned = host.commit_execute_request()?;
            if let RequestContext::CommitExecute {
                operation_id,
                generation,
                ..
            } = &planned.2
            {
                host.commit.execution = Some((operation_id.clone(), *generation));
            }
            cx.notify();
            Some(planned)
        });
        match planned {
            Some((kind, command, context)) => {
                self.send_request_with_context(kind, command, Some(context), cx)
            }
            None => self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(e2::COMMIT_PLAN_STALE),
                Some(crate::i18n::LocalizedSource::from_localized(
                    e2::GIT_REPREVIEW_HINT,
                )),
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
            None => self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(e2::REWIND_SELECT_FIRST),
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
        let planned = self.overlay_host.update(cx, |host, cx| {
            let planned = host.rewind_execute_request()?;
            if let RequestContext::RewindExecute {
                operation_id,
                generation,
                ..
            } = &planned.2
            {
                host.rewind.execution = Some((operation_id.clone(), *generation));
            }
            cx.notify();
            Some(planned)
        });
        match planned {
            Some((kind, command, context)) => {
                self.send_request_with_context(kind, command, Some(context), cx)
            }
            None => self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(e2::REWIND_PLAN_UNAVAILABLE),
                Some(crate::i18n::LocalizedSource::from_localized(
                    e2::REWIND_REPREVIEW_HINT,
                )),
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

    /// 从设置切换至配对，同时将设置的还焦目标转交给配对窗口。
    pub(crate) fn open_pairing_from_settings(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        use crate::ui::overlay::EscOutcome;
        use crate::ui::state::Effect;

        if !self.state.settings().is_open() {
            return;
        }
        let EscOutcome::ClosedModal { focus } = self.state.overlay.escape(&self.catalog) else {
            return;
        };
        self.apply_effects(vec![Effect::RestoreFocus(focus)], window, cx);
        self.state
            .overlay
            .open_modal(crate::modals::ModalKind::Pairing, focus);
        self.sync_fields(cx);
        self.sync_chrome(cx);
        cx.notify();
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
            self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(e2::DEVICE_REVOKE_FAILED),
                Some(crate::i18n::LocalizedSource::from_localized(
                    e2::DEVICE_REVOKE_OFFLINE_HINT,
                )),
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
            self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(e2::DEVICE_REVOKE_FAILED),
                Some(crate::i18n::LocalizedSource::from_localized(
                    e2::DEVICE_REVOKE_BUSY_HINT,
                )),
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

    /// 当前可见待处理全部标为已读（本地已读集合，不伪造服务端状态）。
    pub(crate) fn acknowledge_all_inbox(&mut self, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            let context = host.context().clone();
            if host.inbox_mut().acknowledge_all(&context) > 0 {
                cx.notify();
            }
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

    /// 只更新字体浮层的显示状态，不触发偏好写盘。
    pub(crate) fn set_settings_font_picker(
        &mut self,
        picker: crate::settings::FontPicker,
        open: bool,
        cx: &mut gpui::Context<Self>,
    ) {
        if self
            .state
            .overlay
            .settings_mut()
            .set_font_picker(picker, open)
        {
            self.sync_chrome(cx);
            cx.notify();
        }
    }

    /// 设置页录制/重置搜索快捷键：显式写入或清空 `preferences.keybindings`。
    pub(crate) fn apply_search_shortcut(
        &mut self,
        chord: Option<String>,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        self.apply_settings_patch(
            crate::settings::SettingsPatch::SearchShortcut(chord),
            window,
            cx,
        );
    }

    /// 应用设置补丁：写入草稿后走统一的偏好下发/落盘通道。
    pub(crate) fn apply_settings_patch(
        &mut self,
        patch: crate::settings::SettingsPatch,
        window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let reset = patch == crate::settings::SettingsPatch::ResetAll;
        self.state.overlay.settings_mut().apply_patch(patch);
        if reset {
            self.reset_settings_layout();
        }
        self.dispatch_workbench(WorkbenchAction::PersistPreferences, window, cx);
    }

    /// 执行结果不确定时只回查同一操作，避免重复写入。
    pub(in crate::shell) fn query_git_operation_status(
        &mut self,
        context: Option<&RequestContext>,
        cx: &mut gpui::Context<Self>,
    ) {
        use soxu_protocol::{
            GitOperationId, GitOperationKind, GitOperationLookup, GitOperationStatusQuery,
        };
        let host = self.overlay_host.read(cx);
        let (workspace_id, session_id, operation_id, generation, kind, revision) = match context {
            Some(RequestContext::CommitExecute {
                workspace_id,
                operation_id,
                generation,
                ..
            }) => (
                workspace_id,
                None,
                operation_id,
                generation,
                GitOperationKind::StructuredCommit,
                host.commit.revision,
            ),
            Some(RequestContext::RewindExecute {
                workspace_id,
                session_id,
                operation_id,
                generation,
                ..
            }) => (
                workspace_id,
                Some(session_id.clone()),
                operation_id,
                generation,
                GitOperationKind::Rewind,
                host.rewind.revision,
            ),
            _ => return,
        };
        let query = GitOperationStatusQuery {
            workspace_id: workspace_id.clone(),
            session_id,
            kind,
            lookup: GitOperationLookup::OperationId {
                operation_id: GitOperationId(operation_id.clone()),
            },
        };
        let context = RequestContext::GitOperationStatus {
            query: query.clone(),
            generation: *generation,
            revision,
        };
        if self.connection.is_none() || self.context_is_stale(&context, cx) {
            return;
        }
        self.send_request_with_context(
            PendingRequestKind::GitOperationStatus,
            RpcCommand::GetGitOperationStatus(query),
            Some(context),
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

    #[allow(dead_code)]
    /// 把失败原因回填到浮层对应域（原始文本，不随语言切换重渲染）。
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

    /// 把带显式结构化来源的失败原因回填到浮层对应域。
    pub(crate) fn apply_overlay_failure_source(
        &mut self,
        kind: PendingRequestKind,
        context: Option<&RequestContext>,
        message: &str,
        source: &crate::i18n::LocalizedSource,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        self.overlay_host.update(cx, |host, cx| {
            host.apply_failure_with_source(kind, context, message, Some(source), cx)
        })
    }
}

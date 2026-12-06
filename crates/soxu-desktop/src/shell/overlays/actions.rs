//! 浮层 → 壳层动作：发起带上下文的 RPC、回填本地状态与可执行反馈。

use gpui::ClipboardItem;
use soxu_protocol::{RpcCommand, RpcResultData};

use super::data::InboxFilter;
use super::{RequestInputs, diagnostics_supported, native_history_supported};
use crate::daemon::ConnectionState;
use crate::ui::requests::{PendingRequestKind, RequestContext};
use crate::ui::state::{ToastLevel, WorkbenchAction};
use crate::ui::views::WorkbenchHost;

impl super::super::WorkbenchShell {
    /// 每次动作/快照后按打开的模态补齐权威数据（幂等）。
    pub(crate) fn sync_overlay_data(&mut self, cx: &mut gpui::Context<Self>) {
        let inputs = RequestInputs {
            connected: matches!(self.daemon.status.state, ConnectionState::Online),
            diagnostics: diagnostics_supported(self.daemon.status.capabilities.as_ref()),
            native_history: native_history_supported(self.daemon.status.capabilities.as_ref()),
            workspace_id: self.state.active_workspace().map(str::to_owned),
            session_id: self.state.tabs.active_id().map(str::to_owned),
            commit_files: self
                .state
                .right_panel
                .visible_file_paths()
                .into_iter()
                .map(|path| (path, 0, 0))
                .collect(),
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
        let planned = self.overlay_host.update(cx, |host, cx| {
            let planned = host.history_request(agent.clone());
            cx.notify();
            planned
        });
        if let Some((kind, command, context)) = planned {
            self.send_request_with_context(kind, command, Some(context), cx);
        }
    }

    /// 复制环境摘要（脱敏后的纯文本，便于贴进 Issue）。
    pub(crate) fn copy_environment_summary(&mut self, cx: &mut gpui::Context<Self>) {
        let summary = self.overlay_host.read(cx).environment_summary();
        if summary.is_empty() {
            self.toasts_push(
                ToastLevel::Warning,
                "暂无可复制的诊断".to_owned(),
                Some("请先点击「重新探测」".to_owned()),
                cx,
            );
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(summary));
        self.toasts_push(ToastLevel::Success, "环境摘要已复制".to_owned(), None, cx);
    }

    /// 切换提交类型。
    pub(crate) fn set_commit_kind(
        &mut self,
        kind: crate::modals::CommitKind,
        cx: &mut gpui::Context<Self>,
    ) {
        self.overlay_host.update(cx, |host, cx| {
            let commit = host.commit_mut();
            commit.draft.kind = kind;
            commit.preview = super::data::Load::Idle;
            cx.notify();
        });
    }

    /// 勾选/取消一行变更。
    pub(crate) fn toggle_commit_file(&mut self, path: &str, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            if host.commit_mut().toggle(path) {
                host.commit_mut().preview = super::data::Load::Idle;
                cx.notify();
            }
        });
    }

    /// 生成提交计划。
    pub(crate) fn preview_commit(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let planned = self.overlay_host.update(cx, |host, cx| {
            let planned = host.commit_preview_request(cx);
            if planned.is_some() {
                host.commit_mut().begin_preview();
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
                "提交门禁未通过".to_owned(),
                Some("请补齐简述、勾选文件并确保范围只含 [a-z0-9_/-]".to_owned()),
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
                "提交计划已失效".to_owned(),
                Some("请重新生成预演后再执行".to_owned()),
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

    /// 生成回退计划。
    pub(crate) fn preview_rewind(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let planned = self.overlay_host.read(cx).rewind_preview_request();
        match planned {
            Some((kind, command, context)) => {
                self.overlay_host.update(cx, |host, cx| {
                    host.rewind_mut().preview = super::data::Load::Loading;
                    cx.notify();
                });
                self.send_request_with_context(kind, command, Some(context), cx)
            }
            None => self.toasts_push(
                ToastLevel::Warning,
                "请先选择回退目标".to_owned(),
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
                "回退计划不可用".to_owned(),
                Some("请重新生成回退计划".to_owned()),
                cx,
            ),
        }
    }

    /// 确认已阅读影响范围。
    pub(crate) fn acknowledge_rewind(&mut self, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            let data = host.rewind_mut();
            data.acknowledged = !data.acknowledged;
            cx.notify();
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
    pub(in crate::shell) fn set_inbox_filter(&mut self, filter: InboxFilter, cx: &mut gpui::Context<Self>) {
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
        self.overlay_host.update(cx, |host, cx| {
            host.onboarding_mut().advance();
            cx.notify();
        });
    }

    /// 引导上一步。
    pub(crate) fn onboarding_back(&mut self, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            host.onboarding_mut().retreat();
            cx.notify();
        });
    }

    /// 跳过引导。
    pub(crate) fn onboarding_skip(&mut self, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| {
            host.onboarding_mut().skip();
            cx.notify();
        });
    }

    /// 重开引导（设置第 7 分区）。
    pub(crate) fn reopen_onboarding(&mut self, cx: &mut gpui::Context<Self>) {
        self.overlay_host.update(cx, |host, cx| host.reopen_onboarding(cx));
        cx.notify();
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
        message: &str,
        cx: &mut gpui::Context<Self>,
    ) -> bool {
        self.overlay_host
            .update(cx, |host, cx| host.apply_failure(kind, message, cx))
    }
}

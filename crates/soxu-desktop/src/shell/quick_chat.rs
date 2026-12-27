//! 无会话时的首条消息提交。请求身份由壳层已有的登记表管理。

use gpui::{Context, Window};
use soxu_protocol::{ActiveTurnBehavior, ComposerChip, RpcCommand, RpcResultData};

use super::{SessionTab, ToastLevel, WorkbenchShell};
use crate::daemon::ConnectionState;
use crate::i18n::text::shell as copy;
use crate::ui::requests::{PendingRequestKind, RequestContext};

const SESSION_WAIT_MS: u64 = 5_000;

pub(super) struct FirstMessage {
    text: String,
    chips: Vec<ComposerChip>,
    stage: Stage,
}

enum Stage {
    Creating,
    AwaitingSession { chat_id: String, deadline_ms: u64 },
    Sending { session_id: String },
}

impl FirstMessage {
    fn new(text: String, chips: Vec<ComposerChip>) -> Self {
        Self {
            text,
            chips,
            stage: Stage::Creating,
        }
    }

    fn created(&mut self, chat_id: String, now_ms: u64) {
        self.stage = Stage::AwaitingSession {
            chat_id,
            deadline_ms: now_ms.saturating_add(SESSION_WAIT_MS),
        };
    }

    fn send_for(
        &mut self,
        sessions: &std::collections::BTreeMap<String, String>,
    ) -> Option<(String, RpcCommand)> {
        let Stage::AwaitingSession { chat_id, .. } = &self.stage else {
            return None;
        };
        let session_id = sessions.get(chat_id)?.clone();
        self.stage = Stage::Sending {
            session_id: session_id.clone(),
        };
        let command = crate::ui::commands::submit_turn(
            session_id.clone(),
            self.text.clone(),
            self.chips.clone(),
            ActiveTurnBehavior::Queue,
            None,
            None,
        );
        Some((session_id, command))
    }

    fn session_wait_expired(&self, now_ms: u64) -> bool {
        matches!(self.stage, Stage::AwaitingSession { deadline_ms, .. } if now_ms >= deadline_ms)
    }

    /// 已创建但尚未拿到真实会话 ID 的快速对话（超时时用于撤销）。
    fn pending_chat_id(&self) -> Option<&str> {
        match &self.stage {
            Stage::AwaitingSession { chat_id, .. } => Some(chat_id),
            Stage::Creating | Stage::Sending { .. } => None,
        }
    }
}

impl WorkbenchShell {
    pub(super) fn submit_first_message(
        &mut self,
        text: String,
        chips: Vec<ComposerChip>,
        cx: &mut Context<Self>,
    ) {
        if self.first_message.is_some() || !self.state.tabs.is_empty() || text.trim().is_empty() {
            return;
        }
        self.first_message = Some(FirstMessage::new(text, chips));
        self.send_request_with_context(
            PendingRequestKind::CreateQuickChat,
            crate::ui::commands::create_quick_chat(),
            Some(RequestContext::QuickChatFirstMessage),
            cx,
        );
        if self.first_message.is_some() {
            self.composer
                .update(cx, |composer, cx| composer.dismiss_autocomplete(cx));
        }
    }

    pub(super) fn settle_first_message(
        &mut self,
        kind: PendingRequestKind,
        result: &RpcResultData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(first) = self.first_message.as_mut() else {
            return;
        };
        match (kind, result, &first.stage) {
            (
                PendingRequestKind::CreateQuickChat,
                RpcResultData::QuickChatCreated(chat),
                Stage::Creating,
            ) => {
                first.created(chat.chat_id.clone(), self.now_ms);
                self.advance_first_message(cx);
            }
            (
                PendingRequestKind::SubmitTurn,
                RpcResultData::TurnSubmitted { session_id, .. },
                Stage::Sending {
                    session_id: expected,
                },
            ) if session_id == expected => {
                if let Some(first) = self.first_message.take() {
                    self.composer.update(cx, |composer, cx| {
                        composer.quick_chat_submit_succeeded(&first.text, &first.chips, window, cx);
                    });
                }
                self.toasts_push_ui(
                    ToastLevel::Success,
                    crate::i18n::LocalizedSource::from_localized(kind.success_label()),
                    None,
                    cx,
                );
            }
            _ => {
                let source =
                    crate::i18n::LocalizedSource::new("legacy.shell.unexpected_rpc_result");
                self.fail_first_message_source(&source, cx);
                self.push_error_toast_ui(
                    kind.failure_title(),
                    source,
                    crate::i18n::LocalizedSource::new("legacy.shell.unexpected_rpc_hint"),
                    cx,
                );
            }
        }
    }

    pub(super) fn advance_first_message(&mut self, cx: &mut Context<Self>) {
        let Some((session_id, command)) = self
            .first_message
            .as_mut()
            .and_then(|first| first.send_for(&self.chat_sessions))
        else {
            return;
        };
        if let Some(summary) = self.daemon.projection.snapshot().and_then(|snapshot| {
            snapshot
                .sessions
                .iter()
                .find(|summary| summary.session_id == session_id)
        }) {
            self.state.tabs.open(SessionTab::from_summary(summary));
        }
        self.send_request_with_context(
            PendingRequestKind::SubmitTurn,
            command,
            Some(RequestContext::QuickChatFirstMessage),
            cx,
        );
    }

    #[allow(dead_code)]
    pub(super) fn fail_first_message(&mut self, message: &str, cx: &mut Context<Self>) {
        if let Some(first) = self.first_message.take() {
            if let Stage::Sending { session_id } = &first.stage
                && self.state.tabs.active_id() == Some(session_id.as_str())
            {
                self.state.tabs.close(session_id);
            }
            self.composer
                .update(cx, |composer, cx| composer.submit_failed(message, cx));
            cx.notify();
        }
    }

    pub(super) fn fail_first_message_source(
        &mut self,
        source: &crate::i18n::LocalizedSource,
        cx: &mut Context<Self>,
    ) {
        if let Some(first) = self.first_message.take() {
            if let Stage::Sending { session_id } = &first.stage
                && self.state.tabs.active_id() == Some(session_id.as_str())
            {
                self.state.tabs.close(session_id);
            }
            self.composer.update(cx, |composer, cx| {
                composer.submit_failed_source(source.clone(), cx)
            });
            cx.notify();
        }
    }

    pub(super) fn expire_first_message(&mut self, cx: &mut Context<Self>) {
        if !self
            .first_message
            .as_ref()
            .is_some_and(|first| first.session_wait_expired(self.now_ms))
        {
            return;
        }
        // 超时时服务端已建好空快速对话，必须顺手归档，否则重试会再建一条。
        let orphan = self
            .first_message
            .as_ref()
            .and_then(|first| first.pending_chat_id())
            .map(str::to_owned);
        if let Some(chat_id) = orphan
            && self.connection.is_some()
            && self.daemon.status.state == ConnectionState::Online
        {
            self.send_request_with_context(
                PendingRequestKind::Archive,
                RpcCommand::ArchiveTarget {
                    target: soxu_protocol::SessionTarget::QuickChat {
                        chat_id: chat_id.clone(),
                    },
                    archived: true,
                },
                Some(RequestContext::Archive {
                    target: soxu_protocol::SessionTarget::QuickChat { chat_id },
                    archived: true,
                }),
                cx,
            );
        }
        let expired_source =
            crate::i18n::LocalizedSource::new("legacy.shell.f.first_message_expired");
        self.fail_first_message_source(&expired_source, cx);
        self.push_error_toast_ui(
            PendingRequestKind::SubmitTurn.failure_title(),
            expired_source,
            crate::i18n::LocalizedSource::from_localized(copy::FIRST_MESSAGE_EXPIRED_HINT),
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::{
        ConnectionState, DaemonConnection, DaemonStatus, DaemonUpdate, RecordedRequest,
        RequestOutcome, WorkerRequest,
    };
    use crate::preview::PreviewTimeline;
    use crate::timeline::model::TimelineSnapshot;
    use gpui::{Modifiers, TestAppContext, VisualTestContext, WindowHandle};
    use soxu_protocol::{QuickChatSummary, StateSnapshot, TurnLifecycleState, WorkspaceBucket};
    use std::sync::Arc;

    fn open_online_empty_shell(
        cx: &mut TestAppContext,
    ) -> (
        WindowHandle<WorkbenchShell>,
        impl FnMut() -> Option<RecordedRequest> + use<>,
        DaemonStatus,
    ) {
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        let window = cx.open_window(
            gpui::size(gpui::px(1280.0), gpui::px(720.0)),
            WorkbenchShell::new,
        );
        let (connection, request) = DaemonConnection::recording();
        let online = DaemonStatus {
            state: ConnectionState::Online,
            ..DaemonStatus::default()
        };
        window
            .update(cx, |shell, window, cx| {
                shell.connection = Some(connection);
                shell.apply_daemon_update(
                    DaemonUpdate::Snapshot {
                        snapshot: Arc::new(StateSnapshot::default()),
                        status: online.clone(),
                    },
                    window,
                    cx,
                );
                shell
                    .composer
                    .update(cx, |composer, cx| composer.focus_editor(window, cx));
            })
            .expect("安装守护进程夹具");
        cx.run_until_parked();
        (window, request, online)
    }

    fn exercise_first_message(cx: &mut TestAppContext, succeeds: bool) {
        let (window, mut request, online) = open_online_empty_shell(cx);
        cx.simulate_input(*window, "first message");
        cx.simulate_keystrokes(*window, "enter");
        cx.run_until_parked();
        let create = request().expect("首条消息应发起建聊");
        assert!(
            matches!(create.operation, WorkerRequest::Rpc(command) if matches!(*command, RpcCommand::CreateQuickChat { .. }))
        );
        let chat = QuickChatSummary {
            chat_id: "created-chat".into(),
            title: "First chat".into(),
            agent_id: "pi".into(),
            model_id: String::new(),
            bucket: WorkspaceBucket::Done,
            archived: false,
            updated_at: chrono::Utc::now(),
        };
        window
            .update(cx, |shell, window, cx| {
                assert_eq!(shell.composer.read(cx).draft_text(cx), "first message");
                shell.apply_daemon_update(
                    DaemonUpdate::Response {
                        request_id: create.request_id,
                        outcome: RequestOutcome::Ok(Box::new(RpcResultData::QuickChatCreated(
                            chat.clone(),
                        ))),
                    },
                    window,
                    cx,
                );
            })
            .expect("先到的建聊回包");
        assert!(request().is_none(), "先等待协议中的真实会话 ID");
        let mut snapshot = super::super::tests::refresh_fixture("created-session");
        snapshot.sessions[0].target = soxu_protocol::SessionTarget::QuickChat {
            chat_id: chat.chat_id,
        };
        window
            .update(cx, |shell, window, cx| {
                shell.apply_daemon_update(
                    DaemonUpdate::Snapshot {
                        snapshot: Arc::new(snapshot),
                        status: online,
                    },
                    window,
                    cx,
                );
                assert_eq!(shell.state.tabs.active_id(), Some("created-session"));
            })
            .expect("后到的会话映射");
        let submit = request().expect("映射到位后自动发首条消息");
        assert!(
            matches!(submit.operation, WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::SubmitTurn { session_id, text, .. } if session_id == "created-session" && text == "first message"))
        );
        window
            .update(cx, |shell, window, cx| {
                assert!(shell.first_message.is_some());
                let outcome = if succeeds {
                    RequestOutcome::Ok(Box::new(RpcResultData::TurnSubmitted {
                        session_id: "created-session".into(),
                        lifecycle: TurnLifecycleState::Running,
                        queued_id: None,
                    }))
                } else {
                    RequestOutcome::Failed(Box::new(crate::daemon::transport_error(
                        "submit failed",
                        "retry",
                    )))
                };
                shell.apply_daemon_update(
                    DaemonUpdate::Response {
                        request_id: submit.request_id,
                        outcome,
                    },
                    window,
                    cx,
                );
                assert!(shell.first_message.is_none());
                if succeeds {
                    shell.state.tabs.close_active();
                } else {
                    assert!(shell.state.tabs.is_empty());
                    assert_eq!(
                        shell.state.toasts.latest().map(|toast| toast.level),
                        Some(ToastLevel::Danger)
                    );
                }
                shell.flush_runtime_bindings(window, cx);
                assert_eq!(
                    shell.composer.read(cx).draft_text(cx),
                    if succeeds { "" } else { "first message" }
                );
            })
            .expect("只有真实提交成功清理空态草稿");
        assert!(request().is_none());
    }

    #[gpui::test]
    fn first_message_creates_quick_chat_then_submits(cx: &mut TestAppContext) {
        exercise_first_message(cx, true);
    }

    #[gpui::test]
    fn rejected_first_message_retains_empty_state_draft(cx: &mut TestAppContext) {
        exercise_first_message(cx, false);
    }

    #[gpui::test]
    fn in_flight_first_message_preserves_new_autocomplete(cx: &mut TestAppContext) {
        let (window, mut request, _) = open_online_empty_shell(cx);
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        let click_send = |visual: &mut VisualTestContext| {
            let send = visual
                .debug_bounds("composer-send")
                .expect("输入舱发送按钮");
            visual.simulate_click(send.center(), Modifiers::none());
            visual.run_until_parked();
        };
        let autocomplete_visible = |visual: &mut VisualTestContext| {
            visual
                .debug_bounds("composer-autocomplete-surface")
                .is_some()
        };
        visual.simulate_input("/pl");
        assert!(autocomplete_visible(visual));
        click_send(visual);
        let first = request().expect("宿主受理首条消息并发起建聊");
        assert!(
            matches!(first.operation, WorkerRequest::Rpc(command) if matches!(*command, RpcCommand::CreateQuickChat { .. }))
        );
        assert!(!autocomplete_visible(visual));

        window
            .update(visual, |shell, window, cx| {
                assert!(shell.first_message.is_some());
                assert!(shell.state.tabs.is_empty());
                shell
                    .composer
                    .update(cx, |composer, cx| composer.focus_editor(window, cx));
            })
            .expect("建聊在途时返回空态输入舱");
        visual.simulate_input("\n/he");
        assert!(autocomplete_visible(visual));
        click_send(visual);
        assert!(request().is_none(), "在途期间不得再次发起建聊");
        window
            .read_with(visual, |shell, cx| {
                assert_eq!(shell.composer.read(cx).draft_text(cx), "/pl\n/he");
            })
            .expect("拒绝发送时保留完整草稿");
        assert!(autocomplete_visible(visual), "宿主拒绝时不得清除新补全");

        window
            .update(visual, |shell, window, cx| {
                shell.apply_daemon_update(
                    DaemonUpdate::Response {
                        request_id: first.request_id,
                        outcome: RequestOutcome::Failed(Box::new(crate::daemon::transport_error(
                            "create failed",
                            "retry",
                        ))),
                    },
                    window,
                    cx,
                );
                assert!(shell.first_message.is_none());
                shell
                    .composer
                    .update(cx, |composer, cx| composer.focus_editor(window, cx));
            })
            .expect("模拟首条消息失败");
        visual.run_until_parked();
        assert!(autocomplete_visible(visual));
        visual.simulate_keystrokes("alt-enter");
        let retry = request().expect("失败清除在途状态后允许重试");
        assert!(
            matches!(retry.operation, WorkerRequest::Rpc(command) if matches!(*command, RpcCommand::CreateQuickChat { .. }))
        );
        assert!(request().is_none(), "重试只发起一次建聊");
        assert!(!autocomplete_visible(visual));
    }
}

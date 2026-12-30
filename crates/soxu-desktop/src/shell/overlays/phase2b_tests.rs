//! Phase 2-B：Git 写能力解锁与原生历史动作接线回归。

use super::data::HistoryActionBlocker;
use super::*;
use crate::daemon::{
    ConnectionState, DaemonConnection, DaemonStatus, DaemonUpdate, RecordedRequest, RequestOutcome,
    WorkerRequest,
};
use crate::i18n::tr;
use crate::modals::commit::git_write_blocker;
use crate::modals::{CommitFile, CommitKind, ModalKind};
use crate::preview::PreviewTimeline;
use crate::shell::{Load, WorkbenchShell};
use crate::timeline::model::TimelineSnapshot;
use crate::ui::requests::{NativeHistoryAction, PendingRequestKind, RequestContext};
use crate::ui::views::WorkbenchHost;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use soxu_protocol::{
    ActionableError, CommitApprovalTicket, CommitIndexSyncPlan, CommitPathPreview,
    CommitPlanPreview, CommitStage, CommitVerificationRequirements, DaemonFeature,
    DaemonFeatureSet, GitOperationId, GitOperationPathScope, GitOperationRecord, GitOperationStage,
    GitPathChange, GitPathChangeKind, NativeHistoryActionRequest, NativeHistoryEntry,
    NativeHistoryEntryId, RewindApprovalTicket, RewindPlanPreview, RewindStage, RpcCommand,
    RpcResultData, SessionSummary, StateSnapshot,
};

fn mount(
    cx: &mut TestAppContext,
) -> (
    WindowHandle<WorkbenchShell>,
    impl FnMut() -> Option<RecordedRequest> + use<>,
) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.), px(720.)), WorkbenchShell::new);
    let (connection, next) = DaemonConnection::recording();
    window
        .update(cx, |shell, _, _| shell.connection = Some(connection))
        .expect("安装录制连接");
    (window, next)
}

fn draw(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

fn online_with(features: &[DaemonFeature]) -> DaemonStatus {
    DaemonStatus {
        state: ConnectionState::Online,
        capabilities: Some(DaemonFeatureSet::from_features(features.to_vec())),
        ..Default::default()
    }
}

fn response(request: RecordedRequest, result: RpcResultData) -> DaemonUpdate {
    DaemonUpdate::Response {
        request_id: request.request_id,
        outcome: RequestOutcome::Ok(Box::new(result)),
    }
}

fn commit_plan(workspace: &str) -> CommitPlanPreview {
    CommitPlanPreview {
        operation_id: GitOperationId("op-commit".into()),
        workspace_id: workspace.into(),
        parent_oid: "a".repeat(40),
        target_branch_ref: "refs/heads/main".into(),
        selected_paths: vec!["src/lib.rs".into()],
        files: vec![CommitPathPreview {
            change: GitPathChange {
                kind: GitPathChangeKind::Modified,
                path: "src/lib.rs".into(),
                previous_path: None,
            },
            source: soxu_protocol::CommitContentSource::Worktree,
            content_digest: None,
            size_bytes: Some(12),
            risks: Vec::new(),
        }],
        unselected_staged_paths: Vec::new(),
        replaced_staged_paths: Vec::new(),
        requirements: CommitVerificationRequirements {
            hooks: Vec::new(),
            hook_adapter_available: false,
            signature_required: false,
        },
        index_sync: CommitIndexSyncPlan {
            install_paths: vec!["src/lib.rs".into()],
            preserve_staged_paths: Vec::new(),
        },
        blockers: Vec::new(),
        plan_digest: "digest-commit".into(),
        expires_at: chrono::Utc::now() + chrono::Duration::minutes(5),
    }
}

fn rewind_plan(workspace: &str, session: &str) -> RewindPlanPreview {
    RewindPlanPreview {
        operation_id: GitOperationId("op-rewind".into()),
        workspace_id: workspace.into(),
        session_id: session.into(),
        actions: Vec::new(),
        worktree_changes: Vec::new(),
        index_changes: Vec::new(),
        blockers: Vec::new(),
        estimated_safety_bytes: 0,
        plan_digest: "digest-rewind".into(),
        expires_at: chrono::Utc::now() + chrono::Duration::minutes(5),
    }
}

fn git_record(
    operation_id: &str,
    workspace: &str,
    stage: GitOperationStage,
    summary: &str,
) -> GitOperationRecord {
    GitOperationRecord {
        operation_id: GitOperationId(operation_id.into()),
        workspace_id: workspace.into(),
        session_id: None,
        stage,
        error_code: None,
        published_commit: None,
        applied: GitOperationPathScope {
            worktree_paths: Vec::new(),
            index_paths: Vec::new(),
        },
        pending_recovery: GitOperationPathScope {
            worktree_paths: Vec::new(),
            index_paths: Vec::new(),
        },
        unknown: GitOperationPathScope {
            worktree_paths: Vec::new(),
            index_paths: Vec::new(),
        },
        safety: None,
        ref_published_index_pending: false,
        summary: summary.into(),
    }
}

fn seed_commit(shell: &mut WorkbenchShell, cx: &mut Context<WorkbenchShell>) {
    shell.overlay_host.update(cx, |host, cx| {
        host.fields
            .commit_summary
            .update(cx, |field, cx| field.set_value("完善提交执行链路", cx));
        host.fields
            .commit_scope
            .update(cx, |field, cx| field.set_value("desktop", cx));
        host.sync_commit_fields(cx);
        host.commit.draft.kind = CommitKind::Feat;
        host.commit.draft.files = vec![CommitFile::new("src/lib.rs", 2, 1)];
        host.commit.workspace_id = Some("workbench".into());
        host.commit.preview = Load::Ready(commit_plan("workbench"));
        cx.notify();
    });
}

fn dirty_workspace(shell: &mut WorkbenchShell, cx: &mut Context<WorkbenchShell>) {
    shell.state.active_workspace = Some("workbench".into());
    shell.state.right_panel.rebind_workspace(Some("workbench"));
    shell
        .state
        .right_panel
        .diff
        .set_files(vec![crate::right_panel::DiffFile::new(
            GitPathChange {
                path: "src/lib.rs".into(),
                previous_path: None,
                kind: GitPathChangeKind::Modified,
            },
            2,
            1,
        )]);
    shell.state.right_panel.diff.load = crate::right_panel::DiffLoadState::Ready;
    shell.sync_chrome(cx);
}

#[test]
fn git_write_blocker_distinguishes_offline_and_missing_capability() {
    for kind in [ModalKind::Commit, ModalKind::Rewind] {
        let offline = git_write_blocker(kind, false, false).expect("离线必须禁用");
        assert!(offline.contains("守护进程未连接"));
        let missing = git_write_blocker(kind, true, false).expect("无能力必须禁用");
        assert!(missing.contains("Git 写入能力"));
        assert!(git_write_blocker(kind, true, true).is_none());
    }
    assert!(git_write_blocker(ModalKind::Inspector, false, false).is_none());
    assert!(git_write_blocker(ModalKind::Pairing, false, false).is_none());
}

#[gpui::test]
fn commit_execute_unlocks_with_git_write_and_closes_on_completion(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = online_with(&[DaemonFeature::WorkspaceDiff]);
            dirty_workspace(shell, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Commit), window, cx);
            seed_commit(shell, cx);
            assert!(
                shell
                    .overlay_host
                    .read(cx)
                    .commit_execute_request()
                    .is_none(),
                "未声明 GitWrite 时不得组出执行请求"
            );
            shell.execute_commit(window, cx);
        })
        .expect("无能力时提交门控");
    assert!(
        next().is_none(),
        "缺少 GitWrite 能力时不得下发 ExecuteStructuredCommit"
    );
    let blocker = git_write_blocker(ModalKind::Commit, true, false).expect("缺失能力原因");
    let selector: &'static str =
        Box::leak(format!("commit-git-write-blocker:{blocker}").into_boxed_str());
    draw(visual);
    assert!(
        visual.debug_bounds(selector).is_some(),
        "提交弹窗必须展示本地化的写入禁用原因"
    );

    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = online_with(&[DaemonFeature::WorkspaceDiff, DaemonFeature::GitWrite]);
            shell.sync_chrome(cx);
            assert!(shell.overlay_host.read(cx).context().git_write);
            assert!(
                shell.overlay_host.read(cx).commit_execute_request().is_some(),
                "有效预演与门禁必须组出执行请求：preview={:?} diff_load={:?} diff_files={:?} draft_files={:?} workspace={:?} can_submit={} gate={:?}",
                shell.overlay_host.read(cx).commit.preview,
                shell.state.right_panel.diff.load,
                shell.state.right_panel.diff.files,
                shell.overlay_host.read(cx).commit.draft.files,
                shell.overlay_host.read(cx).commit.workspace_id,
                shell.overlay_host.read(cx).commit.draft.can_submit(),
                shell.overlay_host.read(cx).commit.draft.gate(),
            );
            shell.execute_commit(window, cx);
            shell.overlay_host.update(cx, |host, _| {
                assert!(host.commit.execution.is_some());
                assert!(host.commit_execute_request().is_none());
                assert!(host.commit_preview_request().is_none());
                assert!(!host.commit.sync_text("编辑", "", ""));
                assert!(!host.commit.toggle("src/lib.rs"));
            });
            shell.execute_commit(window, cx);
        })
        .expect("声明 GitWrite 后执行提交");
    let sent = next().expect("应下发提交执行请求");
    assert!(next().is_none(), "重复执行不得发送第二次写入");
    assert!(
        matches!(
            &sent.operation,
            WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::ExecuteStructuredCommit(_))
        ),
        "必须发送 ExecuteStructuredCommit：{:?}",
        sent.operation
    );
    let record = git_record(
        "op-commit",
        "workbench",
        GitOperationStage::StructuredCommit(CommitStage::Completed),
        "提交完成",
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                response(sent, RpcResultData::StructuredCommitExecuted(record)),
                window,
                cx,
            );
            assert_eq!(shell.state.overlay.modals().kind(), None);
            assert_eq!(shell.overlay_host.read(cx).open_modal(), None);
            assert_eq!(
                shell
                    .state
                    .toasts
                    .latest()
                    .map(|toast| toast.title.as_str()),
                Some(PendingRequestKind::CommitExecute.success_label().text())
            );
        })
        .expect("提交成功必须关闭弹窗并刷新状态");
}

#[gpui::test]
fn commit_execute_discards_stale_generation_result(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status =
                online_with(&[DaemonFeature::WorkspaceDiff, DaemonFeature::GitWrite]);
            dirty_workspace(shell, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Commit), window, cx);
            seed_commit(shell, cx);
            shell.execute_commit(window, cx);
        })
        .expect("发送提交执行");
    let sent = next().expect("提交执行请求");
    handle
        .update(cx, |shell, window, cx| {
            shell
                .overlay_host
                .update(cx, |host, cx| host.begin_connection(cx));
            let record = git_record(
                "op-commit",
                "workbench",
                GitOperationStage::StructuredCommit(CommitStage::Completed),
                "陈旧成功",
            );
            shell.apply_daemon_update(
                response(sent, RpcResultData::StructuredCommitExecuted(record)),
                window,
                cx,
            );
            assert_eq!(
                shell.overlay_host.read(cx).open_modal(),
                Some(ModalKind::Commit),
                "旧代次成功不得关闭新连接的弹窗"
            );
            assert!(
                shell.overlay_host.read(cx).commit.preview.is_idle(),
                "握手必须使旧预演失效"
            );
            assert!(shell.state.toasts.is_empty(), "陈旧回包不得弹成功提示");
            shell.overlay_host.update(cx, |host, _| {
                assert!(host.commit.execution.is_none());
                assert!(host.commit_execute_request().is_none());
                assert!(host.commit_preview_request().is_some());
            });
        })
        .expect("前置握手代次后的迟到回包");
}

#[gpui::test]
fn commit_execute_failure_is_redacted_in_modal_and_toast(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status =
                online_with(&[DaemonFeature::WorkspaceDiff, DaemonFeature::GitWrite]);
            dirty_workspace(shell, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Commit), window, cx);
            seed_commit(shell, cx);
            shell.execute_commit(window, cx);
        })
        .expect("发送提交执行");
    let sent = next().expect("提交执行请求");
    handle
        .update(cx, |shell, window, cx| {
            let error = ActionableError::new(
                soxu_protocol::ErrorCode::Unsupported,
                "失败 sk-secret-token",
                "未执行",
                "重试",
            );
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: sent.request_id,
                    outcome: RequestOutcome::Failed(Box::new(error)),
                },
                window,
                cx,
            );
            let error = shell
                .overlay_host
                .read(cx)
                .commit
                .error
                .clone()
                .expect("失败原因必须回填弹窗");
            assert!(!error.contains("sk-secret-token"), "错误必须脱敏：{error}");
            assert!(error.contains(crate::modals::inspector::MASK));
            let toast = shell.state.toasts.latest().expect("失败 Toast");
            let detail = format!("{} {}", toast.title, toast.detail.as_deref().unwrap_or(""));
            assert!(!detail.contains("sk-secret-token"));
            assert_eq!(
                shell.overlay_host.read(cx).open_modal(),
                Some(ModalKind::Commit)
            );
        })
        .expect("失败必须留在弹窗并安全脱敏");
}

#[gpui::test]
fn rewind_execute_sends_ticket_and_closes_on_completion(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = online_with(&[DaemonFeature::GitWrite]);
            dirty_workspace(shell, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Rewind), window, cx);
            shell.overlay_host.update(cx, |host, cx| {
                host.rewind.set_target(Some(("workbench", "session-1")));
                host.rewind.select("cp-1");
                host.rewind.preview = Load::Ready(rewind_plan("workbench", "session-1"));
                assert!(host.rewind.acknowledge());
                cx.notify();
            });
            shell.execute_rewind(window, cx);
            shell.overlay_host.update(cx, |host, _| {
                assert!(host.rewind.execution.is_some());
                assert!(host.rewind_execute_request().is_none());
                assert!(host.rewind_preview_request().is_none());
                assert!(!host.rewind.select("cp-2"));
                assert!(!host.rewind.acknowledge());
            });
            shell.execute_rewind(window, cx);
        })
        .expect("发送回退执行");
    let sent = next().expect("回退执行请求");
    assert!(next().is_none(), "重复回退不得发送第二次写入");
    let command = match &sent.operation {
        WorkerRequest::Rpc(command) => command.as_ref(),
        other => panic!("应发送 RPC，实际 {other:?}"),
    };
    let RpcCommand::ExecuteRewind(ticket) = command else {
        panic!("应发送 ExecuteRewind");
    };
    let RewindApprovalTicket {
        operation_id,
        workspace_id,
        session_id,
        plan_digest,
        ..
    } = ticket;
    assert_eq!(operation_id.0, "op-rewind");
    assert_eq!(workspace_id, "workbench");
    assert_eq!(session_id, "session-1");
    assert_eq!(plan_digest, "digest-rewind");
    let record = git_record(
        "op-rewind",
        "workbench",
        GitOperationStage::Rewind(RewindStage::Completed),
        "回退完成",
    );
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                response(sent, RpcResultData::RewindExecuted(record)),
                window,
                cx,
            );
            assert_eq!(shell.state.overlay.modals().kind(), None);
            assert_eq!(
                shell
                    .state
                    .toasts
                    .latest()
                    .map(|toast| toast.title.as_str()),
                Some(PendingRequestKind::RewindExecute.success_label().text())
            );
        })
        .expect("回退成功必须关闭弹窗");
}

fn history_entries() -> Vec<NativeHistoryEntry> {
    vec![
        NativeHistoryEntry {
            entry_id: "nh_0123456789abcdef".into(),
            agent_id: "claude".into(),
            title: "可恢复会话".into(),
            project_label: Some("Soxu".into()),
            updated_at: None,
            read_only: false,
        },
        NativeHistoryEntry {
            entry_id: "not-a-handle".into(),
            agent_id: "codex".into(),
            title: "非法句柄条目".into(),
            project_label: Some("Soxu".into()),
            updated_at: None,
            read_only: false,
        },
    ]
}

fn open_history(shell: &mut WorkbenchShell, window: &mut Window, cx: &mut Context<WorkbenchShell>) {
    shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Inspector), window, cx);
    shell.overlay_host.update(cx, |host, cx| {
        host.inspector.history = Load::Ready(history_entries());
        cx.notify();
    });
}

#[gpui::test]
fn history_action_blocker_covers_offline_capability_invalid_and_inflight(cx: &mut TestAppContext) {
    let (handle, _next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = online_with(&[
                DaemonFeature::NativeHistoryListing,
                DaemonFeature::NativeHistoryActions,
            ]);
            shell.sync_chrome(cx);
            open_history(shell, window, cx);
            let host = shell.overlay_host.read(cx);
            let data = host.inspector.clone();
            let mut context = host.context().clone();
            let valid = "nh_0123456789abcdef";
            assert_eq!(
                super::data::history_action_blocker(&context, &data, valid),
                None
            );
            assert_eq!(
                super::data::history_action_blocker(&context, &data, "bad"),
                Some(HistoryActionBlocker::InvalidHandle)
            );
            context.connected = false;
            assert_eq!(
                super::data::history_action_blocker(&context, &data, valid),
                Some(HistoryActionBlocker::Offline)
            );
            context.connected = true;
            context.native_history_actions = false;
            assert_eq!(
                super::data::history_action_blocker(&context, &data, valid),
                Some(HistoryActionBlocker::CapabilityMissing)
            );
            let mut in_flight = data.clone();
            assert!(in_flight.begin_history_action(valid.into(), NativeHistoryAction::Resume, 0));
            context.native_history_actions = true;
            assert_eq!(
                super::data::history_action_blocker(&context, &in_flight, valid),
                Some(HistoryActionBlocker::InProgress)
            );
        })
        .expect("历史动作门控状态");
}

#[gpui::test]
fn history_actions_gate_by_capability_and_handle_and_fork_opens_new_session(
    cx: &mut TestAppContext,
) {
    let (handle, mut next) = mount(cx);
    let valid = "nh_0123456789abcdef";
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = DaemonStatus {
                state: ConnectionState::Online,
                capabilities: Some(DaemonFeatureSet::disabled()),
                ..Default::default()
            };
            shell.sync_chrome(cx);
            open_history(shell, window, cx);
            shell.native_history_action(valid, NativeHistoryAction::Fork, window, cx);
        })
        .expect("缺少动作能力时拒绝");
    assert!(next().is_none());
    handle
        .read_with(cx, |shell, _| {
            assert_eq!(
                shell
                    .state
                    .toasts
                    .latest()
                    .map(|toast| toast.title.as_str()),
                Some(tr("history.action_capability_missing"))
            )
        })
        .expect("缺少能力提示");

    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = online_with(&[DaemonFeature::NativeHistoryActions]);
            shell.sync_chrome(cx);
            shell.native_history_action("bad", NativeHistoryAction::Resume, window, cx);
        })
        .expect("非法句柄拒绝");
    assert!(next().is_none());
    handle
        .read_with(cx, |shell, _| {
            assert_eq!(
                shell
                    .state
                    .toasts
                    .latest()
                    .map(|toast| toast.title.as_str()),
                Some(tr("history.action_invalid_handle"))
            )
        })
        .expect("非法句柄提示");

    handle
        .update(cx, |shell, window, cx| {
            shell.native_history_action(valid, NativeHistoryAction::Fork, window, cx);
            assert!(
                shell
                    .overlay_host
                    .read(cx)
                    .inspector
                    .history_action
                    .is_some()
            );
            shell.native_history_action(valid, NativeHistoryAction::Resume, window, cx);
        })
        .expect("发起分叉并阻止并发动作");
    let sent = next().expect("分叉请求");
    assert!(
        matches!(
            &sent.operation,
            WorkerRequest::Rpc(command)
                if matches!(command.as_ref(), RpcCommand::ForkNativeHistory(NativeHistoryActionRequest { entry_id, .. }) if entry_id == &NativeHistoryEntryId::try_from(valid.to_owned()).expect("合法句柄"))
        ),
        "应发送 ForkNativeHistory：{:?}",
        sent.operation
    );
    assert!(next().is_none(), "在途时不得重复发包");
    handle
        .read_with(cx, |shell, _| {
            assert_eq!(
                shell
                    .state
                    .toasts
                    .latest()
                    .map(|toast| toast.title.as_str()),
                Some(tr("history.action_in_progress"))
            )
        })
        .expect("在途提示");

    let mut session: SessionSummary =
        crate::shell::tests::refresh_fixture("forked").sessions[0].clone();
    session.target = soxu_protocol::SessionTarget::Workspace {
        workspace_id: "workbench".into(),
    };
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                response(sent, RpcResultData::NativeHistoryActioned(session.clone())),
                window,
                cx,
            );
            assert_eq!(shell.state.tabs.active_id(), Some("forked"));
            assert_eq!(shell.overlay_host.read(cx).open_modal(), None);
            assert!(
                shell
                    .overlay_host
                    .read(cx)
                    .inspector
                    .history_action
                    .is_none()
            );
            assert_eq!(
                shell
                    .state
                    .toasts
                    .latest()
                    .map(|toast| toast.title.as_str()),
                Some(PendingRequestKind::NativeHistoryFork.success_label().text())
            );
        })
        .expect("分叉成功后切换激活会话并关闭面板");
}

#[gpui::test]
fn history_action_discards_stale_generation_and_reports_failure(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    let valid = "nh_0123456789abcdef";
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = online_with(&[DaemonFeature::NativeHistoryActions]);
            shell.sync_chrome(cx);
            open_history(shell, window, cx);
            shell.native_history_action(valid, NativeHistoryAction::Resume, window, cx);
        })
        .expect("发起恢复");
    let sent = next().expect("恢复请求");
    assert!(matches!(
        &sent.operation,
        WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::ResumeNativeHistory(_))
    ));
    let session = crate::shell::tests::refresh_fixture("stale").sessions[0].clone();
    handle
        .update(cx, |shell, window, cx| {
            shell
                .overlay_host
                .update(cx, |host, cx| host.begin_connection(cx));
            shell.apply_daemon_update(
                response(sent, RpcResultData::NativeHistoryActioned(session)),
                window,
                cx,
            );
            assert_eq!(shell.state.tabs.active_id(), None);
            assert_eq!(
                shell.overlay_host.read(cx).open_modal(),
                Some(ModalKind::Inspector)
            );
        })
        .expect("迟到恢复响应不得激活会话");

    handle
        .update(cx, |shell, window, cx| {
            open_history(shell, window, cx);
            shell.native_history_action(valid, NativeHistoryAction::Resume, window, cx);
        })
        .expect("重新发起恢复");
    let sent = next().expect("恢复请求");
    handle
        .update(cx, |shell, window, cx| {
            let error = ActionableError::new(
                soxu_protocol::ErrorCode::Unsupported,
                "恢复失败",
                "未创建会话",
                "重试",
            );
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: sent.request_id,
                    outcome: RequestOutcome::Failed(Box::new(error)),
                },
                window,
                cx,
            );
            let host = shell.overlay_host.read(cx);
            assert!(host.inspector.history_action.is_none());
            assert!(host.inspector.history_action_error.is_some());
        })
        .expect("失败结算并回填错误");
}

// 保持 RequestContext 变体构造在编译期受检：执行前上下文必须携带当前握手代次。
#[test]
fn phase2b_request_contexts_carry_generation() {
    let commit = RequestContext::CommitExecute {
        workspace_id: "w".into(),
        operation_id: "op".into(),
        plan_digest: "d".into(),
        generation: 7,
    };
    assert!(matches!(
        commit,
        RequestContext::CommitExecute { generation: 7, .. }
    ));
    let _ = CommitApprovalTicket {
        operation_id: GitOperationId("op".into()),
        workspace_id: "w".into(),
        selected_paths: Vec::new(),
        plan_digest: "d".into(),
        idempotency_key: "k".into(),
        expires_at: chrono::Utc::now(),
    };
    let _ = StateSnapshot::default();
}

#[gpui::test]
fn rewind_transport_uncertainty_queries_status_and_rejects_old_connection(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = online_with(&[DaemonFeature::GitWrite]);
            let mut snapshot = crate::shell::tests::refresh_fixture("session-1");
            snapshot.sessions[0].target = soxu_protocol::SessionTarget::Workspace {
                workspace_id: "workbench".into(),
            };
            shell
                .state
                .tabs
                .open(crate::ui::tabs::SessionTab::from_summary(
                    &snapshot.sessions[0],
                ));
            shell
                .daemon
                .projection
                .apply_snapshot(std::sync::Arc::new(snapshot));
            dirty_workspace(shell, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Rewind), window, cx);
            shell.overlay_host.update(cx, |host, _| {
                host.rewind.set_target(Some(("workbench", "session-1")));
                host.rewind.select("cp-1");
                host.rewind.preview = Load::Ready(rewind_plan("workbench", "session-1"));
                assert!(host.rewind.acknowledge());
            });
            shell.execute_rewind(window, cx);
        })
        .expect("发送回退");
    let sent = std::iter::from_fn(&mut next).find(|request| matches!(&request.operation, WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::ExecuteRewind(_)))).expect("回退请求");
    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: sent.request_id,
                    outcome: RequestOutcome::Transport(Box::new(crate::daemon::transport_error(
                        "网络失败",
                        "回查",
                    ))),
                },
                window,
                cx,
            );
        })
        .expect("传输不确定");
    let status = std::iter::from_fn(&mut next).find(|request| matches!(&request.operation, WorkerRequest::Rpc(command) if matches!(command.as_ref(), RpcCommand::GetGitOperationStatus(query) if query.kind == soxu_protocol::GitOperationKind::Rewind && query.session_id.as_deref() == Some("session-1")))).expect("回退必须按操作与会话回查");
    handle
        .update(cx, |shell, window, cx| {
            shell
                .overlay_host
                .update(cx, |host, cx| host.begin_connection(cx));
            let mut record = git_record(
                "op-rewind",
                "workbench",
                GitOperationStage::Rewind(RewindStage::Completed),
                "迟到状态",
            );
            record.session_id = Some("session-1".into());
            shell.apply_daemon_update(
                response(status, RpcResultData::GitOperationStatus(record)),
                window,
                cx,
            );
            assert!(shell.overlay_host.read(cx).rewind.error.is_none());
        })
        .expect("旧连接回查不得覆盖新状态");
}

#[gpui::test]
fn git_status_projects_external_text_for_both_privacy_modes(cx: &mut TestAppContext) {
    let (handle, _) = mount(cx);
    handle
        .update(cx, |shell, window, cx| {
            shell.daemon.status = online_with(&[DaemonFeature::GitWrite]);
            dirty_workspace(shell, cx);
            shell.dispatch_workbench(WorkbenchAction::OpenModal(ModalKind::Commit), window, cx);
            seed_commit(shell, cx);
            shell.overlay_host.update(cx, |host, cx| {
                let query = soxu_protocol::GitOperationStatusQuery {
                    workspace_id: "workbench".into(),
                    session_id: None,
                    kind: soxu_protocol::GitOperationKind::StructuredCommit,
                    lookup: soxu_protocol::GitOperationLookup::OperationId {
                        operation_id: GitOperationId("op-commit".into()),
                    },
                };
                let context = RequestContext::GitOperationStatus {
                    query,
                    generation: host.connection_generation(),
                    revision: host.commit.revision,
                };
                for redact_home in [true, false] {
                    host.context.redact_home = redact_home;
                    for (summary, forbidden) in [
                        (
                            &format!("https://fixture:{}@example.invalid/path", "fixture-value"),
                            "fixture-value",
                        ),
                        (&"连接 192.168.0.42".to_owned(), "192.168.0.42"),
                        (
                            &["/home", "fixture", "project"].join("/"),
                            "fixture/project",
                        ),
                    ] {
                        let record = git_record(
                            "op-commit",
                            "workbench",
                            GitOperationStage::StructuredCommit(CommitStage::Completed),
                            summary,
                        );
                        assert!(host.apply_result(
                            PendingRequestKind::GitOperationStatus,
                            Some(&context),
                            &RpcResultData::GitOperationStatus(record),
                            cx
                        ));
                        let text = host.commit.error.as_deref().expect("状态回填");
                        assert_eq!(text, crate::shell::redact_export_text(summary, redact_home));
                        assert_eq!(
                            text.contains(forbidden),
                            !redact_home && summary.starts_with("/home/")
                        );
                    }
                }
                host.commit.invalidate();
                assert!(
                    !host.current_git_status(Some(&context)),
                    "换草稿后状态回查失效"
                );
            });
        })
        .expect("双态隐私投影");
}

use super::*;
use crate::focus::FocusStack;
use crate::layout::Breakpoint;
use crate::layout::LayoutPlan;
use crate::tokens::{layout, sizing};

#[derive(Clone, Copy)]
enum LateEvents {
    Pty,
    Queue,
    Approval,
    Question,
    ApprovalAfterFloor,
    QuestionAfterFloor,
}

impl LateEvents {
    fn waits_for_settlement(self) -> bool {
        matches!(
            self,
            Self::Approval | Self::Question | Self::ApprovalAfterFloor | Self::QuestionAfterFloor
        )
    }

    fn crosses_floor(self) -> bool {
        matches!(self, Self::ApprovalAfterFloor | Self::QuestionAfterFloor)
    }
}

mod chrome;
mod connection;
mod i18n_r3;
mod input_state;
mod keys;
mod locale_switch;
mod material;
mod panels;
mod phase2b_symbols_tests;
mod placeholder_inputs_r3;
mod remote_repaint;
mod replay;
mod timeline_replay;
mod wave_u5_matrix;

#[test]
fn shell_focus_slice_defaults_to_global() {
    let shell_state = FocusStack::new();
    assert_eq!(shell_state.effective_context(), "WorkbenchGlobal");
}

/// 阻断 5：选中工作区是权威目标；别的会话不得替它作答。
#[gpui::test]
fn composer_typing_preserves_cached_chrome(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(
            crate::preview::load_fixture(std::path::Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/fixtures/session-preview.json"
            )))
            .expect("非空时间线夹具"),
        ));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    cx.run_until_parked();
    let (siblings, composer) = window
        .update(cx, |shell, window, cx| {
            shell
                .composer
                .update(cx, |composer, cx| composer.focus_editor(window, cx));
            (
                [
                    shell.titlebar.entity_id(),
                    shell.sidebar.entity_id(),
                    shell.statusbar.entity_id(),
                    shell.timeline.entity_id(),
                    shell.right_panel.entity_id(),
                ],
                shell.composer.entity_id(),
            )
        })
        .expect("完整工作台已挂载");
    // GPUI 切换到键盘输入模式时全窗刷新一次以更新焦点环，先稳定该帧。
    cx.simulate_keystrokes(*window, "end");
    cx.run_until_parked();
    let initial = siblings.map(soxu_ui::redraw::renders);
    let composer_initial = soxu_ui::redraw::renders(composer);
    assert!(initial.iter().all(|count| *count > 0));
    assert!(composer_initial > 0);

    for text in ["一", "轮", "文本"] {
        cx.simulate_input(*window, text);
        cx.run_until_parked();
        assert_eq!(siblings.map(soxu_ui::redraw::renders), initial);
    }
    assert!(soxu_ui::redraw::renders(composer) >= composer_initial + 3);
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(shell.composer.read(cx).draft_text(cx), "一轮文本")
        })
        .expect("输入舱可读");
}

#[gpui::test]
fn refresh_button_reports_offline_and_applies_online_snapshots(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    assert!(visual.debug_bounds("workbench-toasts").is_none());

    let click_refresh = |visual: &mut gpui::VisualTestContext| {
        let button = visual
            .debug_bounds("statusbar-refresh")
            .expect("状态栏刷新入口始终存在");
        visual.simulate_click(button.center(), gpui::Modifiers::none());
        visual.run_until_parked();
    };
    let (connection, mut request) = DaemonConnection::recording();
    let (feed, updates) = tokio::sync::mpsc::channel(4);
    window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            WorkbenchShell::pump_daemon_updates(updates, window, cx);
        })
        .expect("安装双向通道夹具");
    click_refresh(visual);
    assert!(
        visual.debug_bounds("workbench-toasts").is_some(),
        "无需推进时钟即显示"
    );
    assert!(request().is_none());
    window
        .update(cx, |shell, _, _| {
            let toast = shell.state.toasts.latest().expect("离线点击即时生成 Toast");
            assert_eq!(toast.title, "守护进程未连接");
        })
        .expect("离线提示");

    window
        .update(cx, |shell, _, cx| {
            shell.now_ms = ToastLevel::Warning.dwell_ms();
            shell.tick(cx);
        })
        .expect("到期后应卸载提示容器");
    visual.run_until_parked();
    assert!(visual.debug_bounds("workbench-toasts").is_none());

    feed.try_send(DaemonUpdate::Snapshot {
        snapshot: Arc::new(refresh_fixture("before")),
        status: DaemonStatus {
            state: ConnectionState::Online,
            latest_seq: Some(10),
            last_applied: Some(10),
            ..DaemonStatus::default()
        },
    })
    .expect("后台发送在线首屏");
    visual.run_until_parked();
    click_refresh(visual);
    assert!(visual.debug_bounds("sidebar-row:project:before").is_some());
    let outgoing = request().expect("按钮实际投递命令");
    assert_eq!(
        outgoing.operation,
        crate::daemon::WorkerRequest::ResyncSnapshot
    );
    assert!(request().is_none());
    assert!(visual.debug_bounds("workbench-toasts").is_none());
    feed.try_send(reconciled_response(outgoing, refresh_fixture("after"), 12))
        .expect("后台发送刷新回包");
    visual.run_until_parked();
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(shell.state.tabs.active_id(), Some("after"));
            assert_eq!(shell.composer.read(cx).active_session(), Some("after"));
            assert_eq!(
                shell.daemon.status.last_applied,
                Some(12),
                "投影跟随同步快照的游标"
            );
            let toast = shell.state.toasts.latest().expect("应用之后才显示成功");
            assert_eq!(
                (toast.level, toast.title.as_str()),
                (ToastLevel::Success, "已刷新工作台状态")
            );
        })
        .expect("回包进入真实结算路径");
    visual.run_until_parked();
    assert!(visual.debug_bounds("sidebar-row:project:before").is_none());
    assert!(visual.debug_bounds("sidebar-row:project:after").is_some());
    assert!(visual.debug_bounds("workbench-toasts").is_some());
}

pub(super) fn refresh_fixture(id: &str) -> StateSnapshot {
    StateSnapshot {
        projects: vec![soxu_protocol::ProjectSummary {
            project_id: id.into(),
            name: format!("测试项目 {id}"),
            display_path: "~/fixture".into(),
            root_path: "fixture".into(),
            is_git_repo: false,
            default_branch: None,
            aggregated_bucket: soxu_protocol::WorkspaceBucket::Done,
            workspace_count: 0,
        }],
        sessions: vec![soxu_protocol::SessionSummary {
            session_id: id.into(),
            target: soxu_protocol::SessionTarget::QuickChat { chat_id: id.into() },
            title: format!("测试会话 {id}"),
            agent_id: "pi".into(),
            model_id: String::new(),
            thinking: None,
            permission: Default::default(),
            lifecycle: TurnLifecycleState::Idle,
            bucket: soxu_protocol::WorkspaceBucket::Done,
            archived: false,
            native_session_id: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }],
        ..StateSnapshot::default()
    }
}

pub(super) fn workspace_fixture(
    project_id: &str,
    workspace_id: &str,
) -> soxu_protocol::WorkspaceSummary {
    soxu_protocol::WorkspaceSummary {
        workspace_id: workspace_id.into(),
        project_id: project_id.into(),
        project_name: project_id.into(),
        display_path: "~/fixture/workspace".into(),
        branch: "main".into(),
        isolation: soxu_protocol::WorkspaceIsolation::Local,
        agent_id: "pi".into(),
        model_id: String::new(),
        bucket: soxu_protocol::WorkspaceBucket::Done,
        summary: String::new(),
        diff_stat: String::new(),
        label: None,
        archived: false,
        needs_recovery: false,
        recovery_reason: None,
        updated_at: Utc::now(),
    }
}

fn reconciled_response(
    request: crate::daemon::RecordedRequest,
    snapshot: StateSnapshot,
    baseline: u64,
) -> DaemonUpdate {
    assert_eq!(
        request.operation,
        crate::daemon::WorkerRequest::ResyncSnapshot
    );
    DaemonUpdate::Response {
        request_id: request.request_id,
        outcome: RequestOutcome::SnapshotReconciled {
            snapshot_floor_seq: baseline,
            snapshot: Arc::new(snapshot),
            status: Box::new(DaemonStatus {
                state: ConnectionState::Online,
                latest_seq: Some(baseline),
                last_applied: Some(baseline),
                ..DaemonStatus::default()
            }),
        },
    }
}

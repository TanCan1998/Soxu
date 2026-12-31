//! Phase 2-B：输入舱 `#` 工作区符号检索接线、防抖与代次隔离回归。

use super::*;
use crate::daemon::{
    ConnectionState, DaemonConnection, DaemonStatus, DaemonUpdate, RecordedRequest, RequestOutcome,
    WorkerRequest,
};
use crate::preview::PreviewTimeline;
use crate::shell::WorkbenchShell;
use crate::timeline::model::TimelineSnapshot;
use gpui::{TestAppContext, VisualTestContext, WindowHandle};
use soxu_protocol::{
    DaemonFeature, DaemonFeatureSet, RpcCommand, RpcResultData, WorkspaceSymbolItem,
    WorkspaceSymbolKind, WorkspaceSymbolsResult,
};
use std::time::Duration;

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

fn online_with(features: &[DaemonFeature]) -> DaemonStatus {
    DaemonStatus {
        state: ConnectionState::Online,
        capabilities: Some(DaemonFeatureSet::from_features(features.to_vec())),
        ..Default::default()
    }
}

fn symbol_result(workspace: &str, name: &str, path: &str, line: u32) -> RpcResultData {
    RpcResultData::WorkspaceSymbols(WorkspaceSymbolsResult {
        workspace_id: workspace.into(),
        symbols: vec![WorkspaceSymbolItem {
            name: name.into(),
            kind: WorkspaceSymbolKind::Function,
            path: path.into(),
            line,
            container: None,
        }],
        limited: false,
    })
}

#[gpui::test]
fn symbol_search_debounces_and_isolates_stale_responses(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, _, cx| {
            shell.daemon.status = online_with(&[DaemonFeature::WorkspaceSymbols]);
            shell.state.active_workspace = Some("workbench".into());
            shell.sync_chrome(cx);
            shell.on_symbol_query(Some("old".into()), cx);
        })
        .expect("启动旧查询防抖");
    visual
        .background_executor
        .advance_clock(Duration::from_millis(100));
    visual.run_until_parked();
    assert!(next().is_none(), "防抖窗口内不得发包");

    handle
        .update(cx, |shell, _, cx| {
            shell.on_symbol_query(Some("new".into()), cx)
        })
        .expect("替换查询词");
    visual
        .background_executor
        .advance_clock(Duration::from_millis(250));
    visual.run_until_parked();
    let new_request = next().expect("防抖到期应只发最新查询");
    let new_id = new_request.request_id.clone();
    assert!(
        matches!(
            &new_request.operation,
            WorkerRequest::Rpc(command)
                if matches!(
                    command.as_ref(),
                    RpcCommand::ListWorkspaceSymbols(request)
                        if request.workspace_id == "workbench"
                            && request.query.as_deref() == Some("new")
                            && request.limit.is_some()
                )
        ),
        "必须发出真实 ListWorkspaceSymbols：{:?}",
        new_request.operation
    );
    assert!(next().is_none(), "旧查询被取消，不得额外发包");

    handle
        .update(cx, |shell, _, cx| {
            shell.on_symbol_query(Some("latest".into()), cx)
        })
        .expect("第三次查询");
    visual
        .background_executor
        .advance_clock(Duration::from_millis(250));
    visual.run_until_parked();
    let latest_request = next().expect("最新查询请求");
    assert!(matches!(
        &latest_request.operation,
        WorkerRequest::Rpc(command)
            if matches!(
                command.as_ref(),
                RpcCommand::ListWorkspaceSymbols(request)
                    if request.query.as_deref() == Some("latest")
            )
    ));

    handle
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: new_id,
                    outcome: RequestOutcome::Ok(Box::new(symbol_result(
                        "workbench",
                        "stale_symbol",
                        "src/stale.rs",
                        1,
                    ))),
                },
                window,
                cx,
            );
            assert!(
                shell
                    .composer
                    .read(cx)
                    .autocomplete_index()
                    .symbols
                    .is_empty(),
                "旧代次符号结果不得污染目录"
            );
            assert_eq!(
                shell.composer.read(cx).autocomplete_index().symbol_state,
                crate::composer::SymbolSearchState::Loading
            );
        })
        .expect("丢弃陈旧符号响应");

    handle
        .update(cx, |shell, window, cx| {
            for request_id in [
                new_request.request_id.clone(),
                latest_request.request_id.clone(),
            ] {
                let _ = request_id;
            }
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id: latest_request.request_id.clone(),
                    outcome: RequestOutcome::Ok(Box::new(symbol_result(
                        "workbench",
                        "render_timeline",
                        "crates/soxu-desktop/src/timeline/view/render.rs",
                        128,
                    ))),
                },
                window,
                cx,
            );
            let index = shell.composer.read(cx).autocomplete_index();
            assert_eq!(
                index.symbol_state,
                crate::composer::SymbolSearchState::Ready
            );
            let entries = index.symbols.entries();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0].name(), "render_timeline");
            assert_eq!(entries[0].line(), 128);
        })
        .expect("当前代次结果回填真实符号目录");
}

#[gpui::test]
fn symbol_search_gates_offline_capability_and_workspace(cx: &mut TestAppContext) {
    let (handle, mut next) = mount(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |shell, _, cx| {
            shell.on_symbol_query(Some("render".into()), cx);
            assert_eq!(
                shell.composer.read(cx).autocomplete_index().symbol_state,
                crate::composer::SymbolSearchState::Offline
            );
        })
        .expect("离线门控");
    visual
        .background_executor
        .advance_clock(Duration::from_millis(250));
    visual.run_until_parked();
    assert!(next().is_none(), "离线不得发符号检索");

    handle
        .update(cx, |shell, _, cx| {
            shell.daemon.status = online_with(&[DaemonFeature::WorkspaceDiff]);
            shell.state.active_workspace = Some("workbench".into());
            shell.sync_chrome(cx);
            shell.on_symbol_query(Some("render".into()), cx);
            assert_eq!(
                shell.composer.read(cx).autocomplete_index().symbol_state,
                crate::composer::SymbolSearchState::CapabilityMissing
            );
        })
        .expect("缺能力门控");
    visual
        .background_executor
        .advance_clock(Duration::from_millis(250));
    visual.run_until_parked();
    assert!(next().is_none(), "未声明 WorkspaceSymbols 不得发符号检索");

    handle
        .update(cx, |shell, _, cx| {
            shell.daemon.status = online_with(&[DaemonFeature::WorkspaceSymbols]);
            shell.state.active_workspace = None;
            shell.sync_chrome(cx);
            shell.on_symbol_query(Some("render".into()), cx);
            assert_eq!(
                shell.composer.read(cx).autocomplete_index().symbol_state,
                crate::composer::SymbolSearchState::WorkspaceMissing
            );
        })
        .expect("缺工作区门控");
    visual
        .background_executor
        .advance_clock(Duration::from_millis(250));
    visual.run_until_parked();
    assert!(next().is_none(), "未绑定工作区不得发符号检索");
}

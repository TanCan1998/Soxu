//! 提交输入从 GPUI 文本控件经过真实壳层发出预演。

use super::*;
use crate::daemon::{ConnectionState, DaemonConnection, WorkerRequest};
use crate::modals::CommitFile;
use crate::preview::PreviewTimeline;
use crate::timeline::model::TimelineSnapshot;
use gpui::{EntityInputHandler, TestAppContext};
use soxu_protocol::{CommitPreviewRequest, RpcCommand};

#[gpui::test]
fn typing_commit_summary_sends_preview_and_edit_discards_old_response(cx: &mut TestAppContext) {
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let handle = cx.open_window(
        gpui::size(px(1280.), px(720.)),
        super::super::WorkbenchShell::new,
    );
    let (connection, mut next) = DaemonConnection::recording();
    handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            shell.overlay_host.update(cx, |host, cx| {
                host.context.connected = true;
                host.layers.push(Layer::Modal(ModalKind::Commit, None));
                host.commit
                    .prepare("workbench", vec![CommitFile::new("src/lib.rs", 2, 1)]);
                assert!(!host.commit.can_preview());
                host.fields.commit_summary.update(cx, |field, cx| {
                    field.replace_text_in_range(None, "完善提交预演", window, cx);
                });
            });
        })
        .expect("输入真实提交简述");
    handle
        .update(cx, |shell, window, cx| {
            assert!(shell.overlay_host.read(cx).commit.can_preview());
            shell.preview_commit(window, cx);
        })
        .expect("生成预演");
    let outgoing = next().expect("预演已发出");
    assert_eq!(
        outgoing.operation,
        WorkerRequest::Rpc(Box::new(RpcCommand::PreviewStructuredCommit(
            CommitPreviewRequest {
                workspace_id: "workbench".into(),
                selected_paths: vec!["src/lib.rs".into()],
                message: "✨ feat: 完善提交预演".into(),
            },
        )))
    );
    handle
        .update(cx, |shell, window, cx| {
            let field = shell.overlay_host.read(cx).fields.commit_summary.clone();
            field.update(cx, |field, cx| {
                field.replace_text_in_range(None, "补充", window, cx)
            });
        })
        .expect("预演在途时继续编辑");
    handle
        .update(cx, |shell, _, cx| {
            let request = shell.requests.context_of(&outgoing.request_id).cloned();
            shell.overlay_host.update(cx, |host, cx| {
                assert!(host.commit.preview.is_idle());
                assert!(!host.apply_failure(
                    crate::ui::requests::PendingRequestKind::CommitPreview,
                    request.as_ref(),
                    "旧预演失败",
                    cx
                ));
                assert!(host.commit.preview.is_idle());
                assert!(host.commit_execute_request().is_none());
            });
        })
        .expect("旧请求失败不能覆盖已编辑的草稿");
}

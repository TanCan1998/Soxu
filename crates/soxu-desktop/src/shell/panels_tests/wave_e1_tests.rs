//! Wave E1（#359）渲染冒烟：产物页签、全宽审阅与真 Split 双栏。

use super::*;
use crate::daemon::RecordedRequest;
use crate::right_panel::diff::model::DiffViewMode;
use crate::right_panel::diff::parse::DiffSide;
use crate::right_panel::{
    ArtifactEntry, ArtifactReviewState, CheckpointListState, DiffBase, RightPanelCommand,
    RightPanelTab,
};
use crate::ui::requests::RequestContext;
use soxu_protocol::{
    CheckpointBaseline, CheckpointCoverageSummary, CheckpointDiffCompareResult,
    CheckpointDiffFileSummary, CheckpointId, CheckpointRecordSummary, CheckpointState,
    FixedDiffEndpoint, ListCheckpointsResult, SessionTarget, WorkspaceDiffBase,
    WorkspaceDiffEndpoint, WorkspaceDiffResult,
};

/// 产物页签能真实渲染（工具栏 + 只读边界说明），并且不影响其它页签数据。
#[gpui::test]
fn artifact_tab_renders_toolbar_and_empty_state(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();

    click(visual, "right-tab:1");
    window
        .update(cx, |shell, _, _| {
            assert_eq!(shell.state.right_panel.active, RightPanelTab::Artifact)
        })
        .expect("产物页签已激活");
    assert!(visual.debug_bounds("artifact-toolbar").is_some());
}

#[gpui::test]
fn artifact_copy_is_disabled_without_a_selection(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("原有内容".to_owned()));
    visual.run_until_parked();

    click(visual, "right-tab:1");
    assert!(
        visual
            .debug_bounds("artifact-copy-disabled-reason")
            .is_some()
    );
    click(visual, "artifact-copy");
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("原有内容"),
    );
}

const ARTIFACT_BODY: &str = "# 计划 A\n\n- 步骤一\n- 步骤二";

fn mount_filled_artifact(cx: &mut TestAppContext) -> VisualTestContext {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let mut visual = VisualTestContext::from_window(*window, cx);
    click(&mut visual, "right-tab:1");
    window
        .update(cx, |shell, _, cx| {
            shell
                .state
                .right_panel
                .artifact
                .set_entries(vec![ArtifactEntry {
                    id: "plan-1".to_owned(),
                    title: "计划 A".to_owned(),
                    kind: crate::right_panel::artifact::ArtifactKind::Plan,
                    body: ARTIFACT_BODY.to_owned(),
                    review: ArtifactReviewState::Pending,
                }]);
            assert_eq!(shell.state.right_panel.artifact.entries.len(), 1);
            cx.notify();
        })
        .expect("回填产物");
    // 面板在父帧里才收到 sync + notify，需要再醒一帧才能用新状态绘制。
    visual.run_until_parked();
    window
        .update(cx, |_, _, cx| cx.notify())
        .expect("唤醒第二帧");
    visual.run_until_parked();
    assert!(visual.debug_bounds("artifact-toolbar").is_some());
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(
                shell.right_panel.read(cx).snapshot().artifact.entries.len(),
                1,
                "视图副本必须已同步产物条目"
            );
        })
        .expect("视图同步断言");
    visual
}

/// 产物页签回填条目后渲染列表行与 Markdown 只读预览。
#[gpui::test]
fn artifact_rows_render_when_entries_exist(cx: &mut TestAppContext) {
    let mut visual = mount_filled_artifact(cx);
    let body = visual.debug_bounds("artifact-body");
    let row = visual.debug_bounds("artifact-row:0");
    assert!(
        body.is_some() && row.is_some(),
        "产物页签应渲染正文区与列表行：body={body:?} row={row:?}"
    );
}

#[gpui::test]
fn artifact_copy_writes_selected_markdown_to_clipboard(cx: &mut TestAppContext) {
    let mut visual = mount_filled_artifact(cx);
    assert!(
        visual
            .debug_bounds("artifact-copy-disabled-reason")
            .is_none()
    );
    click(&mut visual, "artifact-copy");
    assert_eq!(
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some(ARTIFACT_BODY),
    );
}

/// 全宽审阅：点击头部切换键后进入全宽，再次点击还原。
#[gpui::test]
fn review_full_width_toggle_changes_layout(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();

    click(visual, "review-full-width");
    window
        .update(cx, |shell, _, _| {
            assert!(
                shell.state.right_panel.review_full_width,
                "点击后进入全宽审阅"
            )
        })
        .expect("全宽审阅已开启");
    assert!(
        visual.debug_bounds("right-tab:0").is_some(),
        "全宽模式下页签头仍然可见"
    );

    click(visual, "review-full-width");
    window
        .update(cx, |shell, _, _| {
            assert!(!shell.state.right_panel.review_full_width);
        })
        .expect("全宽审阅已还原");
}

fn mount_split_patch(cx: &mut TestAppContext, patch: &str) -> gpui::WindowHandle<WorkbenchShell> {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    window
        .update(cx, |shell, _, cx| {
            shell.state.inspector.width = 700.0;
            let diff = &mut shell.state.right_panel.diff;
            diff.set_files(vec![DiffFile::new(
                GitPathChange {
                    path: "src/lib.rs".to_owned(),
                    previous_path: None,
                    kind: GitPathChangeKind::Modified,
                },
                1,
                1,
            )]);
            diff.set_patch(patch);
            diff.mode = DiffViewMode::Split;
            cx.notify();
        })
        .expect("双栏夹具");
    window
}

fn assert_annotation_target(
    window: gpui::WindowHandle<WorkbenchShell>,
    cx: &mut TestAppContext,
    index: usize,
    side: DiffSide,
    line: u32,
) {
    window
        .update(cx, |shell, _, _| {
            let target = shell
                .state
                .right_panel
                .diff
                .annotation_target
                .as_ref()
                .expect("已打开批注");
            assert_eq!(target.line_index, index);
            assert_eq!(target.key.side, side);
            assert_eq!(target.key.line, line);
            assert_eq!(target.key.path, "src/lib.rs");
        })
        .expect("读取批注目标");
}

#[gpui::test]
fn checkpoint_status_line_retries_through_panel_command(cx: &mut TestAppContext) {
    let window = mount_split_patch(cx, "@@ -1,1 +1,1 @@\n-old\n+new");
    let mut visual = VisualTestContext::from_window(*window, cx);
    window
        .update(cx, |shell, _, cx| {
            shell.state.right_panel.diff.checkpoint_load = CheckpointListState::Failed {
                summary: "读取失败".to_owned(),
                remediation: "重试一次".to_owned(),
            };
            cx.notify();
        })
        .expect("失败态夹具");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("checkpoint-retry").is_some(),
        "失败后必须有不迷路的入口"
    );
    click(&mut visual, "checkpoint-retry");
    window
        .update(cx, |shell, _, _| {
            assert!(
                matches!(
                    shell.state.right_panel.diff.checkpoint_load,
                    CheckpointListState::Unavailable { .. }
                        | CheckpointListState::Localized(_)
                        | CheckpointListState::Loading
                ),
                "重试经由面板命令真实重发了清单请求"
            );
        })
        .expect("重试已路由");
}

/// 1280 并排下全宽真的吃满可用工作区；Esc 还原宽度并把焦点还给右栏。
#[gpui::test]
fn review_full_width_widens_docked_panel_and_escape_restores(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let mut visual = VisualTestContext::from_window(*window, cx);
    visual.run_until_parked();
    let docked = visual.debug_bounds("right-panel").expect("并排右栏");
    click(&mut visual, "review-full-width");
    let full = visual.debug_bounds("right-panel").expect("全宽右栏");
    assert!(
        full.size.width > docked.size.width + px(100.0),
        "全宽审阅必须真的改变右栏边界：{} -> {}",
        docked.size.width,
        full.size.width
    );
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    let restored = visual.debug_bounds("right-panel").expect("还原后右栏");
    assert!((restored.size.width - docked.size.width).abs() < px(1.0));
    window
        .update(cx, |shell, window, cx| {
            assert!(!shell.state.right_panel.review_full_width);
            assert!(shell.diff_focus.is_focused(window));
            let _ = cx;
        })
        .expect("Esc 还原宽度并还焦");
}

/// 800x480 窄窗抽屉：全宽按钮禁用、宽度不变，并给出可见原因。
#[gpui::test]
fn review_full_width_is_disabled_in_narrow_drawer(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(800.0), px(480.0)), WorkbenchShell::new);
    let mut visual = VisualTestContext::from_window(*window, cx);
    visual.run_until_parked();
    visual.simulate_keystrokes("ctrl-j");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds("right-drawer").is_some(),
        "窄窗右栏应为抽屉"
    );
    assert!(
        visual.debug_bounds("review-full-width-hint").is_some(),
        "抽屉下必须给出禁用原因"
    );
    let before = visual.debug_bounds("right-panel").expect("抽屉右栏");
    click(&mut visual, "review-full-width");
    let after = visual.debug_bounds("right-panel").expect("点击后抽屉右栏");
    assert!((after.size.width - before.size.width).abs() < px(1.0));
    window
        .update(cx, |shell, _, _| {
            assert!(
                !shell.state.right_panel.review_full_width,
                "禁用态不得改状态"
            );
        })
        .expect("抽屉下点击不改状态");
}

/// 区段头通栏，左右侧保留独立的点击位置。
#[gpui::test]
fn split_mode_renders_rows(cx: &mut TestAppContext) {
    let long_line = "会被省略的代码 ".repeat(64);
    let window = mount_split_patch(
        cx,
        &format!("@@ -1,2 +1,2 @@\n-{long_line}\n+{long_line}\n keep"),
    );
    cx.update(|cx| {
        use soxu_ui::theme::typography::{self, TypographyConfig};
        let mut config = TypographyConfig::default().with_code_size_px(17.0);
        config.show_line_numbers = true;
        typography::set(config, cx);
    });
    let mut visual = VisualTestContext::from_window(*window, cx);
    visual.run_until_parked();
    let header = visual.debug_bounds("diff-split-row:0").expect("区段头");
    let pair = visual.debug_bounds("diff-split-row:1").expect("成对行");
    let left = visual.debug_bounds("diff-split-half:1:0").expect("旧侧");
    let right = visual.debug_bounds("diff-split-half:1:1").expect("新侧");
    let context = visual.debug_bounds("diff-split-row:2").expect("上下文行");
    assert_eq!(header.size.width, pair.size.width);
    for row in [header, pair, left, right, context] {
        assert_eq!(row.size.height, px(18.0));
    }
    assert_eq!(left.origin.y, right.origin.y);
    assert_eq!(context.origin.y - pair.origin.y, px(18.0));
    assert!(visual.debug_bounds("diff-split-half:0:0").is_none());
    assert!(visual.debug_bounds("diff-split-half:0:1").is_none());
    let old_gutter = visual
        .debug_bounds("diff-gutter:1:old")
        .expect("旧侧行号槽必须按 side 唯一渲染");
    let new_gutter = visual
        .debug_bounds("diff-gutter:1:new")
        .expect("新侧行号槽必须按 side 唯一渲染");
    let old_code = visual
        .debug_bounds("diff-code-text:1:old")
        .expect("旧侧代码文本必须按 side 唯一渲染");
    let new_code = visual
        .debug_bounds("diff-code-text:1:new")
        .expect("新侧代码文本必须按 side 唯一渲染");
    assert!(old_gutter.origin.x < new_gutter.origin.x);
    assert!(old_code.origin.x < new_code.origin.x);
    assert!(
        visual.debug_bounds("diff-horizontal-bar").is_some(),
        "双栏长行必须渲染共享横向滚动条"
    );
    window
        .update(cx, |shell, _, cx| {
            soxu_ui::scrollbar::HorizontalScrollable::scroll_to_x(
                &shell.state.right_panel.diff.h_scroll,
                px(96.0),
            );
            shell.right_panel.update(cx, |_, cx| cx.notify());
            cx.notify();
        })
        .expect("双栏横向滚动");
    for _ in 0..3 {
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    }
    let old_gutter_after = visual
        .debug_bounds("diff-gutter:1:old")
        .expect("滚动后旧侧行号槽仍可见");
    let new_gutter_after = visual
        .debug_bounds("diff-gutter:1:new")
        .expect("滚动后新侧行号槽仍可见");
    let old_code_after = visual
        .debug_bounds("diff-code-text:1:old")
        .expect("滚动后旧侧代码文本仍可测量");
    let new_code_after = visual
        .debug_bounds("diff-code-text:1:new")
        .expect("滚动后新侧代码文本仍可测量");
    assert_eq!(
        old_gutter_after.origin.x, old_gutter.origin.x,
        "旧侧行号槽滚动时保持粘性"
    );
    assert_eq!(
        new_gutter_after.origin.x, new_gutter.origin.x,
        "新侧行号槽滚动时保持粘性"
    );
    assert!(
        old_code_after.origin.x < old_code.origin.x,
        "旧侧代码文本随共享偏移左移"
    );
    assert!(
        new_code_after.origin.x < new_code.origin.x,
        "新侧代码文本随共享偏移左移"
    );
    let old_shift = (old_code.origin.x - old_code_after.origin.x).as_f32();
    let new_shift = (new_code.origin.x - new_code_after.origin.x).as_f32();
    assert!(
        (old_shift - new_shift).abs() <= 1.0,
        "双栏两侧必须同步平移：{old_shift} vs {new_shift}"
    );
}

#[gpui::test]
fn split_equal_pair_clicks_target_both_patch_sides(cx: &mut TestAppContext) {
    let window = mount_split_patch(cx, "@@ -10,2 +20,2 @@\n-old\n+new\n keep");
    let mut visual = VisualTestContext::from_window(*window, cx);
    visual.run_until_parked();
    click(&mut visual, "diff-split-half:1:0");
    assert_annotation_target(window, cx, 1, DiffSide::Old, 10);
    click(&mut visual, "diff-split-half:1:1");
    assert_annotation_target(window, cx, 2, DiffSide::New, 20);
    click(&mut visual, "diff-split-half:2:0");
    assert_annotation_target(window, cx, 3, DiffSide::Old, 11);
    click(&mut visual, "diff-split-half:2:1");
    assert_annotation_target(window, cx, 3, DiffSide::New, 21);
}

#[gpui::test]
fn split_uneven_pair_clicks_use_real_indices_and_ignore_gap(cx: &mut TestAppContext) {
    let window = mount_split_patch(cx, "@@ -10,2 +20,1 @@\n-old one\n-old two\n+new");
    let mut visual = VisualTestContext::from_window(*window, cx);
    visual.run_until_parked();
    click(&mut visual, "diff-split-half:1:0");
    assert_annotation_target(window, cx, 1, DiffSide::Old, 10);
    click(&mut visual, "diff-split-half:1:1");
    assert_annotation_target(window, cx, 3, DiffSide::New, 20);
    click(&mut visual, "diff-split-half:2:0");
    assert_annotation_target(window, cx, 2, DiffSide::Old, 11);
    click(&mut visual, "diff-split-half:2:1");
    assert_annotation_target(window, cx, 2, DiffSide::Old, 11);
}

fn open_split_annotation(
    cx: &mut TestAppContext,
) -> (
    gpui::WindowHandle<WorkbenchShell>,
    VisualTestContext,
    Entity<soxu_ui::text_input::TextField>,
) {
    use gpui::Focusable;
    let window = mount_split_patch(cx, "@@ -10,1 +20,1 @@\n-old\n+new");
    let mut visual = VisualTestContext::from_window(*window, cx);
    visual.run_until_parked();
    click(&mut visual, "diff-split-half:1:1");
    for _ in 0..2 {
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    }
    let field = window
        .update(cx, |shell, _, cx| {
            shell.right_panel.read(cx).annotation_field()
        })
        .expect("批注输入框");
    assert!(visual.update(|window, cx| field.read(cx).focus_handle(cx).is_focused(window)));
    (window, visual, field)
}

#[gpui::test]
fn annotation_enter_quotes_in_composer_and_badge_deletes_without_reopening(
    cx: &mut TestAppContext,
) {
    let (window, mut visual, _) = open_split_annotation(cx);
    visual.simulate_input("这里应补回归测试");
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    window
        .update(cx, |shell, _, cx| {
            assert_eq!(
                shell.composer.read(cx).draft_text(cx),
                "> src/lib.rs:20 (新)\n> 这里应补回归测试\n"
            );
            assert!(shell.state.right_panel.diff.annotation_target.is_none());
            assert_eq!(shell.state.right_panel.diff.annotations.len(), 1);
        })
        .expect("批注写入草稿");
    click(&mut visual, "annotation-badge:new:20");
    window
        .update(cx, |shell, _, _| {
            assert!(shell.state.right_panel.diff.annotations.is_empty());
            assert!(shell.state.right_panel.diff.annotation_target.is_none());
        })
        .expect("徽标只删除对应批注");
}

#[gpui::test]
fn annotation_ime_enter_and_escape_do_not_submit_or_close_draft(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;
    let (window, mut visual, field) = open_split_annotation(cx);
    field.update_in(&mut visual, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, "预编辑", None, window, cx);
    });
    visual.simulate_keystrokes("enter");
    assert!(field.read_with(&visual, |field, _| field.is_composing()));
    visual.simulate_keystrokes("escape");
    window
        .update(cx, |shell, _, cx| {
            assert!(shell.state.right_panel.diff.annotation_target.is_some());
            assert!(shell.state.right_panel.diff.annotations.is_empty());
            assert!(shell.composer.read(cx).draft_text(cx).is_empty());
            assert!(field.read(cx).is_empty());
        })
        .expect("Esc 仅结束输入法预编辑");
}

#[gpui::test]
fn annotation_escape_returns_focus_to_diff_panel(cx: &mut TestAppContext) {
    let (window, mut visual, _) = open_split_annotation(cx);
    visual.simulate_input("未确认的批注");
    visual.simulate_keystrokes("escape");
    visual.run_until_parked();
    window
        .update(cx, |shell, window, cx| {
            assert!(shell.state.right_panel.diff.annotation_target.is_none());
            assert!(shell.diff_focus.is_focused(window));
            assert!(shell.composer.read(cx).draft_text(cx).is_empty());
        })
        .expect("取消后还焦 Diff");
}

type ShellWindow = gpui::WindowHandle<WorkbenchShell>;

fn mount_checkpoint_shell(
    cx: &mut TestAppContext,
) -> (ShellWindow, impl FnMut() -> Option<RecordedRequest> + use<>) {
    let window = mount_split_patch(cx, "@@ -1 +1 @@\n-old\n+new");
    let (connection, next) = DaemonConnection::recording();
    let mut snapshot = terminal_tests::pty_workspace(true, true, "workspace-a");
    snapshot.sessions[0].session_id = "session-a".into();
    let mut second = snapshot.sessions[0].clone();
    second.session_id = "session-b".into();
    snapshot.sessions.push(second.clone());
    second.session_id = "session-c".into();
    second.target = SessionTarget::Workspace {
        workspace_id: "workspace-b".into(),
    };
    snapshot.sessions.push(second);
    snapshot
        .sessions
        .extend(tests::refresh_fixture("quick-chat").sessions);
    let mut other = snapshot.workspaces[0].clone();
    other.workspace_id = "workspace-b".into();
    snapshot.workspaces.push(other);
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Snapshot {
                    snapshot: Arc::new(snapshot),
                    status: DaemonStatus {
                        state: ConnectionState::Online,
                        capabilities: Some(DaemonFeatureSet::from_features([
                            DaemonFeature::WorkspaceDiff,
                        ])),
                        ..DaemonStatus::default()
                    },
                },
                window,
                cx,
            );
            shell.connection = Some(connection);
        })
        .expect("安装带两个工作区和三个工作区会话的记录型连接");
    (window, next)
}

fn activate_checkpoint_session(window: ShellWindow, cx: &mut TestAppContext, session: &str) {
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::ActivateSession(session.into()), window, cx);
        })
        .expect("经 Shell 切换活动会话");
}

fn select_checkpoint(window: ShellWindow, cx: &mut TestAppContext, checkpoint: &str) {
    window
        .update(cx, |shell, window, cx| {
            shell.apply_right_panel_command(
                RightPanelCommand::SelectDiffBase(DiffBase::Checkpoint(checkpoint.into())),
                None,
                window,
                cx,
            );
        })
        .expect("经基准选择命令发起检查点对比");
}

fn take_checkpoint_list(
    next: &mut impl FnMut() -> Option<RecordedRequest>,
    workspace: &str,
    session: &str,
) -> String {
    while let Some(request) = next() {
        if let WorkerRequest::Rpc(command) = request.operation
            && let RpcCommand::ListCheckpoints(args) = *command
        {
            assert_eq!(args.workspace_id, workspace);
            assert_eq!(args.session_id, session);
            return request.request_id;
        }
    }
    panic!("Shell 必须为 {workspace}/{session} 派发检查点清单")
}

fn take_checkpoint_compare(
    next: &mut impl FnMut() -> Option<RecordedRequest>,
    workspace: &str,
    session: &str,
    from: &str,
    to: &str,
) -> String {
    while let Some(request) = next() {
        if let WorkerRequest::Rpc(command) = request.operation
            && let RpcCommand::CompareCheckpoints(args) = *command
        {
            assert_eq!(args.workspace_id, workspace);
            assert_eq!(args.session_id, session);
            assert_eq!(args.from, checkpoint_baseline(from));
            assert_eq!(args.to, checkpoint_baseline(to));
            return request.request_id;
        }
    }
    panic!("Shell 必须派发 {workspace}/{session} 的 {from} 到 {to} 对比")
}

fn checkpoint_baseline(id: &str) -> CheckpointBaseline {
    CheckpointBaseline::Checkpoint {
        checkpoint_id: CheckpointId(id.into()),
    }
}

fn checkpoint_coverage() -> CheckpointCoverageSummary {
    CheckpointCoverageSummary {
        tracked_paths: 1,
        untracked_paths: 0,
        omitted_paths: 0,
        manifest_digest: None,
    }
}

fn listed_checkpoints(workspace: &str, session: &str, ids: &[&str]) -> RpcResultData {
    RpcResultData::CheckpointsListed(ListCheckpointsResult {
        workspace_id: workspace.into(),
        session_id: session.into(),
        checkpoints: ids
            .iter()
            .zip(1..)
            .map(|(id, turn_index)| CheckpointRecordSummary {
                workspace_id: workspace.into(),
                session_id: session.into(),
                checkpoint_id: CheckpointId((*id).into()),
                parent_oid: None,
                worktree_tree_oid: "a".repeat(40),
                commit_oid: "b".repeat(40),
                turn_index,
                changed_files: 1,
                coverage: checkpoint_coverage(),
                omissions: Vec::new(),
                state: CheckpointState::Complete,
                created_at: Utc::now(),
            })
            .collect(),
    })
}

fn compared_checkpoints(workspace: &str, session: &str, from: &str, to: &str) -> RpcResultData {
    let endpoint = |id| FixedDiffEndpoint {
        baseline: checkpoint_baseline(id),
        tree_oid: "a".repeat(40),
        commit_oid: Some("b".repeat(40)),
        coverage: checkpoint_coverage(),
        omissions: Vec::new(),
        state: CheckpointState::Complete,
    };
    RpcResultData::CheckpointsCompared(CheckpointDiffCompareResult {
        workspace_id: workspace.into(),
        session_id: session.into(),
        from: endpoint(from),
        to: endpoint(to),
        coverage: checkpoint_coverage(),
        omissions: Vec::new(),
        incomplete_reason: None,
        files: vec![CheckpointDiffFileSummary {
            change: GitPathChange {
                path: "src/lib.rs".into(),
                previous_path: None,
                kind: GitPathChangeKind::Modified,
            },
            binary: false,
            added_lines: Some(3),
            deleted_lines: Some(2),
            hunks: Vec::new(),
        }],
    })
}

fn checkpoint_response(
    window: ShellWindow,
    cx: &mut TestAppContext,
    request_id: String,
    result: Option<RpcResultData>,
) {
    let outcome = match result {
        Some(result) => RequestOutcome::Ok(Box::new(result)),
        None => RequestOutcome::Transport(Box::new(crate::daemon::transport_error(
            "检查点连接断开",
            "请重试",
        ))),
    };
    window
        .update(cx, |shell, window, cx| {
            shell.apply_daemon_update(
                DaemonUpdate::Response {
                    request_id,
                    outcome,
                },
                window,
                cx,
            );
        })
        .expect("结果经真实请求表回填 Shell");
}

fn prime_checkpoints(
    window: ShellWindow,
    cx: &mut TestAppContext,
    next: &mut impl FnMut() -> Option<RecordedRequest>,
) {
    activate_checkpoint_session(window, cx, "session-a");
    let list = take_checkpoint_list(next, "workspace-a", "session-a");
    checkpoint_response(
        window,
        cx,
        list,
        Some(listed_checkpoints(
            "workspace-a",
            "session-a",
            &["cp-1", "cp-2"],
        )),
    );
    window
        .update(cx, |shell, _, _| {
            assert_eq!(
                shell.state.right_panel.diff.checkpoint_load,
                CheckpointListState::Ready
            );
            assert_eq!(shell.state.right_panel.diff.checkpoints.len(), 2);
        })
        .expect("当前作用域的合法清单可用");
}

fn assert_checkpoint_scope_switch(cx: &mut TestAppContext, workspace: &str, session: &str) {
    let (window, mut next) = mount_checkpoint_shell(cx);
    prime_checkpoints(window, cx, &mut next);
    select_checkpoint(window, cx, "cp-1");
    let old_compare =
        take_checkpoint_compare(&mut next, "workspace-a", "session-a", "cp-1", "cp-2");
    select_checkpoint(window, cx, "cp-1");
    let failed_compare =
        take_checkpoint_compare(&mut next, "workspace-a", "session-a", "cp-1", "cp-2");
    window
        .update(cx, |shell, _, cx| {
            shell.request_checkpoints(cx);
            shell.request_checkpoints(cx);
        })
        .expect("旧作用域保留两个清单请求用于乱序回填");
    let failed_list = take_checkpoint_list(&mut next, "workspace-a", "session-a");
    let old_list = take_checkpoint_list(&mut next, "workspace-a", "session-a");

    activate_checkpoint_session(window, cx, session);
    // 基准重置和列表补取可能由相邻两帧完成。
    window
        .update(cx, |shell, _, cx| shell.ensure_inspector_data(cx))
        .expect("刷新右栏");
    let new_list = take_checkpoint_list(&mut next, workspace, session);
    checkpoint_response(
        window,
        cx,
        old_list,
        Some(listed_checkpoints("workspace-a", "session-a", &["old"])),
    );
    checkpoint_response(
        window,
        cx,
        old_compare,
        Some(compared_checkpoints(
            "workspace-a",
            "session-a",
            "cp-1",
            "cp-2",
        )),
    );
    checkpoint_response(window, cx, failed_list, None);
    checkpoint_response(window, cx, failed_compare, None);
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert_eq!(diff.base, DiffBase::Uncommitted);
            assert_eq!(diff.checkpoint_load, CheckpointListState::Loading);
            assert!(diff.checkpoints.is_empty());
            assert_eq!(diff.checkpoint_token.as_deref(), Some(new_list.as_str()));
            assert!(diff.compare_request.is_none());
            assert!(
                !diff.compare.loading && diff.compare.error.is_none() && diff.compare.files == 0
            );
        })
        .expect("迟到成功与失败均不影响新会话");

    checkpoint_response(
        window,
        cx,
        new_list,
        Some(listed_checkpoints(workspace, session, &["cp-3", "cp-4"])),
    );
    select_checkpoint(window, cx, "cp-3");
    let new_compare = take_checkpoint_compare(&mut next, workspace, session, "cp-3", "cp-4");
    checkpoint_response(
        window,
        cx,
        new_compare,
        Some(compared_checkpoints(workspace, session, "cp-3", "cp-4")),
    );
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert_eq!(diff.checkpoints[0].id, "cp-3");
            assert_eq!(
                (diff.compare.files, diff.compare.added, diff.compare.deleted),
                (1, 3, 2)
            );
        })
        .expect("新会话可回填清单与对比");
    activate_checkpoint_session(window, cx, "quick-chat");
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert_eq!(diff.base, DiffBase::Uncommitted);
            assert_eq!(diff.checkpoint_load, CheckpointListState::Idle);
            assert!(diff.checkpoint_scope.is_none() && diff.checkpoint_token.is_none());
            assert!(diff.checkpoints.is_empty() && diff.compare_request.is_none());
        })
        .expect("快速对话未绑定工作区会话，检查点完全失效");
}

#[gpui::test]
fn checkpoints_drop_late_same_workspace_session_responses_and_reload(cx: &mut TestAppContext) {
    assert_checkpoint_scope_switch(cx, "workspace-a", "session-b");
}

#[gpui::test]
fn checkpoints_drop_late_cross_workspace_responses_and_reload(cx: &mut TestAppContext) {
    assert_checkpoint_scope_switch(cx, "workspace-b", "session-c");
}

#[gpui::test]
fn checkpoints_reject_wrong_payloads_and_ignore_compares_after_base_changes(
    cx: &mut TestAppContext,
) {
    let (window, mut next) = mount_checkpoint_shell(cx);
    activate_checkpoint_session(window, cx, "session-a");
    let wrong_list = take_checkpoint_list(&mut next, "workspace-a", "session-a");
    checkpoint_response(
        window,
        cx,
        wrong_list,
        Some(listed_checkpoints("workspace-a", "session-b", &["wrong"])),
    );
    window
        .update(cx, |shell, _, cx| {
            assert!(matches!(
                shell.state.right_panel.diff.checkpoint_load,
                CheckpointListState::Failed { .. } | CheckpointListState::Localized(_)
            ));
            assert!(shell.state.right_panel.diff.checkpoints.is_empty());
            shell.request_checkpoints(cx);
        })
        .expect("拒绝身份不符的清单并允许重拉");
    let list = take_checkpoint_list(&mut next, "workspace-a", "session-a");
    checkpoint_response(
        window,
        cx,
        list,
        Some(listed_checkpoints(
            "workspace-a",
            "session-a",
            &["cp-1", "cp-2"],
        )),
    );

    select_checkpoint(window, cx, "cp-1");
    let first = take_checkpoint_compare(&mut next, "workspace-a", "session-a", "cp-1", "cp-2");
    select_checkpoint(window, cx, "cp-2");
    let second = take_checkpoint_compare(&mut next, "workspace-a", "session-a", "cp-2", "cp-1");
    checkpoint_response(
        window,
        cx,
        first,
        Some(compared_checkpoints(
            "workspace-a",
            "session-a",
            "cp-1",
            "cp-2",
        )),
    );
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert!(diff.compare.loading);
            assert_eq!(diff.compare.token.as_deref(), Some(second.as_str()));
            assert_eq!(diff.compare.files, 0);
        })
        .expect("旧对比不能结束新对比");
    checkpoint_response(
        window,
        cx,
        second,
        Some(compared_checkpoints(
            "workspace-a",
            "session-a",
            "cp-1",
            "cp-2",
        )),
    );
    window
        .update(cx, |shell, _, _| {
            let compare = &shell.state.right_panel.diff.compare;
            assert!(!compare.loading && compare.error.is_some());
            assert_eq!(compare.files, 0);
        })
        .expect("返回端点顺序错误不写入摘要");

    select_checkpoint(window, cx, "cp-2");
    let before_reveal =
        take_checkpoint_compare(&mut next, "workspace-a", "session-a", "cp-2", "cp-1");
    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(
                WorkbenchAction::RevealCheckpointDiff {
                    checkpoint_id: "cp-3".into(),
                },
                window,
                cx,
            );
        })
        .expect("真实时间线动作切换基准");
    checkpoint_response(
        window,
        cx,
        before_reveal,
        Some(compared_checkpoints(
            "workspace-a",
            "session-a",
            "cp-2",
            "cp-1",
        )),
    );
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert_eq!(diff.base, DiffBase::Checkpoint("cp-3".into()));
            assert!(diff.compare_request.is_none());
            assert!(
                !diff.compare.loading && diff.compare.error.is_none() && diff.compare.files == 0
            );
            assert!(diff.parsed.lines.is_empty() && diff.annotation_target.is_none());
        })
        .expect("时间线切基准已作废旧对比和补丁");
}

#[gpui::test]
fn checkpoint_compare_sync_send_failures_retry_original_endpoints_from_status_and_menu(
    cx: &mut TestAppContext,
) {
    let (window, mut next) = mount_checkpoint_shell(cx);
    prime_checkpoints(window, cx, &mut next);
    let mut visual = VisualTestContext::from_window(*window, cx);
    for queue_closed in [false, true] {
        let connection = window
            .update(cx, |shell, _, _| {
                let connection = shell.connection.take();
                if queue_closed {
                    let (closed, receiver) = DaemonConnection::recording();
                    drop(receiver);
                    shell.connection = Some(closed);
                }
                connection
            })
            .expect("模拟无连接及命令队列关闭");
        select_checkpoint(window, cx, "cp-1");
        window
            .update(cx, |shell, _, cx| {
                let diff = &shell.state.right_panel.diff;
                assert!(!diff.compare.loading && diff.compare.error.is_some());
                assert!(diff.compare.token.is_none());
                assert_eq!(
                    diff.compare_request.as_ref(),
                    Some(&("cp-1".into(), "cp-2".into()))
                );
                shell.connection = connection;
                cx.notify();
            })
            .expect("发送失败保留原端点且可重试");
        visual.run_until_parked();
        if queue_closed {
            click(&mut visual, "diff-base-group");
            visual.simulate_keystrokes("end");
            visual.run_until_parked();
            visual.simulate_keystrokes("enter");
            visual.run_until_parked();
        } else {
            click(&mut visual, "checkpoint-retry");
        }
        let retried =
            take_checkpoint_compare(&mut next, "workspace-a", "session-a", "cp-1", "cp-2");
        checkpoint_response(
            window,
            cx,
            retried,
            Some(compared_checkpoints(
                "workspace-a",
                "session-a",
                "cp-1",
                "cp-2",
            )),
        );
        window
            .update(cx, |shell, _, _| {
                let compare = &shell.state.right_panel.diff.compare;
                assert!(!compare.loading && compare.error.is_none());
                assert_eq!((compare.files, compare.added, compare.deleted), (1, 3, 2));
            })
            .expect("重发的对比正常结束");
    }
}

fn wire_diff_base(base: &DiffBase) -> WorkspaceDiffBase {
    match base {
        DiffBase::Uncommitted => WorkspaceDiffBase::Uncommitted,
        DiffBase::BaseRef(reference) => WorkspaceDiffBase::BaseRef {
            reference: reference.clone(),
        },
        DiffBase::Checkpoint(id) => WorkspaceDiffBase::Checkpoint {
            checkpoint_id: CheckpointId(id.clone()),
        },
    }
}

fn workspace_diff_result(
    workspace: &str,
    session: &str,
    base: &DiffBase,
    file_path: &str,
) -> WorkspaceDiffResult {
    let endpoint = || WorkspaceDiffEndpoint {
        baseline: None,
        tree_oid: None,
        commit_oid: None,
        coverage: None,
        omissions: Vec::new(),
        state: CheckpointState::Complete,
        untracked_paths: 0,
    };
    WorkspaceDiffResult {
        workspace_id: workspace.into(),
        session_id: session.into(),
        base: wire_diff_base(base),
        from: endpoint(),
        to: endpoint(),
        coverage: checkpoint_coverage(),
        omissions: Vec::new(),
        incomplete_reason: None,
        files: vec![CheckpointDiffFileSummary {
            change: soxu_protocol::GitPathChange {
                kind: soxu_protocol::GitPathChangeKind::Modified,
                path: file_path.into(),
                previous_path: None,
            },
            binary: false,
            added_lines: Some(2),
            deleted_lines: Some(1),
            hunks: Vec::new(),
        }],
    }
}

fn take_workspace_diff(
    next: &mut impl FnMut() -> Option<RecordedRequest>,
    base: &DiffBase,
) -> String {
    let expected = wire_diff_base(base);
    while let Some(request) = next() {
        if let WorkerRequest::Rpc(command) = request.operation
            && let RpcCommand::GetWorkspaceDiff(args) = *command
            && args.base == expected
        {
            assert_eq!(args.workspace_id, "workspace-a");
            assert_eq!(args.session_id, "session-a");
            return request.request_id;
        }
    }
    panic!("Shell 必须为基准 {base:?} 派发 GetWorkspaceDiff");
}

fn select_diff_base(window: ShellWindow, cx: &mut TestAppContext, base: DiffBase) {
    window
        .update(cx, |shell, window, cx| {
            shell.apply_right_panel_command(
                RightPanelCommand::SelectDiffBase(base),
                None,
                window,
                cx,
            );
        })
        .expect("经基准选择命令切换 Diff 基准");
}

#[gpui::test]
fn diff_base_selector_switches_between_uncommitted_base_ref_and_checkpoints(
    cx: &mut TestAppContext,
) {
    let (window, mut next) = mount_checkpoint_shell(cx);
    prime_checkpoints(window, cx, &mut next);
    for (base, file) in [
        (DiffBase::Uncommitted, "src/uncommitted.rs"),
        (DiffBase::BaseRef("origin/main".into()), "src/base.rs"),
        (DiffBase::Checkpoint("cp-1".into()), "src/checkpoint.rs"),
    ] {
        select_diff_base(window, cx, base.clone());
        let request = take_workspace_diff(&mut next, &base);
        checkpoint_response(
            window,
            cx,
            request,
            Some(soxu_protocol::RpcResultData::WorkspaceDiff(
                workspace_diff_result("workspace-a", "session-a", &base, file),
            )),
        );
        window
            .update(cx, |shell, _, _| {
                let diff = &shell.state.right_panel.diff;
                assert_eq!(diff.base, base);
                assert_eq!(diff.load, DiffLoadState::Ready);
                assert_eq!(diff.files.len(), 1);
                assert_eq!(diff.files[0].path(), file);
                assert!(
                    diff.base_candidates().contains(&base),
                    "当前基准必须保持在下拉候选中"
                );
            })
            .expect("基准切换后回填对应 Diff 结果");
    }
}

#[gpui::test]
fn diff_list_discards_response_from_previous_connection_generation(cx: &mut TestAppContext) {
    let (window, mut next) = mount_checkpoint_shell(cx);
    activate_checkpoint_session(window, cx, "session-a");
    let base = DiffBase::BaseRef("origin/main".into());
    select_diff_base(window, cx, base.clone());
    let stale_request = take_workspace_diff(&mut next, &base);
    window
        .update(cx, |shell, _, cx| {
            let context = shell
                .requests
                .context_of(&stale_request)
                .expect("列表请求带上下文")
                .clone();
            let RequestContext::DiffList { generation, .. } = context else {
                panic!("应登记 DiffList 上下文");
            };
            assert_eq!(
                generation,
                shell.overlay_host.read(cx).connection_generation()
            );
            shell
                .overlay_host
                .update(cx, |host, cx| host.begin_connection(cx));
        })
        .expect("前置连接代次");
    select_diff_base(window, cx, base.clone());
    let fresh_request = take_workspace_diff(&mut next, &base);
    checkpoint_response(
        window,
        cx,
        stale_request,
        Some(soxu_protocol::RpcResultData::WorkspaceDiff(
            workspace_diff_result("workspace-a", "session-a", &base, "src/stale.rs"),
        )),
    );
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert_eq!(diff.load, DiffLoadState::Loading);
            assert!(diff.files.is_empty(), "旧代次响应不得覆盖当前加载态");
        })
        .expect("旧代次结果被丢弃");
    checkpoint_response(
        window,
        cx,
        fresh_request,
        Some(soxu_protocol::RpcResultData::WorkspaceDiff(
            workspace_diff_result("workspace-a", "session-a", &base, "src/fresh.rs"),
        )),
    );
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert_eq!(diff.load, DiffLoadState::Ready);
            assert_eq!(diff.files.len(), 1);
            assert_eq!(diff.files[0].path(), "src/fresh.rs");
        })
        .expect("当前代次结果正常回填");
}

#[gpui::test]
fn empty_checkpoint_candidates_keep_base_selector_localized_and_usable(cx: &mut TestAppContext) {
    let (window, mut next) = mount_checkpoint_shell(cx);
    activate_checkpoint_session(window, cx, "session-a");
    let list = take_checkpoint_list(&mut next, "workspace-a", "session-a");
    checkpoint_response(
        window,
        cx,
        list,
        Some(listed_checkpoints("workspace-a", "session-a", &[])),
    );
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert_eq!(diff.checkpoint_load, CheckpointListState::Ready);
            assert!(diff.checkpoints.is_empty());
            let candidates = diff.base_candidates();
            assert_eq!(
                candidates,
                vec![DiffBase::Uncommitted, DiffBase::default_base_ref()]
            );
            assert_eq!(
                crate::i18n::tr("diff.checkpoint_empty_state"),
                "当前会话还没有检查点，可改用未提交改动或基准分支对比"
            );
        })
        .expect("空检查点列表保留基础基准并加载本地化空态文案");
    let base = DiffBase::Uncommitted;
    select_diff_base(window, cx, base.clone());
    let request = take_workspace_diff(&mut next, &base);
    assert!(!request.is_empty());
}

#[gpui::test]
fn diff_list_aba_late_failure_cannot_settle_current_token(cx: &mut TestAppContext) {
    let (window, mut next) = mount_checkpoint_shell(cx);
    prime_checkpoints(window, cx, &mut next);
    let a = DiffBase::BaseRef("origin/main".into());
    let b = DiffBase::Uncommitted;
    select_diff_base(window, cx, a.clone());
    let old_a = take_workspace_diff(&mut next, &a);
    select_diff_base(window, cx, b.clone());
    let _ = take_workspace_diff(&mut next, &b);
    select_diff_base(window, cx, a.clone());
    let new_a = take_workspace_diff(&mut next, &a);
    checkpoint_response(window, cx, old_a, None);
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert_eq!(diff.load, DiffLoadState::Loading);
            assert_eq!(
                diff.list_token
                    .as_ref()
                    .map(|token| token.request_id.as_str()),
                Some(new_a.as_str())
            );
        })
        .expect("旧 A 失败不得清除新 A 令牌");
    checkpoint_response(
        window,
        cx,
        new_a,
        Some(RpcResultData::WorkspaceDiff(workspace_diff_result(
            "workspace-a",
            "session-a",
            &a,
            "src/new.rs",
        ))),
    );
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert_eq!(diff.load, DiffLoadState::Ready);
            assert_eq!(diff.files[0].path(), "src/new.rs");
            assert!(diff.list_token.is_none());
        })
        .expect("新 A 正常完成");
}

#[gpui::test]
fn checkpoint_requests_discard_both_old_connection_outcomes(cx: &mut TestAppContext) {
    let (window, mut next) = mount_checkpoint_shell(cx);
    prime_checkpoints(window, cx, &mut next);
    select_checkpoint(window, cx, "cp-1");
    let old_compare =
        take_checkpoint_compare(&mut next, "workspace-a", "session-a", "cp-1", "cp-2");
    select_checkpoint(window, cx, "cp-1");
    let failed_compare =
        take_checkpoint_compare(&mut next, "workspace-a", "session-a", "cp-1", "cp-2");
    window
        .update(cx, |shell, _, cx| {
            shell.request_checkpoints(cx);
            shell.request_checkpoints(cx);
        })
        .expect("发出两笔旧清单");
    let old_list = take_checkpoint_list(&mut next, "workspace-a", "session-a");
    let failed_list = take_checkpoint_list(&mut next, "workspace-a", "session-a");
    window
        .update(cx, |shell, window, cx| {
            let snapshot = shell.daemon.projection.snapshot().expect("原快照").clone();
            let status = shell.daemon.status.clone();
            shell.apply_daemon_update(DaemonUpdate::Snapshot { snapshot, status }, window, cx);
            assert!(shell.state.right_panel.diff.compare.token.is_none());
            assert!(shell.state.right_panel.diff.checkpoints.is_empty());
            shell.ensure_inspector_data(cx);
        })
        .expect("同工作区重连");
    let fresh_list = take_checkpoint_list(&mut next, "workspace-a", "session-a");
    checkpoint_response(
        window,
        cx,
        old_list,
        Some(listed_checkpoints("workspace-a", "session-a", &["old"])),
    );
    checkpoint_response(window, cx, failed_list, None);
    window
        .update(cx, |shell, _, _| {
            let diff = &shell.state.right_panel.diff;
            assert_eq!(diff.checkpoint_token.as_deref(), Some(fresh_list.as_str()));
            assert_eq!(diff.checkpoint_load, CheckpointListState::Loading);
        })
        .expect("旧清单成功与失败均隔离");
    checkpoint_response(
        window,
        cx,
        fresh_list,
        Some(listed_checkpoints(
            "workspace-a",
            "session-a",
            &["cp-1", "cp-2"],
        )),
    );
    select_checkpoint(window, cx, "cp-1");
    let fresh_compare =
        take_checkpoint_compare(&mut next, "workspace-a", "session-a", "cp-1", "cp-2");
    checkpoint_response(
        window,
        cx,
        old_compare,
        Some(compared_checkpoints(
            "workspace-a",
            "session-a",
            "cp-1",
            "cp-2",
        )),
    );
    checkpoint_response(window, cx, failed_compare, None);
    window
        .update(cx, |shell, _, _| {
            let compare = &shell.state.right_panel.diff.compare;
            assert!(compare.loading && compare.error.is_none());
            assert_eq!(compare.token.as_deref(), Some(fresh_compare.as_str()));
        })
        .expect("旧对比成功与失败均隔离");
    checkpoint_response(
        window,
        cx,
        fresh_compare,
        Some(compared_checkpoints(
            "workspace-a",
            "session-a",
            "cp-1",
            "cp-2",
        )),
    );
    window
        .update(cx, |shell, _, _| {
            assert_eq!(shell.state.right_panel.diff.compare.files, 1)
        })
        .expect("新连接对比正常完成");
}

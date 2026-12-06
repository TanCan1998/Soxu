//! Wave E1（#359）渲染冒烟：产物页签、全宽审阅与真 Split 双栏。

use super::*;
use crate::right_panel::diff::model::DiffViewMode;
use crate::right_panel::diff::parse::DiffSide;
use crate::right_panel::{ArtifactEntry, ArtifactReviewState, RightPanelTab};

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
    use crate::right_panel::CheckpointListState;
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
                    CheckpointListState::Unavailable { .. } | CheckpointListState::Loading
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
    let window = mount_split_patch(cx, "@@ -1,1 +1,1 @@\n-old\n+new");
    let mut visual = VisualTestContext::from_window(*window, cx);
    visual.run_until_parked();
    let header = visual.debug_bounds("diff-split-row:0").expect("区段头");
    let pair = visual.debug_bounds("diff-split-row:1").expect("成对行");
    assert_eq!(header.size.width, pair.size.width);
    assert!(visual.debug_bounds("diff-split-half:0:0").is_none());
    assert!(visual.debug_bounds("diff-split-half:0:1").is_none());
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

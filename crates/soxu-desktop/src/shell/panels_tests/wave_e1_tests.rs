//! Wave E1（#359）渲染冒烟：产物页签、全宽审阅与真 Split 双栏。

use super::*;
use crate::right_panel::diff::model::DiffViewMode;
use crate::right_panel::diff::parse::PatchState;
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

/// 双栏：宽面板下切到 Split 后补丁区仍能渲染（等高虚拟化行）。
#[gpui::test]
fn split_mode_renders_rows(cx: &mut TestAppContext) {
    init(cx, TimelineSnapshot::default());
    let window = cx.open_window(size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    window
        .update(cx, |shell, _, cx| {
            // 默认右栏 380px < 480px 会强制单栏：先拉宽到 700px 再切 Split。
            shell.state.inspector.width = 700.0;
            let diff = &mut shell.state.right_panel.diff;
            diff.load = DiffLoadState::Ready;
            diff.set_files(vec![DiffFile::new(
                GitPathChange {
                    path: "src/lib.rs".to_owned(),
                    previous_path: None,
                    kind: GitPathChangeKind::Modified,
                },
                1,
                1,
            )]);
            diff.set_patch("@@ -1,1 +1,1 @@\n-old\n+new");
            diff.patch = PatchState::Ready;
            diff.mode = DiffViewMode::Split;
            cx.notify();
        })
        .expect("双栏夹具");
    visual.run_until_parked();
    assert!(visual.debug_bounds("diff-split-row:0").is_some());
    assert!(visual.debug_bounds("diff-split-row:1").is_some());
}

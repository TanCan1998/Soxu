//! 偏好切换的局部重绘验收（WAVE-B-DECISION-2）。
//!
//! 口径：`reduce_motion` / `ui_font_size` 值真正改变的那一帧允许随引擎刷新一次；
//! 之后的一切常规帧、幂等回填、切语言与侧栏宽度调整，都不得连带重绘未变更的
//! 兄弟 `.cached()` 视图。

use gpui::{TestAppContext, px};
use soxu_protocol::SoxuPreferences;

use super::WorkbenchShell;
use crate::preview::PreviewTimeline;
use crate::timeline::model::TimelineSnapshot;

fn open_shell(cx: &mut TestAppContext) -> gpui::WindowHandle<WorkbenchShell> {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    cx.run_until_parked();
    window
}

fn sibling_counts(
    window: &gpui::WindowHandle<WorkbenchShell>,
    cx: &mut TestAppContext,
) -> [usize; 5] {
    window
        .update(cx, |shell, _, _| {
            [
                shell.titlebar.entity_id(),
                shell.sidebar.entity_id(),
                shell.statusbar.entity_id(),
                shell.timeline.entity_id(),
                shell.right_panel.entity_id(),
            ]
        })
        .expect("工作台已挂载")
        .map(soxu_ui::redraw::renders)
}

#[gpui::test]
fn idempotent_preference_sync_does_not_repaint_siblings(cx: &mut TestAppContext) {
    let window = open_shell(cx);
    // 首次应用偏好属于「值变化帧」，按 WAVE-B-DECISION-2 允许刷新一次。
    window
        .update(cx, |shell, window, cx| {
            let current = shell.preferences.current().clone();
            shell.sync_preferences(current, window, cx);
        })
        .expect("首次应用偏好");
    cx.run_until_parked();
    let before = sibling_counts(&window, cx);
    window
        .update(cx, |shell, window, cx| {
            let current = shell.preferences.current().clone();
            shell.sync_preferences(current.clone(), window, cx);
            shell.sync_preferences(current, window, cx);
        })
        .expect("幂等偏好回填");
    cx.run_until_parked();
    assert_eq!(
        sibling_counts(&window, cx),
        before,
        "同一偏好重复回填不得重绘兄弟缓存视图"
    );
}

#[gpui::test]
fn motion_and_font_change_repaints_only_the_change_frame(cx: &mut TestAppContext) {
    let window = open_shell(cx);
    let before = sibling_counts(&window, cx);
    let changed = SoxuPreferences {
        reduce_motion: true,
        ui_font_size: 16,
        ..SoxuPreferences::default()
    };
    window
        .update(cx, |shell, window, cx| {
            shell.sync_preferences(changed.clone(), window, cx);
        })
        .expect("真实变更一帧");
    cx.run_until_parked();
    let after_change = sibling_counts(&window, cx);
    assert!(
        after_change
            .iter()
            .zip(before.iter())
            .any(|(now, was)| now > was),
        "值真正改变的帧允许刷新一次"
    );

    window
        .update(cx, |shell, window, cx| {
            shell.sync_preferences(changed, window, cx);
        })
        .expect("后续幂等帧");
    cx.run_until_parked();
    assert_eq!(
        sibling_counts(&window, cx),
        after_change,
        "切换完成后的常规帧不得再次连带重绘"
    );
}

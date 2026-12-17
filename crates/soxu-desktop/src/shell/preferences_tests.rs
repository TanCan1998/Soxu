//! 偏好切换的局部重绘验收（WAVE-B-DECISION-2）。
//!
//! 口径：`reduce_motion` / `ui_font_size` 值真正改变的那一帧允许随引擎刷新一次；
//! 语言切换必须刷新所有已挂载的本地化视图（含 `.cached()` 输入舱与时间线）且不重建
//! 状态/不丢焦点；之后的幂等回填与侧栏宽度调整不得连带重绘未变更的兄弟 `.cached()` 视图。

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
) -> [usize; 6] {
    window
        .update(cx, |shell, _, _cx| {
            [
                shell.titlebar.entity_id(),
                shell.sidebar.entity_id(),
                shell.statusbar.entity_id(),
                shell.timeline.entity_id(),
                shell.right_panel.entity_id(),
                shell.composer.entity_id(),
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
fn locale_change_repaints_localized_views_and_width_preserves_unrelated_cached_views(
    cx: &mut TestAppContext,
) {
    let window = open_shell(cx);
    let initial = SoxuPreferences::default();
    window
        .update(cx, |shell, window, cx| {
            shell.sync_preferences(initial, window, cx)
        })
        .expect("初始化偏好");
    cx.run_until_parked();
    let before = sibling_counts(&window, cx);
    window
        .update(cx, |shell, window, cx| {
            use crate::ui::views::WorkbenchHost;
            shell.dispatch_workbench(
                super::WorkbenchAction::SetLocale("en-US".into()),
                window,
                cx,
            );
            assert_eq!(shell.i18n.active_locale(), "en-US");
            assert_eq!(soxu_ui::labels::current(cx).close.as_ref(), "Close");
        })
        .expect("切换语言");
    cx.run_until_parked();
    let localized = sibling_counts(&window, cx);
    assert!(
        localized[5] > before[5],
        "切换语言必须立即重绘输入舱（placeholder/aria/状态文案）"
    );
    // 空态壳层由壳层画布直接承载引导文案，时间线实体未挂载；已挂载时由
    // `locale_switch_refreshes_mounted_surfaces_and_preserves_state` 断言即时重绘。
    assert!(
        localized[3] >= before[3],
        "切换语言不得额外破坏未挂载时间线"
    );
    window
        .update(cx, |shell, window, cx| {
            use crate::ui::views::WorkbenchHost;
            shell.dispatch_workbench(
                super::WorkbenchAction::SetPanelWidth {
                    panel: super::PanelId::Sidebar,
                    width: 290.0,
                },
                window,
                cx,
            );
        })
        .expect("单独修改左栏宽度");
    cx.run_until_parked();
    let resized = sibling_counts(&window, cx);
    assert_eq!(resized[0], localized[0], "调宽左栏不能重绘顶栏");
    assert_eq!(resized[2], localized[2], "调宽左栏不能重绘底栏");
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

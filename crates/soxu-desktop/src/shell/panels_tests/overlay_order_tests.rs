//! #384 G1-A：浮层与分隔条的画序、命中序。
//!
//! 口径：设置/命令面板/配对/分诊（Sheet）在场时，分隔条必须被浮层彻底挡住——
//! 既不可见，也不得抢走鼠标拖拽；覆盖层卸载后分隔条必须立刻恢复可拖。

use super::*;
use crate::modals::ModalKind;
use crate::ui::views::WorkbenchHost;

/// 让动画帧真正推进到稳定态（浮层入场/退场都依赖真实帧）。
fn draw(visual: &mut VisualTestContext) {
    for _ in 0..4 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

fn open_shell(cx: &mut TestAppContext) -> gpui::WindowHandle<WorkbenchShell> {
    init(cx, TimelineSnapshot::default());
    cx.update(|app| app.set_reduce_motion(true));
    let window = cx.open_window(size(px(1280.0), px(720.0)), |window, cx| {
        let mut shell = WorkbenchShell::new(window, cx);
        shell.state.reduce_motion = true;
        shell
    });
    window
        .update(cx, |_, window, _| window.activate_window())
        .expect("激活测试窗口");
    cx.run_until_parked();
    window
}

/// 在分隔条上按下左键并松开，返回按下时是否真的起了拖拽。
fn press_splitter(
    window: &gpui::WindowHandle<WorkbenchShell>,
    cx: &mut TestAppContext,
    visual: &mut VisualTestContext,
) -> bool {
    let center = visual
        .debug_bounds("sidebar-splitter")
        .expect("分隔条已布局")
        .center();
    visual.simulate_mouse_move(center, None, Modifiers::none());
    visual.simulate_mouse_down(center, gpui::MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    let dragging = window
        .update(cx, |shell, _, _| shell.panel_drag.is_some())
        .expect("读取拖拽状态");
    visual.simulate_mouse_up(center, gpui::MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    dragging
}

#[gpui::test]
fn splitter_yields_while_settings_is_open(cx: &mut TestAppContext) {
    let window = open_shell(cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    draw(visual);
    assert!(
        press_splitter(&window, cx, visual),
        "基线：无浮层时分隔条可拖"
    );

    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
        })
        .expect("打开设置");
    draw(visual);
    assert!(
        visual.debug_bounds("settings-section").is_some(),
        "设置对话框已在真实宿主挂载"
    );
    assert!(
        !press_splitter(&window, cx, visual),
        "设置打开后分隔条不得再抢走拖拽（画序与命中序都必须被浮层盖住）"
    );

    window
        .update(cx, |shell, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);
        })
        .expect("关闭设置");
    draw(visual);
    assert!(
        press_splitter(&window, cx, visual),
        "覆盖层退出后分隔条必须恢复可拖"
    );
}

#[gpui::test]
fn splitter_yields_to_every_hosted_layer(cx: &mut TestAppContext) {
    let window = open_shell(cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    draw(visual);
    let layers: [(&'static str, &'static str, WorkbenchAction, WorkbenchAction); 4] = [
        (
            "命令面板",
            "palette-panel",
            WorkbenchAction::OpenSearch,
            WorkbenchAction::CloseSearch,
        ),
        (
            "配对",
            "soxu-modal-frame",
            WorkbenchAction::OpenModal(ModalKind::Pairing),
            WorkbenchAction::CloseModal,
        ),
        (
            "分诊抽屉",
            "sheet-panel",
            WorkbenchAction::ToggleInbox,
            WorkbenchAction::ToggleInbox,
        ),
        (
            "设置",
            "settings-section",
            WorkbenchAction::OpenSettings,
            WorkbenchAction::CloseSettings,
        ),
    ];
    for (label, selector, open_action, close_action) in layers {
        window
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(open_action.clone(), window, cx);
            })
            .expect("打开浮层");
        draw(visual);
        assert!(
            visual.debug_bounds(selector).is_some(),
            "{label} 必须在真实宿主挂载"
        );
        assert!(
            !press_splitter(&window, cx, visual),
            "{label} 在场时分隔条不得抢走拖拽"
        );
        window
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(close_action.clone(), window, cx);
            })
            .expect("关闭浮层");
        draw(visual);
        assert!(
            press_splitter(&window, cx, visual),
            "{label} 关闭后分隔条必须恢复可拖"
        );
    }
}

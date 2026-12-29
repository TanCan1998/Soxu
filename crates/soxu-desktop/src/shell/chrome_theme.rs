//! 面板焦点、右栏 / 抽屉推拉动效与主题过渡起点。

use super::*;

/// 壳层侧面板 / 抽屉的 `PanelSlide` 包装状态。
///
/// 首次渲染直接落到目标宽度（不闪开场动画）；此后宽度变化按 `motion.panelDuration`
/// 平滑过渡，并保留最近一次展开宽度供退场裁切内层保持恒宽。
pub(super) struct AnimatedPanel {
    slide: PanelSlide,
    last_target: f32,
    initialized: bool,
}

impl AnimatedPanel {
    pub(super) fn new() -> Self {
        Self {
            slide: PanelSlide::new(0.0),
            last_target: 0.0,
            initialized: false,
        }
    }

    pub(super) fn advance(
        &mut self,
        target: f32,
        immediate: bool,
        window: &Window,
        cx: &App,
    ) -> f32 {
        let immediate = immediate || cx.reduce_motion();
        if !self.initialized {
            self.initialized = true;
            self.slide = PanelSlide::new(target);
            self.last_target = target;
            return target;
        }
        if target > 0.0 {
            self.last_target = target;
        }
        self.slide.advance(target, immediate, window, cx)
    }

    pub(super) fn last_target(&self) -> f32 {
        self.last_target
    }
}

impl WorkbenchShell {
    /// 将面板焦点目标映射到稳定句柄。
    pub(super) fn panel_focus_handle(&self, target: FocusTarget, cx: &App) -> FocusHandle {
        match target {
            FocusTarget::LeftDrawer => self.left_drawer_focus.clone(),
            FocusTarget::RightPanelRoot => self.diff_focus.clone(),
            FocusTarget::DiffFilter => self.diff_filter_field.read(cx).focus_handle(cx),
            FocusTarget::FileFilter => self.file_filter_field.read(cx).focus_handle(cx),
            FocusTarget::ScriptFilter => self.scripts_filter_field.read(cx).focus_handle(cx),
        }
    }

    pub(super) fn send_request(
        &mut self,
        kind: PendingRequestKind,
        command: RpcCommand,
        cx: &mut Context<Self>,
    ) {
        self.send_request_with_context(kind, command, None, cx);
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
        Window, div, px, size,
    };
    use soxu_ui::components::{IconButton, THEME_ICON_MOTION_MS};

    struct ThemeIconHost {
        icon: soxu_ui::Icon,
    }

    impl Render for ThemeIconHost {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(IconButton::new("tb-theme-test", self.icon, "主题"))
        }
    }

    #[gpui::test]
    fn theme_icon_rotation_uses_280ms_motion_and_reduced_motion_snaps(cx: &mut TestAppContext) {
        cx.update(|cx| {
            soxu_ui::init(cx);
            cx.set_reduce_motion(false);
        });
        let window = cx.open_window(size(px(160.0), px(80.0)), |_, _| ThemeIconHost {
            icon: soxu_ui::Icon::Sun,
        });
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        visual.run_until_parked();
        assert_eq!(
            visual.update(|window, cx| window.simulate_next_frame(cx)),
            0,
            "初始静态图标不请求旋变帧"
        );
        window
            .update(cx, |host, _, cx| {
                host.icon = soxu_ui::Icon::Moon;
                cx.notify();
            })
            .expect("窗口可更新");
        visual.run_until_parked();
        assert!(
            visual.update(|window, cx| window.simulate_next_frame(cx)) > 0,
            "Sun→Moon 必须启动 280ms 旋变"
        );
        visual.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(THEME_ICON_MOTION_MS + 10));
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
        assert_eq!(
            visual.update(|window, cx| window.simulate_next_frame(cx)),
            0,
            "280ms 旋变结束后应回归静态"
        );
        cx.update(|cx| cx.set_reduce_motion(true));
        window
            .update(cx, |host, _, cx| {
                host.icon = soxu_ui::Icon::Sun;
                cx.notify();
            })
            .expect("窗口可更新");
        visual.run_until_parked();
        assert_eq!(
            visual.update(|window, cx| window.simulate_next_frame(cx)),
            0,
            "reduced_motion 下 Sun↔Moon 必须立即切换"
        );
    }
}

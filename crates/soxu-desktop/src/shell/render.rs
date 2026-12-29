//! 四栏骨架渲染落图。

use super::*;
use crate::composer::ComposerGeometry;
use crate::i18n::text::shell as copy;

#[path = "render/paper.rs"]
mod paper;

#[cfg(test)]
mod tests;

/// GPUI 0.3.14 回放缓存时不会重建本帧的无障碍节点和动作监听器。
/// 辅助技术启用时，让输入舱在相同尺寸的槽内逐帧参与预绘制，保留触发器和浮层的无障碍语义。
fn mount_composer(
    composer: &Entity<ComposerView>,
    geometry: ComposerGeometry,
    max_height: gpui::Pixels,
    a11y_active: bool,
    cx: &mut App,
) -> gpui::AnyElement {
    let height = composer.update(cx, |view, cx| {
        view.sync_geometry(geometry, cx);
        view.cached_height()
    });
    let mut bounds = div()
        .w_full()
        .h(height.min(max_height))
        .flex_none()
        .min_w_0();
    if a11y_active {
        bounds.child(composer.clone()).into_any_element()
    } else {
        composer
            .clone()
            .cached(bounds.style().clone())
            .into_any_element()
    }
}

impl Render for WorkbenchShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(cx.entity_id());
        soxu_ui::a11y::sync(window);
        soxu_ui::frame_probe::frame_started();
        self.flush_render_bindings(window, cx);
        if let Some(target) = self.pending_focus.take() {
            self.restore_overlay_trigger(target, window, cx);
        }
        if std::mem::take(&mut self.pending_open_schedules) {
            self.open_schedules(window, cx);
        }
        if let Some(target) = self.pending_panel_focus.take() {
            let handle = self.panel_focus_handle(target, cx);
            handle.focus(window, cx);
        }
        // 首帧把焦点交给壳层根：否则窗口级快捷键（Ctrl+K / Ctrl+B / Esc）永远不会派发。
        if !self.root_focused {
            self.root_focused = true;
            self.root_focus.focus(window, cx);
        }
        self.schedule_theme_frame(window, cx);
        let palette = theme_state::current(cx).palette();
        // Framed Paper：毛玻璃材质启用时外框保持透明透出 Mica，中栏与并排右栏升级为纸面浮岛。
        let framed = paper::is_framed(palette.material);
        let drawer_open = self.state.overlay.right_drawer_open();
        let geometry =
            WorkbenchGeometry::for_logical_size(self.last_viewport.0, self.last_viewport.1);
        let plan = geometry.plan;
        let paper_gap = paper::gap_px(framed, geometry.logical_width);
        let sidebar_docked = self.sidebar_is_docked(plan);
        let left_drawer_open = self.state.overlay.left_drawer_open();
        // 保留可点击遮罩，并让固定宽度的内层跟随裁剪边界横向滑动。
        let drawer_limit = (geometry.logical_width - crate::tokens::spacing::SPACE_8_PX).max(0.0);
        let drawer_width = self.state.sidebar.width.min(drawer_limit);
        let drawer_extent = self
            .left_drawer_slide
            .advance(
                if left_drawer_open { drawer_width } else { 0.0 },
                rendered(plan.sidebar) || self.state.reduce_motion,
                window,
                cx,
            )
            .min(drawer_width);
        self.left_drawer_leaving = !left_drawer_open && drawer_extent > 0.0;
        let mount_left_drawer = left_drawer_open || self.left_drawer_leaving;
        if self.restore_left_drawer_focus && !mount_left_drawer {
            let shell = cx.weak_entity();
            // 与抽屉卸载使用同一帧，等布局提交后再交还可交互焦点。
            window.defer(cx, move |window, cx| {
                let _ = shell.update(cx, |this, cx| {
                    if this.restore_left_drawer_focus && !this.state.overlay.left_drawer_open() {
                        this.restore_left_drawer_focus = false;
                        this.focus_handles.sidebar.focus(window, cx);
                    }
                });
            });
        }
        let inspector_docked = self.inspector_is_docked(plan);
        let (left_width, right_width) =
            self.docked_widths(self.last_viewport.0, sidebar_docked, inspector_docked);
        let inspector_width = if drawer_open {
            // 抽屉在最窄窗口也不得超过视口；选择宽度不写回并排偏好。
            let max = (self.last_viewport.0 - 380.0).max(crate::tokens::layout::INSPECTOR_MIN_PX);
            self.state
                .inspector
                .width
                .min(max)
                .min(self.last_viewport.0)
        } else if framed {
            // 右栏纸面浮岛扣除右侧呼吸间隙与 1px 纸面描边，内容宽度严格落在内边缘内。
            (right_width - paper_gap - paper::PAPER_BORDER_PX).max(0.0)
        } else {
            right_width
        };
        let terminal_gate = self.terminal_gate();
        self.right_panel.update(cx, |panel, cx| {
            panel.sync(
                &self.state.right_panel,
                terminal_gate,
                inspector_width,
                drawer_open,
                palette,
                cx,
            )
        });
        let tabs_empty = self.state.tabs.is_empty();
        let preview_mode = cx.try_global::<PreviewTimeline>().is_some();

        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .bg(if framed {
                gpui::transparent_black()
            } else {
                palette.surface_canvas
            })
            .text_color(palette.text_primary)
            .font_family(soxu_ui::theme::typography::current(cx).ui_family);

        let mut titlebar_bounds = div()
            .w_full()
            .h(px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX))
            .flex_none();
        root = root.child(
            self.titlebar
                .clone()
                .cached(titlebar_bounds.style().clone()),
        );

        let mut body = div()
            .flex()
            .flex_row()
            .h(px(geometry.body_height))
            .flex_shrink_0()
            .min_h_0();

        let sidebar_width = if sidebar_docked {
            left_width
        } else {
            self.state.sidebar.width
        };
        if !mount_left_drawer
            && let Some(sidebar) = self.sidebar_slide.render(
                &self.sidebar,
                left_width,
                sidebar_width,
                !rendered(plan.sidebar) || self.state.reduce_motion || self.panel_drag.is_some(),
                window,
                cx,
            )
        {
            let mut slot = div().relative().flex_none().h_full().child(sidebar);
            if sidebar_docked {
                slot = slot.child(self.splitter(PanelId::Sidebar, left_width, window, cx));
            }
            body = body.child(slot);
        }

        let mut canvas = div()
            .debug_selector(|| "workbench-canvas".into())
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .px(px(0.0))
            .overflow_hidden()
            .bg(palette.surface_canvas);
        let composer = mount_composer(
            &self.composer,
            ComposerGeometry::new(geometry.logical_width, &plan, left_width, right_width),
            px(geometry.body_height),
            soxu_ui::a11y::active(),
            cx,
        );
        let snapshot = self.timeline.read(cx).snapshot();
        let no_rows = snapshot.rows().is_empty()
            && snapshot.turns().is_empty()
            && snapshot.live_steps().is_none();
        let known_empty = self.state.tabs.active_tab().is_some_and(|tab| {
            tab.status == TabStatus::Idle
                && self
                    .composer_session
                    .as_deref()
                    .is_some_and(|id| self.runtime.has_session(id))
        });
        if !tabs_empty {
            canvas = canvas.child(views::render_tab_strip(
                &self.state.tabs,
                &palette,
                &self.i18n,
                (geometry.logical_width - left_width - right_width).max(0.0),
                window,
                cx,
            ));
        }
        if (tabs_empty && (!preview_mode || no_rows)) || (known_empty && no_rows) {
            canvas = canvas.child(
                views::render_empty_canvas(&palette, &self.i18n, composer, cx)
                    .debug_selector(|| "centered-empty-canvas".into()),
            );
        } else {
            if let Some(rail) = self.subagent_rail(&palette, cx) {
                canvas = canvas.child(rail);
            }
            let mut layout = div().flex_1().min_h_0().min_w_0();
            canvas = canvas
                .child(self.timeline.clone().cached(layout.style().clone()))
                .child(composer);
        }
        if framed {
            body = body.child(paper::canvas_island(&palette, paper_gap, canvas));
        } else {
            body = body.child(canvas);
        }

        let mut inspector_bounds = div().w(px(inspector_width)).h_full().flex_none();
        let inspector_style = inspector_bounds.style().clone();
        // 纸面容器内由外层弹性分配满宽与剩余高度，避免固定宽度撑破裁切边界。
        let inspector_paper_style = div().w_full().flex_1().min_w_0().min_h_0().style().clone();
        if inspector_docked {
            let mut slot = div().relative().w(px(right_width)).h_full().flex_none();
            if framed {
                let paper = paper::paper_surface(&palette)
                    .debug_selector(|| "paper-inspector".into())
                    .child(self.right_panel.clone().cached(inspector_paper_style));
                slot = slot
                    .flex()
                    .flex_col()
                    .pt(px(paper_gap))
                    .pb(px(paper_gap))
                    .pr(px(paper_gap))
                    .child(paper);
            } else {
                slot = slot.child(self.right_panel.clone().cached(inspector_style.clone()));
            }
            body =
                body.child(slot.child(self.splitter(PanelId::Inspector, right_width, window, cx)));
        }
        root = root.child(body);

        if mount_left_drawer {
            let mut sidebar_bounds = div().w(px(drawer_width)).h_full().flex_none();
            let sidebar_style = sidebar_bounds.style().clone();
            let mut scrim = palette.surface_scrim;
            scrim.a *= if drawer_width > 0.0 {
                drawer_extent / drawer_width
            } else {
                0.0
            };
            root = root.child(
                div()
                    .id("left-drawer")
                    .debug_selector(|| "left-drawer".into())
                    .occlude()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h_full()
                    .flex()
                    .flex_row()
                    .tab_group()
                    .child(
                        div()
                            .debug_selector(|| "left-drawer-clip".into())
                            .relative()
                            .overflow_hidden()
                            .h_full()
                            .w(px(drawer_extent))
                            .flex_none()
                            .child(
                                sidebar_bounds
                                    .id("left-drawer-panel")
                                    .absolute()
                                    .top_0()
                                    .right_0()
                                    .track_focus(&self.left_drawer_focus)
                                    .role(gpui::Role::Group)
                                    .aria_label(copy::LEFT_DRAWER)
                                    .child(self.sidebar.clone().cached(sidebar_style)),
                            ),
                    )
                    .child(
                        div()
                            .id("left-drawer-scrim")
                            .debug_selector(|| "left-drawer-scrim".into())
                            .flex_1()
                            .h_full()
                            .bg(scrim)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dispatch_workbench(
                                    WorkbenchAction::ToggleDrawer(OverlayKind::LeftDrawer),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    // 退场保留缓存视图和像素，鼠标不得再触发其中的按钮。
                    .when(self.left_drawer_leaving, |drawer| {
                        drawer.child(soxu_ui::motion::inert())
                    }),
            );
        }

        // 窄屏：右栏以抽屉覆盖层出现（遮罩点击或 Esc 关闭，焦点由覆盖层宿主统一裁决）。
        if drawer_open {
            let close = WorkbenchAction::ToggleDrawer(OverlayKind::RightDrawer);
            root = root.child(
                div()
                    .id("right-drawer")
                    .debug_selector(|| "right-drawer".into())
                    .occlude()
                    .absolute()
                    .top_0()
                    .right_0()
                    .w_full()
                    .h_full()
                    .flex()
                    .flex_row()
                    .child(
                        div()
                            .id("right-drawer-scrim")
                            .flex_1()
                            .h_full()
                            .bg(palette.surface_scrim)
                            .on_click(cx.listener(
                                move |this, _event: &gpui::ClickEvent, window, cx| {
                                    this.dispatch_workbench(close.clone(), window, cx);
                                },
                            )),
                    )
                    .child(self.right_panel.clone().cached(inspector_style.clone())),
            );
        }

        let mut statusbar_bounds = div()
            .w_full()
            .h(px(crate::tokens::sizing::STATUSBAR_HEIGHT_PX))
            .flex_none();
        root = root.child(
            self.statusbar
                .clone()
                .cached(statusbar_bounds.style().clone()),
        );

        if self.overlay_host.read(cx).is_visible() {
            let mut overlay_bounds = div().absolute().inset_0();
            // 整层延迟绘制（#384 G1-A）：分隔条与工具坞菜单同样是 deferred，
            // 优先级分别为 1 与 popover；浮层不提升优先级就会被画在遮罩之上，
            // 既露在模态外面，也会在命中序里抢走分隔条的拖拽。
            root = root.child(
                gpui::deferred(
                    self.overlay_host
                        .clone()
                        .cached(overlay_bounds.style().clone()),
                )
                .with_priority(crate::tokens::z_index::MODAL as usize),
            );
        }

        // 调度看板由壳层独立持有（不在浮层宿主的层集合里），同样必须排在分隔条之上。
        root.children(self.schedules_dialog(cx).map(|dialog| {
            gpui::deferred(dialog).with_priority(crate::tokens::z_index::PALETTE as usize)
        }))
        .children(soxu_ui::frame_probe::marker())
        .id("workbench-root")
        .role(gpui::Role::Main)
        .aria_label(copy::WORKBENCH_LABEL)
        .track_focus(&self.root_focus)
        .capture_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
            let key = &event.keystroke;
            let toggle = key.key == "b"
                && key.modifiers.secondary(cx)
                && key.modifiers.number_of_modifiers() == 1;
            if (this.schedule_panel.is_none() && this.overlay_host.read(cx).is_leaving())
                || (this.restore_left_drawer_focus && !toggle)
            {
                cx.stop_propagation();
            }
        }))
        .capture_key_up(cx.listener(|this, _: &gpui::KeyUpEvent, _, cx| {
            if this.restore_left_drawer_focus
                || (this.schedule_panel.is_none() && this.overlay_host.read(cx).is_leaving())
            {
                cx.stop_propagation();
            }
        }))
        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
            this.on_key_down(event, window, cx);
        }))
    }
}

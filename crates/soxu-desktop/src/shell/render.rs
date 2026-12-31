//! 四栏骨架渲染落图。

use super::chrome_theme::AnimatedPanel;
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
        let framed = paper::is_framed(palette.material);
        let drawer_open = self.state.overlay.right_drawer_open();
        let geometry =
            WorkbenchGeometry::for_logical_size(self.last_viewport.0, self.last_viewport.1);
        let plan = geometry.plan;
        let paper_gap = paper::gap_px(framed, geometry.logical_width);
        let sidebar_docked = self.sidebar_is_docked(plan);
        let left_drawer_open = self.state.overlay.left_drawer_open();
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
        let inspector_slot = rendered(plan.inspector) && !drawer_open;
        let dock_target = if inspector_docked { right_width } else { 0.0 };
        let dock_immediate =
            !inspector_slot || self.state.reduce_motion || self.panel_drag.is_some();
        let dock_slide = window.use_keyed_state(
            SharedString::from("shell-inspector-dock-slide"),
            cx,
            |_, _| AnimatedPanel::new(),
        );
        let dock_extent = dock_slide.update(cx, |state, cx| {
            state.advance(dock_target, dock_immediate, &*window, &*cx)
        });
        let dock_last = dock_slide.read(cx).last_target();
        let dock_mounted = dock_extent > 0.0;
        let drawer_max =
            (self.last_viewport.0 - 380.0).max(crate::tokens::layout::INSPECTOR_MIN_PX);
        let right_drawer_desired = self
            .state
            .inspector
            .width
            .min(drawer_max)
            .min(self.last_viewport.0);
        let right_drawer_target = if drawer_open {
            right_drawer_desired
        } else {
            0.0
        };
        let right_drawer_immediate = self.state.reduce_motion || rendered(plan.inspector);
        let right_drawer_slide = window.use_keyed_state(
            SharedString::from("shell-right-drawer-slide"),
            cx,
            |_, _| AnimatedPanel::new(),
        );
        let right_drawer_extent = right_drawer_slide.update(cx, |state, cx| {
            state.advance(right_drawer_target, right_drawer_immediate, &*window, &*cx)
        });
        let right_drawer_last = right_drawer_slide.read(cx).last_target();
        let right_drawer_leaving = !drawer_open && right_drawer_extent > 0.0;
        self.right_drawer_leaving = right_drawer_leaving;
        let right_drawer_mounted = drawer_open || right_drawer_leaving;
        self.titlebar.update(cx, |titlebar, cx| {
            titlebar.set_drawer_occluded(mount_left_drawer || right_drawer_mounted, cx);
        });
        let inspector_width = if right_drawer_mounted {
            right_drawer_last
        } else if dock_mounted {
            if framed {
                // 右栏纸面浮岛扣除右侧呼吸间隙与左右双边 1px 纸面描边，内容宽度严格落在内边缘内。
                (dock_last - paper_gap - 2.0 * paper::PAPER_BORDER_PX).max(0.0)
            } else {
                dock_last
            }
        } else {
            0.0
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
        let empty_canvas = (tabs_empty && (!preview_mode || no_rows)) || (known_empty && no_rows);
        let paper_inset = if framed {
            2.0 * (paper_gap + paper::PAPER_BORDER_PX)
        } else {
            0.0
        };
        let canvas_width =
            (geometry.logical_width - left_width - right_width - paper_inset).max(0.0);
        let mut composer_geometry =
            ComposerGeometry::new(geometry.logical_width, &plan, left_width, right_width);
        if empty_canvas {
            // 空态独立阅读列：先扣除纸面边缘与列内边距，再由同一几何入口判定控件密度。
            let content_width = (canvas_width.min(views::EMPTY_CANVAS_MAX_WIDTH_PX)
                - 2.0 * views::EMPTY_CANVAS_PAD_PX)
                .max(0.0);
            composer_geometry = ComposerGeometry::new(
                left_width + right_width + content_width + 2.0 * composer_geometry.gutter,
                &plan,
                left_width,
                right_width,
            );
        }
        let composer = mount_composer(
            &self.composer,
            composer_geometry,
            px(geometry.body_height),
            soxu_ui::a11y::active(),
            cx,
        );
        // 空态画布把 Toast 放在自然滚动的阅读列里，需要显式高度上限；
        // 常规会话画布与时间线、输入舱同处定高 flex 列，由 flex 布局按实际固定区
        // （标签栏、子代理栏、当前输入舱高度）自然扣减可用高度并允许 Toast 收缩滚动。
        let toast_max_height = empty_canvas.then(|| {
            (px(geometry.body_height - paper_inset)
                - self.composer.read(cx).cached_height()
                - px(soxu_ui::rhythm::BAR_HEIGHT_PX + soxu_ui::rhythm::GAP_CARD_PX))
            .max(px(0.0))
        });
        let toast_width = if empty_canvas {
            composer_geometry.content_width
        } else {
            canvas_width
        };
        let toasts = if self.state.toasts.is_empty() {
            None
        } else {
            self.overlay_host.update(cx, |host, cx| {
                host.render_toasts(toast_width, toast_max_height, window, cx)
            })
        }
        // 保持在画布流里的占位与输入舱上方位置，但把绘制提升到根延迟层最高优先级：
        // 模态(70)/命令面板(80)/浮动层(95)与抽屉都在其后绘制，Toast 始终可见且可点，
        // 同时不改动其常规流布局，避免遮住输入舱。
        .map(|toasts| {
            gpui::deferred(toasts)
                .with_priority(crate::tokens::z_index::TOAST as usize)
                .into_any_element()
        });
        if !tabs_empty {
            canvas = canvas.child(views::render_tab_strip(
                &self.state.tabs,
                &palette,
                &self.i18n,
                canvas_width,
                window,
                cx,
            ));
        }
        if empty_canvas {
            canvas = canvas.child(
                views::render_empty_canvas(&palette, &self.i18n, composer, toasts, cx)
                    .debug_selector(|| "centered-empty-canvas".into()),
            );
        } else {
            if let Some(rail) = self.subagent_rail(&palette, cx) {
                canvas = canvas.child(rail);
            }
            let mut layout = div().flex_1().min_h_0().min_w_0();
            canvas = canvas
                .child(self.timeline.clone().cached(layout.style().clone()))
                .children(toasts)
                .child(composer);
        }
        if framed {
            body = body.child(paper::canvas_island(&palette, paper_gap, canvas));
        } else {
            body = body.child(canvas);
        }

        let mut inspector_bounds = div().w(px(inspector_width)).h_full().flex_none();
        let inspector_style = inspector_bounds.style().clone();
        let inspector_paper_style = div().w_full().flex_1().min_w_0().min_h_0().style().clone();
        if dock_mounted {
            let mut inner = div()
                .absolute()
                .top_0()
                .left_0()
                .w(px(dock_last))
                .h_full()
                .flex_none();
            if framed {
                let paper = paper::paper_surface(&palette)
                    .debug_selector(|| "paper-inspector".into())
                    .child(self.right_panel.clone().cached(inspector_paper_style));
                inner = inner
                    .flex()
                    .flex_col()
                    .pt(px(paper_gap))
                    .pb(px(paper_gap))
                    .pr(px(paper_gap))
                    .child(paper);
            } else {
                inner = inner.child(self.right_panel.clone().cached(inspector_style.clone()));
            }
            let mut wrapper = div()
                .debug_selector(|| "inspector-dock".into())
                .relative()
                .w(px(dock_extent))
                .h_full()
                .flex_none()
                .child(
                    div()
                        .debug_selector(|| "inspector-dock-clip".into())
                        .absolute()
                        .inset_0()
                        .overflow_hidden()
                        .child(inner),
                );
            if inspector_docked {
                wrapper = wrapper.child(self.splitter(PanelId::Inspector, right_width, window, cx));
            } else {
                wrapper = wrapper.child(soxu_ui::motion::inert());
            }
            body = body.child(wrapper);
        }
        root = root.child(body);
        // 抽屉（左、右）只占据状态栏上方区域：底边与状态栏顶边相接，避免遮罩/面板侵入底梁。
        let statusbar_height = px(crate::tokens::sizing::STATUSBAR_HEIGHT_PX);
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
                    .bottom(statusbar_height)
                    .left_0()
                    .w_full()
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
                                    .debug_selector(|| "left-drawer-panel".into())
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
                    .when(self.left_drawer_leaving, |drawer| {
                        drawer.child(soxu_ui::motion::inert())
                    }),
            );
        }

        if right_drawer_mounted {
            let close = WorkbenchAction::ToggleDrawer(OverlayKind::RightDrawer);
            let mut scrim = palette.surface_scrim;
            if right_drawer_last > 0.0 {
                scrim.a *= (right_drawer_extent / right_drawer_last).clamp(0.0, 1.0);
            }
            let panel = div()
                .debug_selector(|| "right-drawer-clip".into())
                .relative()
                .overflow_hidden()
                .h_full()
                .w(px(right_drawer_extent))
                .flex_none()
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(px(right_drawer_last))
                        .h_full()
                        .child(self.right_panel.clone().cached(inspector_style.clone())),
                );
            let mut drawer = div()
                .id("right-drawer-root")
                .debug_selector(|| {
                    if drawer_open {
                        "right-drawer".into()
                    } else {
                        "right-drawer-leaving".into()
                    }
                })
                .occlude()
                .absolute()
                .top_0()
                .bottom(statusbar_height)
                .right_0()
                .w_full()
                .flex()
                .flex_row()
                .tab_group()
                .child(
                    div()
                        .id("right-drawer-scrim")
                        .debug_selector(|| "right-drawer-scrim".into())
                        .flex_1()
                        .h_full()
                        .bg(scrim)
                        .when(!right_drawer_leaving, |scrim| {
                            scrim.on_click(cx.listener(
                                move |this, _event: &gpui::ClickEvent, window, cx| {
                                    this.dispatch_workbench(close.clone(), window, cx);
                                },
                            ))
                        }),
                )
                .child(panel);
            if right_drawer_leaving {
                drawer = drawer.child(soxu_ui::motion::inert());
            }
            root = root.child(drawer);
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
            root = root.child(
                gpui::deferred(
                    self.overlay_host
                        .clone()
                        .cached(overlay_bounds.style().clone()),
                )
                .with_priority(crate::tokens::z_index::MODAL as usize),
            );
        }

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
                || this.right_drawer_leaving
                || (this.restore_left_drawer_focus && !toggle)
            {
                cx.stop_propagation();
            }
        }))
        .capture_key_up(cx.listener(|this, _: &gpui::KeyUpEvent, _, cx| {
            if this.restore_left_drawer_focus
                || this.right_drawer_leaving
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

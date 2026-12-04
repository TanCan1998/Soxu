//! 右栏的呈现投影和跨页签的窗口资源。实际动作仍由工作台归约。

use gpui::{
    AppContext, Context, Entity, FocusHandle, IntoElement, Render, Role, ScrollHandle,
    Subscription, WeakEntity, Window, div, prelude::*, px,
};
use soxu_ui::{
    a11y::A11yExt,
    text_input::{TextField, TextInputEvent},
};

use super::{WorkbenchHost, WorkbenchShell};
use crate::right_panel::{self, PanelHost, RightPanelState, ScrollSet, TerminalGate};
use crate::theme::gpui_colors::Palette;
use crate::ui::state::{PanelId, WorkbenchAction};

const CANVAS_MIN_PX: f32 = 380.0;
const SPLITTER_LINE_PX: f32 = 1.0;

pub(super) struct PanelDrag {
    panel: PanelId,
    x: f32,
    width: f32,
}

impl WorkbenchShell {
    pub(super) fn docked_widths(&self, viewport: f32, left: bool, right: bool) -> (f32, f32) {
        let budget = (viewport - CANVAS_MIN_PX).max(0.0);
        let right_min = if right {
            PanelId::Inspector.min_width()
        } else {
            0.0
        };
        let left_width = if left {
            self.state
                .sidebar
                .width
                .min((budget - right_min).max(PanelId::Sidebar.min_width()))
        } else {
            0.0
        };
        let right_width = if right {
            self.state
                .inspector
                .width
                .min((budget - left_width).max(right_min))
        } else {
            0.0
        };
        (left_width, right_width)
    }

    fn resize_panel(
        &mut self,
        panel: PanelId,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let viewport = window.viewport_size().width.as_f32();
        let (left, right) = self.docked_widths(
            viewport,
            self.state.sidebar.visible,
            self.state.inspector.visible,
        );
        let other = if panel == PanelId::Sidebar {
            right
        } else {
            left
        };
        let upper = panel.max_width().min(viewport - other - CANVAS_MIN_PX);
        let width = soxu_ui::splitter::clamp_drag(width, 0.0, panel.min_width(), upper);
        let old = if panel == PanelId::Sidebar {
            self.state.sidebar.width
        } else {
            self.state.inspector.width
        };
        if old != width {
            self.dispatch_workbench(WorkbenchAction::SetPanelWidth { panel, width }, window, cx);
        }
    }

    pub(super) fn splitter(
        &self,
        panel: PanelId,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (id, label, direction) = match panel {
            PanelId::Sidebar => ("sidebar-splitter", "调整左栏宽度", 1.0),
            PanelId::Inspector => ("inspector-splitter", "调整右栏宽度", -1.0),
        };
        let outset = px(crate::tokens::spacing::SPACE_1_PX);
        let hit = div()
            .absolute()
            .top_0()
            .h_full()
            .w(outset * 2.0 + px(SPLITTER_LINE_PX))
            .flex()
            .justify_center()
            .when(panel == PanelId::Sidebar, |hit| hit.right(-outset))
            .when(panel == PanelId::Inspector, |hit| hit.left(-outset));
        let dragging = self
            .panel_drag
            .as_ref()
            .is_some_and(|drag| drag.panel == panel);
        let palette = crate::theme::theme_state::current(cx).palette();
        let splitter = soxu_ui::splitter::Splitter::new(
            id,
            gpui::CursorStyle::ResizeLeftRight,
            SPLITTER_LINE_PX,
        )
        .dragging(dragging)
        .on_start(
            cx.listener(move |shell, event: &gpui::MouseDownEvent, _, cx| {
                shell.panel_drag = Some(PanelDrag {
                    panel,
                    width,
                    x: event.position.x.as_f32(),
                });
                cx.notify();
            }),
        )
        .on_double_click(cx.listener(move |shell, _, window, cx| {
            shell.dispatch_workbench(WorkbenchAction::ResetPanelWidth(panel), window, cx);
        }))
        .on_drag(
            cx.listener(move |shell, event: &gpui::MouseMoveEvent, window, cx| {
                if let Some(drag) = &shell.panel_drag
                    && drag.panel == panel
                {
                    let next = drag.width + direction * (event.position.x.as_f32() - drag.x);
                    shell.resize_panel(panel, next, window, cx);
                }
            }),
        )
        .on_end(cx.listener(move |shell, _, _, cx| {
            if shell
                .panel_drag
                .as_ref()
                .is_some_and(|drag| drag.panel == panel)
            {
                shell.panel_drag = None;
                cx.notify();
            }
        }))
        .render(hit, div(), window, cx)
        .a11y(Role::Splitter, label)
        .aria_value(format!("{width:.0} 像素"))
        .tab_index(0)
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|style| style.border_color(palette.border_focus_ring))
        .on_key_down(
            cx.listener(move |shell, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                let step = crate::tokens::spacing::SPACE_6_PX * direction;
                match event.keystroke.key.as_str() {
                    "home" => shell.dispatch_workbench(
                        WorkbenchAction::ResetPanelWidth(panel),
                        window,
                        cx,
                    ),
                    "left" => shell.resize_panel(panel, width - step, window, cx),
                    "right" => shell.resize_panel(panel, width + step, window, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }),
        );
        gpui::deferred(splitter).with_priority(1)
    }
}

#[derive(Default)]
struct PanelScrolls {
    diff_list: ScrollHandle,
    diff_patch: ScrollHandle,
    files: ScrollHandle,
    scripts: ScrollHandle,
    terminal: ScrollHandle,
}

pub(super) struct RightPanelView {
    shell: WeakEntity<WorkbenchShell>,
    focus: FocusHandle,
    terminal_focus: FocusHandle,
    diff_filter: Entity<TextField>,
    files_filter: Entity<TextField>,
    scripts_filter: Entity<TextField>,
    _scripts_filter_changed: Subscription,
    state: RightPanelState,
    terminal_gate: TerminalGate,
    width: f32,
    palette: Palette,
    scrolls: PanelScrolls,
}

impl RightPanelView {
    pub(super) fn new(
        shell: WeakEntity<WorkbenchShell>,
        focus: FocusHandle,
        diff_filter: Entity<TextField>,
        files_filter: Entity<TextField>,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Self {
        let scripts_filter = cx.new(|cx| TextField::new("过滤脚本名称或标识", cx));
        let scripts_filter_changed = cx.subscribe(&scripts_filter, |_, _, event, cx| {
            if *event == TextInputEvent::Changed {
                cx.notify();
            }
        });
        Self {
            shell,
            focus,
            terminal_focus: cx.focus_handle(),
            diff_filter,
            files_filter,
            scripts_filter,
            _scripts_filter_changed: scripts_filter_changed,
            state: RightPanelState::default(),
            terminal_gate: TerminalGate::default(),
            width: 0.0,
            palette,
            scrolls: PanelScrolls::default(),
        }
    }

    pub(super) fn terminal_focus(&self) -> &FocusHandle {
        &self.terminal_focus
    }

    pub(super) fn sync_state(
        &mut self,
        state: &RightPanelState,
        gate: TerminalGate,
        palette: Palette,
        cx: &mut Context<Self>,
    ) {
        self.sync(state, gate, self.width, palette, cx);
    }

    pub(super) fn sync(
        &mut self,
        state: &RightPanelState,
        terminal_gate: TerminalGate,
        width: f32,
        palette: Palette,
        cx: &mut Context<Self>,
    ) {
        let changed = self.state != *state;
        if !changed
            && self.width == width
            && self.palette == palette
            && self.terminal_gate == terminal_gate
        {
            return;
        }
        if changed {
            let old = self
                .state
                .terminal
                .active()
                .map(|view| view.buffer.last_sequence);
            let next = state
                .terminal
                .active()
                .map(|view| view.buffer.last_sequence);
            if old != next && self.state.terminal.active_key() == state.terminal.active_key() {
                self.scrolls.terminal.scroll_to_bottom();
            }
            self.state = state.clone();
        }
        self.width = width;
        self.palette = palette;
        self.terminal_gate = terminal_gate;
        cx.notify();
    }
}

impl PanelHost for RightPanelView {
    fn dispatch_panel(
        &mut self,
        action: WorkbenchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.shell.clone();
        window.defer(cx, move |window, cx| {
            let _ = shell.update(cx, |shell, cx| shell.dispatch_workbench(action, window, cx));
        });
    }

    fn measure_terminal(
        &mut self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shell = self.shell.clone();
        window.defer(cx, move |window, cx| {
            let _ = shell.update(cx, |shell, cx| {
                shell.on_terminal_measured(width, height, window, cx)
            });
        });
    }
}

impl Render for RightPanelView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(cx.entity_id());
        let scrolls = ScrollSet {
            diff_list: &self.scrolls.diff_list,
            diff_patch: &self.scrolls.diff_patch,
            files: &self.scrolls.files,
            scripts: &self.scrolls.scripts,
            terminal: &self.scrolls.terminal,
        };
        div()
            .id("right-panel")
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .track_focus(&self.focus)
            .tab_index(0)
            .a11y(Role::Group, "工作区检视器")
            .border_1()
            .border_color(gpui::transparent_black())
            .focus_visible(|style| style.border_color(self.palette.border_focus_ring))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    // 已由子控件取得的焦点不得冒泡到面板根。
                    if this.state.filter_focus.is_none() && !this.focus.contains_focused(window, cx)
                    {
                        this.focus.focus(window, cx);
                    }
                }),
            )
            .child(right_panel::render(
                &self.state,
                &self.palette,
                self.width,
                [&self.diff_filter, &self.files_filter, &self.scripts_filter],
                self.terminal_gate,
                &self.terminal_focus,
                &scrolls,
                cx,
            ))
    }
}

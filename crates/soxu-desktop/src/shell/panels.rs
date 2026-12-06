//! 右栏的呈现投影和跨页签的窗口资源。实际动作仍由工作台归约。

use gpui::{
    Context, Entity, FocusHandle, Focusable, IntoElement, Render, Role, Subscription, WeakEntity,
    Window, div, prelude::*, px,
};
use soxu_ui::{
    a11y::A11yExt,
    text_input::{TextField, TextInputEvent},
};

use super::{WorkbenchHost, WorkbenchShell};
use crate::i18n::right_panel_text as copy;
use crate::right_panel::{
    self, ListScroll, PanelHost, PanelScroll, RightPanelCommand, RightPanelState, ScrollSet,
    TerminalGate,
};
use crate::theme::gpui_colors::Palette;
use crate::ui::state::{PanelId, ToastLevel, WorkbenchAction};

const CANVAS_MIN_PX: f32 = 380.0;
const SPLITTER_LINE_PX: f32 = 1.0;

pub(super) struct PanelDrag {
    panel: PanelId,
    x: f32,
    width: f32,
}

impl WorkbenchShell {
    pub(super) fn docked_widths(&self, viewport: f32, left: bool, right: bool) -> (f32, f32) {
        // 全宽审阅模式（`pages/01` §8.3）：右栏吃掉中栏，画布不再保留最小宽度。
        if right && self.state.right_panel.review_full_width {
            let left_width = if left {
                self.state.sidebar.width.min(
                    (viewport - PanelId::Inspector.min_width()).max(PanelId::Sidebar.min_width()),
                )
            } else {
                0.0
            };
            return (left_width, (viewport - left_width).max(0.0));
        }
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
        let plan = crate::layout::LayoutPlan::for_width(viewport);
        let (left, right) = self.docked_widths(
            viewport,
            self.sidebar_is_docked(plan),
            self.inspector_is_docked(plan),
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
                shell.pending_preferences = true;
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
    diff_list: ListScroll,
    diff_patch: ListScroll,
    files: ListScroll,
    scripts: PanelScroll,
    terminal: PanelScroll,
}

pub(super) struct RightPanelView {
    shell: WeakEntity<WorkbenchShell>,
    focus: FocusHandle,
    terminal_focus: FocusHandle,
    filters: [Entity<TextField>; 3],
    annotation_field: Entity<TextField>,
    annotation_subscription: Option<Subscription>,
    state: RightPanelState,
    terminal_gate: TerminalGate,
    width: f32,
    palette: Palette,
    scrolls: [PanelScrolls; 2],
    /// 当前批注输入条目标（用于判断是否需要清空旧草稿）。
    annotation_target: Option<crate::right_panel::AnnotationTarget>,
    drawer: bool,
}

impl RightPanelView {
    pub(super) fn new(
        shell: WeakEntity<WorkbenchShell>,
        focus: FocusHandle,
        filters: [Entity<TextField>; 3],
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            shell,
            focus,
            terminal_focus: cx.focus_handle(),
            filters,
            annotation_field: cx.new(|cx| TextField::new(copy::ANN_PLACEHOLDER, cx)),
            annotation_subscription: None,
            state: RightPanelState::default(),
            terminal_gate: TerminalGate::default(),
            width: 0.0,
            palette,
            scrolls: Default::default(),
            annotation_target: None,
            drawer: false,
        }
    }

    #[cfg(test)]
    pub(super) fn files_scroll(&self) -> gpui::ScrollHandle {
        self.scrolls[usize::from(self.drawer)].files.base_handle()
    }

    /// 测试专用：右栏视图持有的状态副本（用于断言同步是否真的到达视图）。
    #[cfg(test)]
    pub(super) fn snapshot(&self) -> &RightPanelState {
        &self.state
    }

    #[cfg(test)]
    pub(super) fn annotation_field(&self) -> Entity<TextField> {
        self.annotation_field.clone()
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
        self.sync(state, gate, self.width, self.drawer, palette, cx);
    }

    pub(super) fn sync(
        &mut self,
        state: &RightPanelState,
        terminal_gate: TerminalGate,
        width: f32,
        drawer: bool,
        palette: Palette,
        cx: &mut Context<Self>,
    ) {
        let changed = self.state != *state;
        if !changed
            && self.width == width
            && self.drawer == drawer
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
                for scrolls in &self.scrolls {
                    scrolls.terminal.handle.scroll_to_bottom();
                }
            }
            self.state = state.clone();
            // 批注输入条切换到新目标行时清空旧草稿，避免意见误附着到另一行。
            if let Some(target) = state.diff.annotation_target.as_ref() {
                let changed = self
                    .annotation_target
                    .as_ref()
                    .is_none_or(|previous| previous != target);
                if changed {
                    self.annotation_target = Some(target.clone());
                    self.annotation_field
                        .update(cx, |field, cx| field.clear(cx));
                }
            } else if self.annotation_target.take().is_some() {
                self.annotation_field
                    .update(cx, |field, cx| field.clear(cx));
            }
        }
        self.width = width;
        self.drawer = drawer;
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

    fn send_panel_command(
        &mut self,
        command: RightPanelCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // 抽屉拿走整个工作区宽度，全宽审阅此时无意义：直接拒绝，保持呈现态不变。
        if self.drawer && command == RightPanelCommand::ToggleReviewFullWidth {
            return;
        }
        let draft_action = matches!(
            command,
            RightPanelCommand::CommitAnnotationDraft | RightPanelCommand::CancelAnnotationDraft
        );
        let field = self.annotation_field.read(cx);
        if draft_action && field.is_composing() {
            return;
        }
        let text =
            (command == RightPanelCommand::CommitAnnotationDraft).then(|| field.text().to_owned());
        let focus = matches!(command, RightPanelCommand::ToggleAnnotationDraft(_))
            .then(|| field.focus_handle(cx));
        let expected_target = self.state.diff.annotation_target.clone();
        let shell = self.shell.clone();
        window.defer(cx, move |window, cx| {
            let _ = shell.update(cx, |shell, cx| {
                if draft_action && shell.state.right_panel.diff.annotation_target != expected_target
                {
                    return;
                }
                shell.apply_right_panel_command(command, text.as_deref(), window, cx);
                if let Some(focus) = focus {
                    if shell.state.right_panel.diff.annotation_target.is_some() {
                        soxu_ui::popup::focus_after_layout(focus, window);
                    } else {
                        shell.diff_focus.focus(window, cx);
                    }
                }
            });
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.annotation_subscription.get_or_insert_with(|| {
            cx.subscribe_in(
                &self.annotation_field,
                window,
                |this, _, event: &TextInputEvent, window, cx| {
                    let command = match event {
                        TextInputEvent::Submitted => RightPanelCommand::CommitAnnotationDraft,
                        TextInputEvent::Cancelled => RightPanelCommand::CancelAnnotationDraft,
                        TextInputEvent::Changed => return,
                    };
                    this.send_panel_command(command, window, cx);
                },
            )
        });
        #[cfg(test)]
        soxu_ui::redraw::drawing(cx.entity_id());
        let current = &self.scrolls[usize::from(self.drawer)];
        let scrolls = ScrollSet {
            diff_list: &current.diff_list,
            diff_patch: &current.diff_patch,
            files: &current.files,
            scripts: &current.scripts,
            terminal: &current.terminal,
        };
        div()
            .id("right-panel")
            .debug_selector(|| "right-panel".into())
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
                    // 已由子控件取得的真实焦点无需交回面板根。
                    if !this.focus.contains_focused(window, cx) {
                        this.focus.focus(window, cx);
                    }
                }),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() || event.keystroke.key != "escape" {
                    return;
                }
                if this.state.active == crate::right_panel::RightPanelTab::Diff
                    && this.state.diff.annotation_target.is_some()
                {
                    this.send_panel_command(RightPanelCommand::CancelAnnotationDraft, window, cx);
                } else if this.state.review_full_width && this.state.filter_focus.is_none() {
                    this.send_panel_command(RightPanelCommand::ToggleReviewFullWidth, window, cx);
                    // `Esc` 退出全宽后把焦点收回右栏根，避免光标留在已移位的旧控件。
                    this.focus.focus(window, cx);
                } else {
                    return;
                }
                cx.stop_propagation();
            }))
            .child(right_panel::render(
                &self.state,
                &self.palette,
                self.width,
                self.drawer,
                self.filters.each_ref(),
                &self.annotation_field,
                self.terminal_gate,
                &self.terminal_focus,
                &scrolls,
                cx,
            ))
    }
}

impl WorkbenchShell {
    /// 右栏自有的呈现命令落位点（`WAVE-E1-DECISION-1` 批准的零入侵通道）。
    ///
    /// 只处理「右栏呈现状态」：全宽审阅、基准下拉、行级批注与产物选中。
    /// 任何需要业务副作用的事情仍然走 [`WorkbenchAction`]，这里不复制 reducer 逻辑。
    /// `annotation_text` 仅在提交批注时携带输入框正文（由视图就地读取）。
    pub(super) fn apply_right_panel_command(
        &mut self,
        command: RightPanelCommand,
        annotation_text: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            RightPanelCommand::ToggleReviewFullWidth => {
                self.state.right_panel.toggle_review_full_width();
                cx.notify();
            }
            RightPanelCommand::SetDiffBaseMenu(open) => {
                self.state.right_panel.diff.base_menu_open = open;
                cx.notify();
            }
            RightPanelCommand::SelectDiffBase(base) => {
                self.state.right_panel.diff.select_base(base);
                let checkpoint = match &self.state.right_panel.diff.base {
                    crate::right_panel::DiffBase::Checkpoint(id) => Some(id.clone()),
                    _ => None,
                };
                // 换基准必须重取：旧清单属于旧基准，不得继续展示。
                self.dispatch_workbench(WorkbenchAction::RetryDiff, window, cx);
                if let Some(from) = checkpoint {
                    // 检查点对比以「最新检查点」为终点；选中项就是最新时改看它到上一检查点。
                    let mut candidates: Vec<(u32, String)> = self
                        .state
                        .right_panel
                        .diff
                        .checkpoints
                        .iter()
                        .map(|candidate| (candidate.turn_index, candidate.id.clone()))
                        .collect();
                    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.0));
                    let to = candidates
                        .iter()
                        .map(|(_, id)| id.clone())
                        .find(|id| id != &from);
                    if let Some(to) = to {
                        self.request_checkpoint_compare(from, to, cx);
                    }
                }
            }
            RightPanelCommand::ToggleAnnotationDraft(target) => {
                self.state.right_panel.diff.toggle_annotation_target(target);
                cx.notify();
            }
            RightPanelCommand::CommitAnnotationDraft => {
                let text = annotation_text.unwrap_or_default();
                let attached = self.state.right_panel.diff.commit_annotation(text);
                if let Some(annotation) = attached {
                    let anchor = annotation.key.anchor();
                    let formatted = format!("{anchor}\n{}", annotation.text);
                    self.composer.update(cx, |composer, cx| {
                        composer.append_quote(&formatted, window, cx);
                    });
                    self.toasts_push(
                        ToastLevel::Info,
                        copy::ANN_CONFIRMED.to_owned(),
                        Some(anchor),
                        cx,
                    );
                }
                self.diff_focus.focus(window, cx);
                cx.notify();
            }
            RightPanelCommand::CancelAnnotationDraft => {
                self.state.right_panel.diff.cancel_annotation();
                self.diff_focus.focus(window, cx);
                cx.notify();
            }
            RightPanelCommand::RemoveAnnotation(key) => {
                self.state.right_panel.diff.remove_annotation(&key);
                cx.notify();
            }
            RightPanelCommand::SelectArtifact(index) => {
                self.state.right_panel.artifact.select(index);
                cx.notify();
            }
            RightPanelCommand::RetryCheckpoints => {
                self.request_checkpoints(cx);
            }
            RightPanelCommand::RetryCheckpointCompare => {
                if let Some((from, to)) = self.state.right_panel.diff.compare_request.clone() {
                    self.request_checkpoint_compare(from, to, cx);
                }
            }
            RightPanelCommand::CopyArtifact => {
                if let Some(body) = self.state.right_panel.artifact.selected_body() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(body.to_owned()));
                    self.toasts_push(ToastLevel::Info, copy::ART_COPIED.to_owned(), None, cx);
                }
                cx.notify();
            }
        }
    }
}

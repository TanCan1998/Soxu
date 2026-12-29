//! 键盘捕获与快捷键裁决。

use super::*;

impl WorkbenchShell {
    /// 覆盖层列表导航键：只有对应覆盖层打开时才产出动作（否则放行给全局键位）。
    ///
    /// `composing` 取自当前持有焦点的输入框：IME 组合期的 `↑↓` 属于候选窗选词，
    /// 不能被列表导航吞掉。
    pub(super) fn overlay_nav_action(
        &self,
        keystroke: &gpui::Keystroke,
        cx: &App,
    ) -> Option<WorkbenchAction> {
        if self.state.overlay.palette().is_open() {
            let composing = self.search_field.read(cx).is_composing();
            return crate::ui::keyboard::palette_action(keystroke, true, composing);
        }
        if self.state.overlay.settings().is_open() {
            let composing = self.settings_field.read(cx).is_composing();
            return crate::ui::keyboard::settings_action(keystroke, true, composing);
        }
        None
    }

    /// 全局键位：覆盖层先裁决，再走 `WorkbenchGlobal`。
    pub(super) fn on_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &event.keystroke;
        if self.overlay_host.read(cx).onboarding_visible() {
            // 子控件先处理输入与激活键。冒泡至壳层时只接管引导键和工作台快捷键。
            match workbench_shortcut(keystroke, cx) {
                Some(WorkbenchAction::Escape) => {
                    if !self.composer.read(cx).is_composing(window, cx) {
                        self.onboarding_skip(window, cx);
                        cx.stop_propagation();
                    }
                }
                Some(_) => cx.stop_propagation(),
                None if is_tab_navigation(keystroke) => {
                    let scope = self.overlay_host.read(cx).onboarding_focus().clone();
                    soxu_ui::keynav::step_within(&scope, !keystroke.modifiers.shift, window, cx);
                    cx.stop_propagation();
                }
                None => {}
            }
            return;
        }
        if self.schedule_panel.is_some() {
            if keystroke.key == "escape" && !keystroke.modifiers.modified() {
                self.close_schedules(window, cx);
                cx.stop_propagation();
                return;
            }
            // 调度表单里的真实输入框持焦时必须放行字符键，让 GPUI 的文本输入
            // handler 收到平台输入；若在根节点无条件 stop_propagation，普通字符
            // 会在 KeyDown 阶段被吞掉，输入框看起来聚焦却打不出字。
            let (name, value, agent, prompt) = self.overlay_host.read(cx).schedule_fields();
            let field_focused = [name, value, agent, prompt]
                .iter()
                .any(|field| field.read(cx).focus_handle(cx).is_focused(window));
            if field_focused {
                return;
            }
            cx.stop_propagation();
            return;
        }
        // 第一优先：覆盖层列表导航（`↑↓` / `Ctrl+P` / `Ctrl+N` / `⇥` / `⇧⇥`）。
        // 输入框只消费文本键，这些键冒泡到这里才被裁决（对照 padu 的
        // `CommandPalette > TextInput` 键位上下文）。
        if let Some(action) = self.overlay_nav_action(keystroke, cx) {
            self.dispatch_workbench(action, window, cx);
            cx.stop_propagation();
            return;
        }
        // 第二优先：终端键位。终端页签里的方向键/Ctrl 组合/Esc 都属于 PTY，
        // 不是页签导航或全局停止。仅当终端持焦且没有更高优先级弹窗/IME 组合时接管；
        // 退出终端焦点走可发现的 `Shift+Tab`（见右下角提示与无障碍标签）。
        let terminal_owns_keys = self.terminal_accepts_keys()
            && self
                .right_panel
                .read(cx)
                .terminal_focus()
                .is_focused(window)
            && !self.state.overlay.modal_open()
            && !self.state.overlay.palette().is_open()
            && !self.state.overlay.settings().is_open()
            && !self.state.inbox_open
            && !self.composer.read(cx).is_composing(window, cx);
        if terminal_owns_keys
            && !(keystroke.key == "tab" && keystroke.modifiers.modified())
            && let Some(action) = crate::ui::keyboard::terminal_action(keystroke, false)
        {
            // Esc 与普通键一样只向 PTY 发送一次，不落回全局 Escape/StopTurn。
            self.dispatch_workbench(WorkbenchAction::TerminalKey(action), window, cx);
            cx.stop_propagation();
            return;
        }
        // 第三优先：右栏键位。只有在焦点确实落在右栏（含 `/` 过滤框）时才裁决，
        // 否则输入舱里的 `←/→` 会被错误地当成页签切换。
        use crate::right_panel::FilterFocus;
        let panel = &self.state.right_panel;
        let focused_filter = panel.filter_target().and_then(|target| {
            let field = match target {
                FilterFocus::Diff => &self.diff_filter_field,
                FilterFocus::Files => &self.file_filter_field,
                FilterFocus::Scripts => &self.scripts_filter_field,
            }
            .read(cx);
            field.focus_handle(cx).is_focused(window).then_some(field)
        });
        if self.diff_focus.contains_focused(window, cx)
            && !focused_filter.is_some_and(FilterField::is_composing)
            && let Some(action) = crate::ui::keyboard::right_panel_action(
                keystroke,
                panel.active,
                focused_filter.is_some(),
            )
        {
            self.dispatch_workbench(action, window, cx);
            cx.stop_propagation();
            return;
        }
        let picker = picker_shortcut(keystroke, cx);
        if let Some(picker) = picker
            && !self.composer.read(cx).is_composing(window, cx)
            && !self.state.any_overlay_open()
            && !self.state.inbox_open
        {
            self.composer.update(cx, |composer, cx| match picker {
                PickerShortcut::Agent => composer.focus_agent_picker(window, cx),
                PickerShortcut::Model => composer.focus_model_picker(window, cx),
            });
            cx.stop_propagation();
            return;
        }
        let action = workbench_shortcut(keystroke, cx);
        if matches!(
            action,
            Some(WorkbenchAction::OpenSearch | WorkbenchAction::OpenSettings)
        ) && !self.state.any_overlay_open()
        {
            self.overlay_trigger = window.focused(cx).filter(|focus| focus != &self.root_focus);
        }
        if matches!(action, Some(WorkbenchAction::CreateQuickChat)) && self.state.any_overlay_open()
        {
            cx.stop_propagation();
            return;
        }
        if matches!(action, Some(WorkbenchAction::Escape))
            && self.composer.read(cx).is_composing(window, cx)
        {
            return;
        }
        if let Some(action) = action {
            self.dispatch_workbench(action, window, cx);
            cx.stop_propagation();
        } else if is_tab_navigation(keystroke) {
            let backwards = keystroke.modifiers.shift;
            let overlay = &self.state.overlay;
            let drawer_scope = if overlay.modal_open() || overlay.palette().is_open() {
                None
            } else if overlay.right_drawer_open() {
                Some(&self.diff_focus)
            } else if overlay.left_drawer_open() {
                Some(&self.left_drawer_focus)
            } else {
                None
            };
            if let Some(scope) = drawer_scope {
                soxu_ui::keynav::step_within(scope, !backwards, window, cx);
            } else if backwards {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
        }
    }
}

fn is_tab_navigation(keystroke: &gpui::Keystroke) -> bool {
    // 只允许 `Shift` 作为 Tab 导航的修饰键，其余修饰键交给快捷键裁决。
    let modifiers = keystroke.modifiers;
    keystroke.key == "tab"
        && !modifiers.control
        && !modifiers.alt
        && !modifiers.platform
        && !modifiers.function
}

pub(super) enum PickerShortcut {
    Agent,
    Model,
}

pub(super) fn picker_shortcut(keystroke: &gpui::Keystroke, cx: &App) -> Option<PickerShortcut> {
    let modifiers = keystroke.modifiers;
    // 只接受精确的「主修饰键 + Shift」两键组合：额外 Alt/Ctrl/Fn 一律不匹配。
    let secondary_shift = modifiers.secondary(cx)
        && modifiers.shift
        && modifiers.number_of_modifiers() == 2
        && !modifiers.alt
        && !modifiers.function;
    if !secondary_shift {
        return None;
    }
    match keystroke.key.as_str() {
        "a" => Some(PickerShortcut::Agent),
        "m" => Some(PickerShortcut::Model),
        _ => None,
    }
}

pub(super) fn workbench_shortcut(keystroke: &gpui::Keystroke, cx: &App) -> Option<WorkbenchAction> {
    let modifiers = keystroke.modifiers;
    let secondary = modifiers.secondary(cx) && modifiers.number_of_modifiers() == 1;
    match (secondary, keystroke.key.as_str()) {
        (true, "k") => Some(WorkbenchAction::OpenSearch),
        _ if crate::settings::is_recorded_search_chord(keystroke, cx) => {
            Some(WorkbenchAction::OpenSearch)
        }
        (true, "b") => Some(WorkbenchAction::ToggleSidebar),
        (true, "j") => Some(WorkbenchAction::ToggleInspector),
        (true, ",") => Some(WorkbenchAction::OpenSettings),
        (true, "w") => Some(WorkbenchAction::CloseActiveTab),
        (true, "n") => Some(WorkbenchAction::CreateQuickChat),
        (true, "pagedown") => Some(WorkbenchAction::CycleTab(1)),
        (true, "pageup") => Some(WorkbenchAction::CycleTab(-1)),
        (false, "escape") if !modifiers.modified() => Some(WorkbenchAction::Escape),
        _ => None,
    }
}

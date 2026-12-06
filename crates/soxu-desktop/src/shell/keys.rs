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
        if self.schedule_panel.is_some() {
            if keystroke.key == "escape" && !keystroke.modifiers.modified() {
                self.close_schedules(window, cx);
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
        // 第二优先：终端键位。终端页签里的方向键/Ctrl 组合属于 PTY，不是页签导航。
        if self.terminal_accepts_keys()
            && self
                .right_panel
                .read(cx)
                .terminal_focus()
                .is_focused(window)
        {
            if keystroke.key == "escape" && !keystroke.modifiers.modified() {
                self.diff_focus.focus(window, cx);
                cx.stop_propagation();
                return;
            }
            if !(keystroke.key == "tab" && keystroke.modifiers.modified())
                && let Some(action) = crate::ui::keyboard::terminal_action(keystroke, false)
            {
                self.dispatch_workbench(WorkbenchAction::TerminalKey(action), window, cx);
                cx.stop_propagation();
                return;
            }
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
        let modifiers = keystroke.modifiers;
        let secondary = modifiers.secondary(cx) && modifiers.number_of_modifiers() == 1;
        let action = match (secondary, keystroke.key.as_str()) {
            (true, "k") => Some(WorkbenchAction::OpenSearch),
            _ if crate::settings::is_recorded_search_chord(keystroke, cx) => {
                Some(WorkbenchAction::OpenSearch)
            }
            (true, "b") => Some(WorkbenchAction::ToggleSidebar),
            (true, "j") => Some(WorkbenchAction::ToggleInspector),
            (true, ",") => Some(WorkbenchAction::OpenSettings),
            (true, "w") => Some(WorkbenchAction::CloseActiveTab),
            (true, "pagedown") => Some(WorkbenchAction::CycleTab(1)),
            (true, "pageup") => Some(WorkbenchAction::CycleTab(-1)),
            (false, "escape") if !modifiers.modified() => Some(WorkbenchAction::Escape),
            _ => None,
        };
        if matches!(action, Some(WorkbenchAction::Escape))
            && self.composer.read(cx).is_composing(window, cx)
        {
            return;
        }
        if let Some(action) = action {
            self.dispatch_workbench(action, window, cx);
            cx.stop_propagation();
        } else if keystroke.key == "tab"
            && !(gpui::Modifiers {
                shift: false,
                ..modifiers
            })
            .modified()
        {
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
                soxu_ui::keynav::step_within(scope, !modifiers.shift, window, cx);
            } else if modifiers.shift {
                window.focus_prev(cx);
            } else {
                window.focus_next(cx);
            }
            cx.stop_propagation();
        }
    }
}

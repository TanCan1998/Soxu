//! 输入舱按键裁决、提交路径与复用的可聚焦控制装配。
//!
//! 键盘语义（`pages/02` §2 三态投递契约）：
//! - `Enter` 提交 / `Shift+Enter` 换行 / `Ctrl+Enter` 热纠偏 /
//!   `Ctrl+Shift+Enter` 排队 / `Alt+Enter` 打断重发 / `Alt+P` 循环权限；
//! - IME 组合期一律不裁决 `Enter`、`Shift+Enter`、`Esc`；
//! - 补全打开时 `Enter`/`Tab` 先确认候选，`↑`/`↓` 移动，`Esc` 关闭。

use gpui::{
    App, ClickEvent, Context, Div, FocusHandle, KeyDownEvent, Stateful, Window, prelude::*,
};

use super::ComposerView;
use super::{ComposerEvent, ComposerMenu, support};
use crate::composer::autocomplete::{self as autocomplete_model, Autocomplete, AutocompleteKind};
use crate::composer::keys::{
    KeyOutcome, KeyStroke, SubmitIntent, resolve_with_behavior as resolve_key_with_behavior,
};
use crate::composer::permission::CycleDirection;
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;

impl ComposerView {
    /// 判断当前是否处于输入法组合态（组合期不裁决回车）。
    pub(crate) fn composing(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.editor().update(cx, |editor, cx| {
            gpui::EntityInputHandler::marked_text_range(editor, window, cx).is_some()
        })
    }

    pub(crate) fn on_input_press_enter(
        &mut self,
        secondary: bool,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.composing(window, cx) {
            return;
        }
        // `Ctrl/Cmd+Enter` 由捕获层 `handle_capture_key` 统一裁决（需要区分
        // Ctrl+Shift / Alt 组合）；输入器此时仍会上报 `secondary=true` 的
        // `PressEnter`，必须丢弃，否则同一次按键会发出两条 `submit_turn`。
        if secondary {
            return;
        }
        let alt = window.modifiers().alt;
        // `#` 空态只是说明块：不得吞掉 `Enter`，必须放行到提交流程。
        if self
            .autocomplete
            .as_ref()
            .is_some_and(|auto| auto.is_selectable())
            && !secondary
            && !shift
            && !alt
        {
            self.apply_autocomplete(window, cx);
            return;
        }
        if shift && !secondary && !alt {
            return;
        }
        let stroke = KeyStroke {
            key: crate::composer::keys::ComposerKey::Enter,
            shift,
            ctrl_or_cmd: secondary,
            alt,
            ime_composing: false,
        };
        self.submit_from_stroke(&stroke, cx);
    }

    pub(crate) fn submit_from_stroke(&mut self, stroke: &KeyStroke, cx: &mut Context<Self>) {
        if self.can_submit_quick_chat() {
            let text = self.draft_text(cx);
            if matches!(
                resolve_key_with_behavior(
                    stroke,
                    soxu_protocol::TurnLifecycleState::Idle,
                    text.trim().is_empty(),
                    soxu_protocol::ActiveTurnBehavior::Queue,
                ),
                KeyOutcome::Submit(_)
            ) {
                self.emit_quick_chat_submit(text, cx);
            }
            return;
        }
        let Some(session) = self.current_session() else {
            cx.emit(ComposerEvent::Notice {
                message: support::status_no_session(),
            });
            return;
        };
        let lifecycle = session.lifecycle;
        let behavior = session.behavior;
        let text = self.editor().read(cx).value().to_string();
        let outcome =
            resolve_key_with_behavior(stroke, lifecycle, text.trim().is_empty(), behavior);
        match outcome {
            KeyOutcome::Submit(intent) => self.emit_submit(intent, text, cx),
            KeyOutcome::InsertNewline | KeyOutcome::ConsumedByIme | KeyOutcome::Ignored => {}
        }
    }

    pub(crate) fn can_submit_quick_chat(&self) -> bool {
        self.active_session.is_none() && self.allow_quick_chat_submit
    }

    pub(crate) fn emit_quick_chat_submit(&mut self, text: String, cx: &mut Context<Self>) {
        if text.trim().is_empty() || self.editor().read(cx).marked_text_range(cx).is_some() {
            return;
        }
        if !Self::can_send_connected(self.connected(), cx) {
            return;
        }
        if self.autocomplete.take().is_some() {
            cx.notify();
        }
        cx.emit(ComposerEvent::SubmitQuickChat {
            text,
            chips: self.sessionless_chips.iter().cloned().collect(),
        });
    }

    pub(crate) fn emit_submit(
        &mut self,
        intent: SubmitIntent,
        text: String,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.active_session.clone() else {
            cx.emit(ComposerEvent::Notice {
                message: support::status_no_session(),
            });
            return;
        };
        if text.trim().is_empty() {
            // 停止语义只属于运行中空草稿的主发送/停止键；Enter 快捷键不得在此误触发停止。
            return;
        }
        let Some(session) = self.sessions.get_mut(&session_id) else {
            return;
        };
        if session.lifecycle == soxu_protocol::TurnLifecycleState::Preparing {
            self.set_inline_status_source(false, support::status_preparing_source(), cx);
            return;
        }
        if !Self::can_send_connected(self.connected, cx) {
            return;
        }
        let behavior = if session.lifecycle == soxu_protocol::TurnLifecycleState::Running {
            intent.behavior().unwrap_or(session.behavior)
        } else {
            soxu_protocol::ActiveTurnBehavior::Queue
        };
        session.behavior = behavior;
        let chips = session.state.chips.iter().cloned().collect::<Vec<_>>();
        let handoff = session.state.handoff.selection().cloned();
        let handoff_scope = handoff.as_ref().map(|_| session.state.handoff.scope());
        let lifecycle = session.lifecycle;
        self.autocomplete = None;
        self.set_inline_status_source(
            true,
            crate::i18n::LocalizedSource::from_localized(copy::STATUS_WAITING_ACK),
            cx,
        );
        cx.emit(ComposerEvent::Submit {
            session_id,
            text,
            chips,
            behavior,
            lifecycle,
            handoff,
            handoff_scope,
        });
    }

    pub(crate) fn can_send_connected(connected: bool, cx: &mut Context<Self>) -> bool {
        if !connected {
            cx.emit(ComposerEvent::OfflineNotice {
                message: support::status_offline_send(),
            });
        }
        connected
    }

    pub(crate) fn emit_stop(&mut self, session_id: &str, cx: &mut Context<Self>) {
        if !self.connected() {
            cx.emit(ComposerEvent::OfflineNotice {
                message: support::status_offline_stop(),
            });
            return;
        }
        cx.emit(ComposerEvent::Stop {
            session_id: session_id.to_owned(),
        });
    }

    /// `Alt+P` / 权限按钮：循环到下一档并发起能力切换。
    pub(crate) fn cycle_permission(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(session_id) = self.active_session.clone() else {
            cx.emit(ComposerEvent::Notice {
                message: support::status_no_session_permission(),
            });
            return;
        };
        if !self.connected() {
            cx.emit(ComposerEvent::OfflineNotice {
                message: support::status_offline_permission(),
            });
            return;
        }
        let Some(session) = self.sessions.get_mut(&session_id) else {
            return;
        };
        let previous = session.state.permission.current();
        let requested = session.state.permission.cycle(CycleDirection::Forward);
        let Some(agent_id) = (!session.agent_id.is_empty()).then(|| session.agent_id.clone())
        else {
            return;
        };
        let model_id = session.model_id.clone();
        let thinking = session.thinking;
        let behavior = session.behavior;
        self.switch_pending.insert(session_id.clone());
        cx.emit(ComposerEvent::SwitchPermission {
            session_id,
            previous,
            requested,
            agent_id,
            model_id,
            thinking,
            behavior,
        });
        cx.notify();
    }

    /// 确认当前选中的补全候选。
    pub(crate) fn apply_autocomplete(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // GPUI 先派发匹配的 Action，再派发键盘事件，必须在动作本身保护组合态。
        if self.editor().read(cx).marked_text_range(cx).is_some() {
            cx.propagate();
            return false;
        }
        let Some(auto) = self.autocomplete.clone() else {
            return false;
        };
        if !auto.is_selectable() {
            return false;
        }
        let Some((value, _)) = auto.rows.get(auto.selected) else {
            return false;
        };
        let value = value.clone();
        let current = self.editor().read(cx).value().to_string();
        let next = if auto.kind == AutocompleteKind::Agent {
            let Some(selection) =
                support::default_handoff_selection(&value, &self.agents, &self.models)
            else {
                self.autocomplete = None;
                self.set_inline_status_source(
                    false,
                    copy::status_handoff_no_model_source(&value),
                    cx,
                );
                return true;
            };
            self.set_handoff(
                &selection.target_agent,
                &selection.target_model,
                selection.target_thinking,
                cx,
            );
            autocomplete_model::remove_last_token(&current)
        } else {
            let Some(next) = autocomplete_model::replace_last_token(&current, auto.kind, &value)
            else {
                return false;
            };
            next
        };
        self.editor().update(cx, |editor, cx| {
            editor.set_value(next.clone(), window, cx);
        });
        if let Some(session) = self.current_session_mut() {
            session.state.set_draft(next);
        } else {
            self.sessionless_draft = next;
        }
        self.autocomplete = None;
        cx.notify();
        true
    }

    pub(crate) fn move_autocomplete(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.editor().read(cx).marked_text_range(cx).is_some() {
            cx.propagate();
            return;
        }
        let Some(Autocomplete {
            selected,
            rows,
            kind,
            ..
        }) = self.autocomplete.as_mut()
        else {
            return;
        };
        *selected = autocomplete_model::move_selection(*selected, rows.len(), delta);
        let _ = kind;
        cx.notify();
    }

    pub(crate) fn dismiss_autocomplete(&mut self, cx: &mut Context<Self>) {
        if self.editor().read(cx).marked_text_range(cx).is_some() {
            cx.propagate();
            return;
        }
        if self.autocomplete.take().is_some() {
            cx.notify();
        }
    }

    /// 捕获层按键裁决：返回 `true` 表示已消费（不再传给底层）。
    pub(crate) fn handle_capture_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let composing = self.composing(window, cx);
        if composing {
            return false;
        }
        let key = event.keystroke.key.as_str();
        if let Some(stroke) = ctrl_shift_enter_stroke(&event.keystroke, cx) {
            self.submit_from_stroke(&stroke, cx);
            return true;
        }
        if let Some(stroke) = ctrl_enter_stroke(&event.keystroke, cx) {
            self.submit_from_stroke(&stroke, cx);
            return true;
        }
        if let Some(stroke) = interrupt_enter_stroke(&event.keystroke) {
            self.submit_from_stroke(&stroke, cx);
            return true;
        }
        if key == "escape" {
            return self.dismiss_visible_overlay_on_escape(window, cx);
        }
        if key == "p" && event.keystroke.modifiers.alt {
            self.cycle_permission(window, cx);
            return true;
        }
        false
    }

    fn dismiss_visible_overlay_on_escape(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let focused_in_overlay = window
            .context_stack()
            .iter()
            .any(|ctx| ctx.contains(super::overlays::OVERLAY_KEY_CONTEXT));
        if self.autocomplete.is_some() {
            self.autocomplete = None;
            if focused_in_overlay {
                self.restore_focus_or_blur(None, window, cx);
            }
            cx.notify();
            return true;
        }
        if self.menu != ComposerMenu::None {
            let menu = self.menu;
            self.menu = ComposerMenu::None;
            if focused_in_overlay {
                let trigger = (menu != ComposerMenu::Permission || !self.switch_pending())
                    .then(|| {
                        menu.trigger_control_id()
                            .and_then(|id| self.control_focuses.get(id))
                            .cloned()
                    })
                    .flatten();
                self.restore_focus_or_blur(trigger.as_ref(), window, cx);
            }
            cx.notify();
            return true;
        }
        false
    }

    fn restore_focus_or_blur(
        &self,
        preferred: Option<&FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor().read(cx).focus_handle(cx);
        let target = preferred
            .filter(|handle| handle.is_rendered(window))
            .or_else(|| editor.is_rendered(window).then_some(&editor));
        if let Some(target) = target {
            soxu_ui::popup::restore_focus(Some(target), window, cx);
        } else {
            window.blur(cx);
        }
    }

    /// 设置 `@agent` 移交目标并生成紫罗兰胶囊（替换旧移交胶囊）。
    pub(crate) fn set_handoff(
        &mut self,
        agent_id: &str,
        model_id: &str,
        thinking: Option<soxu_protocol::ThinkingEffort>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.current_session_mut() else {
            return;
        };
        session
            .state
            .handoff
            .select(soxu_protocol::HandoffSelection {
                target_agent: agent_id.to_owned(),
                target_model: model_id.to_owned(),
                target_thinking: thinking,
            });
        let previous_handoff_chips = session
            .state
            .chips
            .iter()
            .filter(|chip| matches!(chip.kind, soxu_protocol::ComposerChipKind::Handoff))
            .map(|chip| chip.id.clone())
            .collect::<Vec<_>>();
        for chip_id in previous_handoff_chips {
            session.state.chips.remove(&chip_id);
        }
        if let Some(chip) = session.state.handoff.chip("composer-handoff") {
            session.state.chips.push(chip);
        }
        self.menu = ComposerMenu::None;
        cx.notify();
    }
}

/// 回车/空格视为激活键。
pub(crate) fn is_activation_key(event: &KeyDownEvent) -> bool {
    matches!(event.keystroke.key.as_str(), "enter" | "space")
}

/// 捕获阶段识别裸 `Alt+Enter`，避免多行输入器只上报 secondary/shift 后丢失 Alt。
pub(crate) fn interrupt_enter_stroke(keystroke: &gpui::Keystroke) -> Option<KeyStroke> {
    let modifiers = keystroke.modifiers;
    (keystroke.key == "enter"
        && modifiers.alt
        && !modifiers.control
        && !modifiers.platform
        && !modifiers.shift)
        .then(KeyStroke::alt_enter)
}

/// 捕获阶段识别 `Ctrl/Cmd+Enter`（热纠偏）。
pub(crate) fn ctrl_enter_stroke(keystroke: &gpui::Keystroke, cx: &App) -> Option<KeyStroke> {
    let modifiers = keystroke.modifiers;
    (keystroke.key == "enter" && modifiers.secondary(cx) && !modifiers.shift && !modifiers.alt)
        .then(KeyStroke::ctrl_enter)
}

/// 捕获阶段识别 `Ctrl/Cmd+Shift+Enter`（排队）。
pub(crate) fn ctrl_shift_enter_stroke(keystroke: &gpui::Keystroke, cx: &App) -> Option<KeyStroke> {
    let modifiers = keystroke.modifiers;
    (keystroke.key == "enter" && modifiers.secondary(cx) && modifiers.shift && !modifiers.alt)
        .then(KeyStroke::ctrl_shift_enter)
}

/// 把一个可聚焦元素接上「点击 / Enter / Space」三种激活方式。
#[allow(clippy::too_many_arguments)]
pub(crate) fn activate_control<F>(
    element: Stateful<Div>,
    enabled: bool,
    tab_order: usize,
    focus: &FocusHandle,
    palette: &Palette,
    cx: &mut Context<ComposerView>,
    action: F,
) -> Stateful<Div>
where
    F: Fn(&mut ComposerView, &mut Window, &mut Context<ComposerView>) + Clone + 'static,
{
    let focus_ring = palette.border_focus_ring;
    // 显式 `track_focus` 不会自动把 `tab_index/tab_stop` 写回句柄，必须在跟踪前配置句柄本体，
    // 否则控件无法通过 Tab 到达。
    let tracked_focus = focus
        .clone()
        .tab_index(tab_order as isize)
        .tab_stop(enabled);
    let element = element
        .track_focus(&tracked_focus)
        .focus_visible(move |style| style.border_color(focus_ring));
    if !enabled {
        return element;
    }
    let click_action = action.clone();
    element
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            click_action(this, window, cx);
            cx.stop_propagation();
        }))
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            if is_activation_key(event) {
                action(this, window, cx);
                cx.stop_propagation();
            }
        }))
}

//! 补全确认、键盘移动与取消（从 `keys.rs` 拆出的实现段）。

use gpui::{Context, Window};

use super::ComposerView;
use super::support;
use crate::composer::autocomplete::{self as autocomplete_model, Autocomplete, AutocompleteKind};
use crate::i18n::composer_text as copy;

impl ComposerView {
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
        if auto.kind == AutocompleteKind::Hash {
            let Some(target) = auto.selected_target().cloned() else {
                return false;
            };
            let Some(chip) = super::index::chip_from_target(&target) else {
                return false;
            };
            let next = autocomplete_model::remove_last_token(&current);
            self.editor().update(cx, |editor, cx| {
                editor.set_value(next.clone(), window, cx);
            });
            if let Some(session) = self.current_session_mut() {
                session.state.set_draft(next);
            } else {
                self.sessionless_draft = next;
            }
            self.push_reference_chips(vec![chip]);
            self.autocomplete = None;
            self.clear_symbol_query(cx);
            self.set_inline_status_source(true, copy::chips_added_source(1), cx);
            cx.notify();
            return true;
        }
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
            self.clear_symbol_query(cx);
            cx.notify();
        }
    }
}

//! 时间线消息行右键上下文菜单：条目构造、浮层渲染与捕获阶段键盘导航。

use gpui::{AnyElement, App, Context, ElementId, IntoElement, SharedString, Window};
use soxu_ui::assets::Icon;
use soxu_ui::popup::{ContextMenu, MenuItem};

use crate::i18n::LocalizedStr;
use crate::theme::gpui_colors::Palette;
use crate::timeline::model::RowId;

use super::TimelineView;
use super::message_header::MessageAction;

fn context_menu_items(row_id: RowId, has_checkpoint: bool) -> Vec<MenuItem> {
    let copy_id: ElementId = format!("timeline-ctx-copy-{row_id}").into();
    let quote_id: ElementId = format!("timeline-ctx-quote-{row_id}").into();
    let jump_id: ElementId = format!("timeline-ctx-jump-{row_id}").into();
    vec![
        MenuItem::entry(copy_id, LocalizedStr::new("timeline.copy_full")).icon(Icon::Copy),
        MenuItem::entry(quote_id, LocalizedStr::new("quote.actionQuote")).icon(Icon::MessageSquare),
        MenuItem::entry(jump_id, LocalizedStr::new("timeline.jump_checkpoint"))
            .icon(Icon::GitCommitHorizontal)
            .disabled(!has_checkpoint),
    ]
}

impl TimelineView {
    /// 捕获阶段裁决消息右键菜单的键盘导航（Enter / ↑↓ / Home / End / Esc）。
    pub(super) fn handle_context_menu_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = self.extras.context_menu else {
            return false;
        };
        let Some(entities) = self.extras.context_entities.as_ref() else {
            return false;
        };
        if !entities.popup.read(cx).is_open() {
            return false;
        }
        let key = event.keystroke.key.as_str();
        if !matches!(key, "up" | "down" | "home" | "end" | "enter" | "escape") {
            return false;
        }
        let has_checkpoint = self.checkpoint_for_row(target.row_id).is_some();
        let items = context_menu_items(target.row_id, has_checkpoint);
        let menu = entities.menu.clone();
        match key {
            "escape" => {
                let popup = entities.popup.clone();
                popup.update(cx, |popup, cx| popup.begin_close(cx));
                // 保留渲染目标，等 `PopupSurface` 完成退场并在 `finish_close` 还焦。
                cx.notify();
            }
            "down" => {
                menu.update(cx, |state, cx| {
                    state.move_by(&items, 1);
                    cx.notify();
                });
            }
            "up" => {
                menu.update(cx, |state, cx| {
                    state.move_by(&items, -1);
                    cx.notify();
                });
            }
            "home" => {
                menu.update(cx, |state, cx| {
                    state.home(&items);
                    cx.notify();
                });
            }
            "end" => {
                menu.update(cx, |state, cx| {
                    state.end(&items);
                    cx.notify();
                });
            }
            "enter" => {
                let action = match menu.read(cx).active() {
                    Some(0) => Some(MessageAction::Copy),
                    Some(1) => Some(MessageAction::Quote),
                    Some(2) if has_checkpoint => Some(MessageAction::JumpCheckpoint),
                    _ => None,
                };
                if let Some(action) = action {
                    self.dispatch_message_action(target.row_id, action, cx);
                }
            }
            _ => return false,
        }
        true
    }
}

/// 渲染消息行右键上下文菜单（浮层状态由本期 `ContextMenu` 自管理）。
pub(super) fn context_menu_overlay(
    view: &mut TimelineView,
    _palette: &Palette,
    cx: &mut Context<TimelineView>,
) -> Option<AnyElement> {
    let target = view.extras.context_menu?;
    let (popup, menu_state) = {
        let entities = view.extras.context_entities.as_ref()?;
        (entities.popup.clone(), entities.menu.clone())
    };
    let (is_open, is_leaving) = {
        let state = popup.read(cx);
        (state.is_open(), state.is_leaving())
    };
    if !is_open && !is_leaving {
        view.extras.context_menu = None;
        return None;
    }
    let row_id = target.row_id;
    let has_checkpoint = view.checkpoint_for_row(row_id).is_some();
    let copy_id: ElementId = format!("timeline-ctx-copy-{row_id}").into();
    let quote_id: ElementId = format!("timeline-ctx-quote-{row_id}").into();
    let jump_id: ElementId = format!("timeline-ctx-jump-{row_id}").into();
    let items = context_menu_items(row_id, has_checkpoint);
    let weak = cx.weak_entity();
    let (copy, quote, jump) = (copy_id.clone(), quote_id.clone(), jump_id.clone());
    let on_select = move |entry: &ElementId, _window: &mut Window, cx: &mut App| {
        let action = if entry == &copy {
            Some(MessageAction::Copy)
        } else if entry == &quote {
            Some(MessageAction::Quote)
        } else if entry == &jump {
            has_checkpoint.then_some(MessageAction::JumpCheckpoint)
        } else {
            None
        };
        let Some(action) = action else { return };
        let _ = weak.update(cx, |this, cx| {
            this.dispatch_message_action(row_id, action, cx);
        });
    };
    Some(
        ContextMenu::new(
            SharedString::from(format!("timeline-context-menu-{row_id}")),
            &popup,
            &menu_state,
            items,
        )
        .at(target.position)
        .on_select(on_select)
        .debug_selector("timeline-context-menu")
        .into_any_element(),
    )
}

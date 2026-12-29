//! 选择器应用、lost-controls 提示、浮层开关与斜杠命令插入。

use std::time::Instant;

use gpui::{Context, Window};
use soxu_protocol::ThinkingEffort;

use super::support;
use super::{ComposerEvent, ComposerMenu, ComposerView};
use crate::composer::picker::{self, LOST_CONTROLS_HINT, LostControlsHint};

impl ComposerView {
    /// 一键应用选择器结果：按能力矩阵校准后发出能力切换事件。
    pub fn apply_picker(
        &mut self,
        agent_id: String,
        model_id: String,
        thinking: Option<ThinkingEffort>,
        cx: &mut Context<Self>,
    ) {
        let Some(session_id) = self.active_session.clone() else {
            cx.emit(ComposerEvent::Notice {
                message: support::status_no_session(),
            });
            return;
        };
        if !self.connected() {
            cx.emit(ComposerEvent::OfflineNotice {
                message: support::status_offline_send(),
            });
            return;
        }
        let Some(session) = self.sessions.get(&session_id) else {
            return;
        };
        let previous = session.state.permission.current();
        let behavior = session.behavior;
        let outcome = picker::reconcile(
            &self.agents,
            &self.models,
            &agent_id,
            &model_id,
            thinking,
            previous,
            behavior,
        );
        let hint = LostControlsHint::from_notices(&outcome.lost_controls, Instant::now());
        if let Some(session) = self.sessions.get_mut(&session_id) {
            session.agent_id = outcome.agent_id.clone();
            session.model_id = outcome.model.clone();
            session.thinking = outcome.thinking;
            session.behavior = outcome.behavior;
            if session.state.permission.current() != outcome.permission
                && session
                    .state
                    .permission
                    .available()
                    .contains(&outcome.permission)
            {
                session.state.permission.try_set(outcome.permission);
            }
        }
        self.set_lost_controls(hint, cx);
        self.menu = ComposerMenu::None;
        self.switch_pending.insert(session_id.clone());
        cx.emit(ComposerEvent::SwitchPermission {
            session_id,
            previous,
            requested: outcome.permission,
            agent_id: outcome.agent_id,
            model_id: outcome.model,
            thinking: outcome.thinking,
            behavior: outcome.behavior,
        });
        cx.notify();
    }

    fn set_lost_controls(&mut self, hint: Option<LostControlsHint>, cx: &mut Context<Self>) {
        self.clear_lost_controls();
        let Some(hint) = hint else { return };
        self.lost_controls = Some(hint);
        let generation = self.lost_controls_generation;
        self.lost_controls_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOST_CONTROLS_HINT).await;
            let _ = this.update(cx, |view, cx| {
                if view.lost_controls_generation == generation {
                    view.clear_lost_controls();
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn clear_lost_controls(&mut self) {
        self.lost_controls_generation = self.lost_controls_generation.wrapping_add(1);
        self.lost_controls_task = None;
        self.lost_controls = None;
    }

    /// 打开/关闭某个浮层（单活：新开即关掉其它）。
    pub(crate) fn toggle_menu(&mut self, menu: ComposerMenu, cx: &mut Context<Self>) {
        self.menu = if self.menu == menu {
            ComposerMenu::None
        } else {
            menu
        };
        cx.notify();
    }

    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu != ComposerMenu::None {
            self.menu = ComposerMenu::None;
            cx.notify();
        }
    }

    /// 切换遥测「更多统计」折叠区。
    pub(crate) fn toggle_stats_more(&mut self, cx: &mut Context<Self>) {
        self.stats_more = !self.stats_more;
        cx.notify();
    }

    /// 把内置斜杠命令插入草稿末尾（`+` 菜单快捷指令的真实落点）。
    pub(crate) fn insert_slash_command(
        &mut self,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.editor().read(cx).value().to_string();
        let next = if current.is_empty() {
            format!("{command} ")
        } else if current.ends_with(char::is_whitespace) {
            format!("{current}{command} ")
        } else {
            format!("{current} {command} ")
        };
        self.editor().update(cx, |editor, cx| {
            editor.set_value(next.clone(), window, cx);
        });
        self.on_text_changed(next, window, cx);
        self.menu = ComposerMenu::None;
        let focus = self.editor().read(cx).focus_handle(cx);
        focus.focus(window, cx);
        cx.notify();
    }
}

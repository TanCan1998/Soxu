//! `+` / 权限 / 移交三个功能菜单。
//!
//! 权限按钮与 `@` 移交始终常驻主操控行，本文件只是它们的展开面板；协议未提供的
//! 动作以禁用态呈现并给出中文说明，绝不渲染「点击后弹占位提示」的死按钮。

use gpui::{Div, SharedString, Styled, div, prelude::*, px};

use super::keys::activate_control;
use super::overlays::{agent_mark, menu_row, menu_row_with_reason, menu_shell, section_empty};
use super::render::ViewSnapshot;
use super::support;
use super::{ComposerEvent, ComposerMenu, ComposerView};
use crate::composer::{chips, picker};
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{spacing, typography};

impl ComposerView {
    pub(crate) fn menu_panel(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        match self.menu {
            ComposerMenu::Plus => self.plus_menu(palette, cx),
            ComposerMenu::Permission => self.permission_menu(snap, palette, cx),
            ComposerMenu::Handoff => self.handoff_menu(snap, palette, cx),
            _ => div(),
        }
    }

    fn plus_menu(&mut self, palette: &Palette, cx: &mut gpui::Context<Self>) -> Div {
        let mut panel = menu_shell(copy::PLUS_MENU_TITLE, palette);
        for (index, item) in chips::PLUS_MENU_ITEMS.iter().enumerate() {
            let action = item.action;
            let enabled = item.is_enabled();
            let key = item.key;
            let focus = self.focus_for(format!("plus-menu:{key}"), cx);
            let row = match item.unavailable_reason() {
                Some(reason) => {
                    let reason_text = crate::composer::text::plus_unavailable_reason(reason);
                    menu_row_with_reason(
                        format!("plus-{key}"),
                        item.label,
                        reason_text.as_ref(),
                        key,
                        palette,
                    )
                }
                None => menu_row(format!("plus-{key}"), item.label, enabled, false, palette),
            }
            .debug_selector(move || format!("plus-item:{key}"));
            panel = panel.child(activate_control(
                row,
                enabled,
                400 + index,
                &focus,
                palette,
                cx,
                move |this, window, cx| match action {
                    chips::PlusMenuAction::PickFiles => this.prompt_paths(false, window, cx),
                    chips::PlusMenuAction::PickFolder => this.prompt_paths(true, window, cx),
                    chips::PlusMenuAction::AddDiff => {
                        this.add_diff_chip(cx);
                        this.menu = ComposerMenu::None;
                        cx.notify();
                    }
                    chips::PlusMenuAction::InsertSlash(command) => {
                        this.insert_slash_command(command, window, cx);
                    }
                    chips::PlusMenuAction::Unavailable(_) => {}
                },
            ));
        }
        panel
    }

    fn permission_menu(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let mut panel = menu_shell(copy::PERMISSION_MENU_TITLE, palette);
        let switch_pending = snap.switch_pending;
        for (index, level) in snap.permission.available().iter().copied().enumerate() {
            let selected = level == snap.permission.current();
            let focus = self.focus_for(format!("permission-option:{level:?}"), cx);
            let row = menu_row(
                format!("permission-option-{level:?}"),
                support::permission_label(level),
                !switch_pending,
                selected,
                palette,
            );
            panel = panel.child(activate_control(
                row,
                !switch_pending,
                420 + index,
                &focus,
                palette,
                cx,
                move |this, _window, cx| this.request_permission(level, cx),
            ));
        }
        panel
    }

    fn handoff_menu(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let mut panel = menu_shell(copy::HANDOFF_MENU_TITLE, palette);
        let mut index_in_menu = 0usize;
        let mut any = false;
        let agents = snap.agents.clone();
        let models = snap.models.clone();
        for agent in agents.iter().filter(|agent| agent.installed) {
            if agent.supported_models.is_empty() {
                panel = panel.child(section_empty(copy::HANDOFF_NO_MODEL, palette));
                continue;
            }
            any = true;
            panel = panel.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(spacing::SPACE_1_PX))
                    .px(px(spacing::SPACE_2_PX))
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_primary)
                    .child(agent_mark(&agent.agent_id, palette))
                    .child(SharedString::from(agent.display_name.clone())),
            );
            for model_id in &agent.supported_models {
                let model_label = picker::model_label(model_id, &models);
                let efforts = models
                    .iter()
                    .find(|model| &model.model_id == model_id)
                    .map(|model| model.thinking_options.clone())
                    .unwrap_or_default();
                for choice in picker::thinking_choices(agent.supports_thinking, &efforts) {
                    let label = format!(
                        "{model_label} · {}",
                        choice.map_or(copy::HANDOFF_DEFAULT_THINKING, picker::thinking_label)
                    );
                    let agent_id = agent.agent_id.clone();
                    let model_owned = model_id.clone();
                    let focus =
                        self.focus_for(format!("handoff:{agent_id}:{model_owned}:{choice:?}"), cx);
                    let row = menu_row(
                        format!("handoff-{agent_id}-{model_owned}-{choice:?}"),
                        &label,
                        true,
                        false,
                        palette,
                    );
                    panel = panel.child(activate_control(
                        row,
                        true,
                        440 + index_in_menu,
                        &focus,
                        palette,
                        cx,
                        move |this, _window, cx| {
                            this.set_handoff(&agent_id, &model_owned, choice, cx);
                        },
                    ));
                    index_in_menu += 1;
                }
            }
        }
        if !any {
            panel = panel.child(section_empty(copy::HANDOFF_NO_AGENT, palette));
        }
        panel
    }

    fn request_permission(
        &mut self,
        level: soxu_protocol::PermissionLevel,
        cx: &mut gpui::Context<Self>,
    ) {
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
        if previous == level {
            self.menu = ComposerMenu::None;
            cx.notify();
            return;
        }
        session.state.permission.try_set(level);
        let agent_id = session.agent_id.clone();
        let model_id = session.model_id.clone();
        let thinking = session.thinking;
        let behavior = session.behavior;
        self.menu = ComposerMenu::None;
        self.switch_pending.insert(session_id.clone());
        cx.emit(ComposerEvent::SwitchPermission {
            session_id,
            previous,
            requested: level,
            agent_id,
            model_id,
            thinking,
            behavior,
        });
        cx.notify();
    }
}

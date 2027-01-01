//! 一体化 `Agent · 模型 · 思考` 选择器与 `SessionStatsPopover` 详单浮层。

use gpui::{
    Div, ElementId, ParentElement, Role, SharedString, Stateful, Styled, div, prelude::*, px,
};
use soxu_protocol::SessionTelemetryStats;
use soxu_ui::Icon;

use super::ComposerView;
use super::controls::button_base;
use super::keys::activate_control;
use super::overlays::{agent_mark, picker_empty, picker_group, picker_row};
use super::render::ViewSnapshot;
use crate::composer::{picker, spec, stats};
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::spacing;

impl ComposerView {
    /// 一体化三区选择器：原生驱动 / 模型 / 思考强度。
    pub(crate) fn picker_panel(
        &mut self,
        snap: &ViewSnapshot,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let panel = div()
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_1_PX))
            .p(px(spacing::SPACE_2_PX));

        let mut agents = picker_group(copy::PICKER_AGENT_SECTION, palette);
        let mut installed = snap
            .agents
            .iter()
            .filter(|agent| agent.installed)
            .collect::<Vec<_>>();
        installed.sort_by(|left, right| left.agent_id.cmp(&right.agent_id));
        if installed.is_empty() {
            agents = agents.child(picker_empty(copy::PICKER_NO_AGENTS, palette));
        }
        for (index, agent) in installed.iter().enumerate() {
            let selected = agent.agent_id == snap.agent_id;
            let agent_id = agent.agent_id.clone();
            let focus = self.focus_for(format!("picker-agent:{agent_id}"), cx);
            let row = picker_row(
                format!("picker-agent-{agent_id}"),
                selected,
                &agent.display_name,
                palette,
            )
            .child(agent_mark(&agent_id, palette));
            agents = agents.child(activate_control(
                row,
                true,
                600 + index,
                &focus,
                palette,
                cx,
                move |this, _window, cx| {
                    let (model, thinking) = this
                        .current_session()
                        .map_or((String::new(), None), |session| {
                            (session.model_id.clone(), session.thinking)
                        });
                    this.apply_picker(agent_id.clone(), model, thinking, cx);
                },
            ));
        }

        let mut model_options = picker_group(copy::PICKER_MODEL_SECTION, palette);
        let models = snap
            .agents
            .iter()
            .find(|agent| agent.agent_id == snap.agent_id)
            .map(|agent| agent.supported_models.clone())
            .unwrap_or_default();
        if models.is_empty() {
            model_options = model_options.child(picker_empty(copy::PICKER_NO_MODELS, palette));
        }
        for (index, model_id) in models.iter().enumerate() {
            let selected = model_id == &snap.model_id;
            let label = picker::model_label(model_id, &snap.models);
            let model_owned = model_id.clone();
            let focus = self.focus_for(format!("picker-model:{model_id}"), cx);
            let row = picker_row(
                format!("picker-model-{model_id}"),
                selected,
                &label,
                palette,
            );
            model_options = model_options.child(activate_control(
                row,
                true,
                620 + index,
                &focus,
                palette,
                cx,
                move |this, _window, cx| {
                    let (agent_id, thinking) = this
                        .current_session()
                        .map_or((String::new(), None), |session| {
                            (session.agent_id.clone(), session.thinking)
                        });
                    this.apply_picker(agent_id, model_owned.clone(), thinking, cx);
                },
            ));
        }

        let mut thinking_options = picker_group(copy::PICKER_THINKING_SECTION, palette);
        let supports_thinking = snap
            .agents
            .iter()
            .find(|agent| agent.agent_id == snap.agent_id)
            .is_some_and(|agent| agent.supports_thinking);
        let options = snap
            .models
            .iter()
            .find(|model| model.model_id == snap.model_id)
            .map(|model| model.thinking_options.clone())
            .unwrap_or_default();
        for (index, choice) in picker::thinking_choices(supports_thinking, &options)
            .into_iter()
            .enumerate()
        {
            let selected = snap.thinking == choice;
            let label = choice.map_or(copy::PICKER_DEFAULT_THINKING, picker::thinking_label);
            let focus = self.focus_for(format!("picker-thinking:{choice:?}"), cx);
            let row = picker_row(
                format!("picker-thinking-{choice:?}"),
                selected,
                label,
                palette,
            );
            thinking_options = thinking_options.child(activate_control(
                row,
                true,
                640 + index,
                &focus,
                palette,
                cx,
                move |this, _window, cx| {
                    let (agent_id, model_id) = this
                        .current_session()
                        .map_or((String::new(), String::new()), |session| {
                            (session.agent_id.clone(), session.model_id.clone())
                        });
                    this.apply_picker(agent_id, model_id, choice, cx);
                },
            ));
        }
        panel
            .child(agents)
            .child(model_options)
            .child(thinking_options)
    }

    /// 会话统计详单：主表 + 可折叠「更多统计」。
    pub(crate) fn stats_panel(
        &mut self,
        telemetry: &SessionTelemetryStats,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Stateful<Div> {
        let view = stats::telemetry_view(telemetry);
        let body = stats::stats_panel(&view, self.stats_more, palette);
        let (_, more) = view.split();
        let composition = stats::ContextComposition::from_stats(telemetry);
        let segments_bar = stats::context_composition_bar(&composition, palette);
        div()
            .id("composer-stats-content")
            .role(Role::Group)
            .aria_label(copy::STATS_TITLE)
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_1_PX))
            .p(px(spacing::SPACE_2_PX))
            .child(body)
            .child(segments_bar)
            .when(!more.is_empty(), |panel| {
                panel.child(self.stats_more_control(palette, cx))
            })
    }

    pub(super) fn stats_more_control(
        &mut self,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Stateful<Div> {
        let more_open = self.stats_more;
        let focus = self.focus_for("composer-stats-more", cx);
        let toggle = button_base(
            ElementId::Name(SharedString::from("composer-stats-more")),
            SharedString::from(if more_open {
                copy::STATS_LESS
            } else {
                copy::STATS_MORE
            }),
            true,
            palette,
            cx,
        )
        .aria_expanded(more_open)
        .justify_start()
        .w_full()
        .child(stats::stats_toggle_row(more_open, palette))
        .child(
            if more_open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            }
            .render(spec::INLINE_ICON_PX, palette.text_tertiary),
        );
        activate_control(
            toggle,
            true,
            660,
            &focus,
            palette,
            cx,
            |this, _window, cx| this.toggle_stats_more(cx),
        )
    }
}

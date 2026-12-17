//! 首次启动三步引导：真实生态探测结果 + 项目绑定入口 + 遥控/快捷键速览。
//!
//! 首启判定用与本机偏好同目录的独立 `onboarding.json`（`WAVE-E2-DECISION-1`）：
//! 协议暂未提供 `has_completed_onboarding`，迁移前只由桌面端本地持久化。

use crate::i18n::wave_e2_text as e2;
use gpui::{
    App, Div, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, px,
};
use soxu_protocol::SoxuPreferences;
use soxu_ui::components::{Badge, BadgeTone, Button, ButtonVariant};

use super::data::OverlayContext;
use super::{Hooks, note_line};
use crate::onboarding::{
    CARD_PADDING_PX, CARD_RADIUS_PX, CARD_WIDTH_PX, EcosystemSnapshot, NATIVE_CLIS,
    OnboardingSignals, OnboardingState, OnboardingStep, PAIRING_URL_PREFIX, PROMISE_BANNER,
    SHARED_TARGET_HINT, SHORTCUT_CARDS,
};
use crate::settings::onboarding_store::OnboardingStore;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

/// 引导面板状态（引导机 + 本机完成标记 + 生态快照）。
pub(in crate::shell) struct OnboardingPanel {
    state: OnboardingState,
    ecosystem: EcosystemSnapshot,
    store: OnboardingStore,
    /// 本次进程是否已经做过自动展示判定（避免反复弹窗）。
    evaluated: bool,
    /// 最近一次完成标记写入失败原因（用户可见，不静默）。
    persist_error: Option<String>,
    /// 失败原因的显式 UI 结构化来源。
    persist_error_source: Option<crate::i18n::LocalizedSource>,
}

impl Default for OnboardingPanel {
    fn default() -> Self {
        Self {
            state: OnboardingState::new(),
            ecosystem: EcosystemSnapshot::default(),
            store: OnboardingStore::new(None),
            evaluated: false,
            persist_error: None,
            persist_error_source: None,
        }
    }
}

impl OnboardingPanel {
    /// 用真实数据目录构造（`None` 表示不落盘，测试与预览路径）。
    pub(super) fn with_store(mut store: OnboardingStore) -> Self {
        store.load();
        Self {
            store,
            ..Self::default()
        }
    }

    /// 依据最新上下文刷新生态快照并做一次自动展示判定。
    pub(super) fn observe(&mut self, context: &OverlayContext, _preferences: &SoxuPreferences) {
        self.ecosystem = EcosystemSnapshot {
            magpie_managed: context.magpie_managed,
            available_clis: NATIVE_CLIS
                .into_iter()
                .filter(|cli| context.available_clis.iter().any(|id| id == cli))
                .collect(),
        };
        if self.evaluated {
            return;
        }
        self.evaluated = true;
        let signals = OnboardingSignals {
            first_run: !self.store.completed() && context.workspaces.is_empty(),
            has_completed: self.store.completed(),
            has_workspace: !context.workspaces.is_empty(),
        };
        if self.state.should_auto_present(&signals) {
            self.state.show();
        }
    }

    /// 是否展示。
    pub(super) fn is_visible(&self) -> bool {
        self.state.is_visible()
    }

    /// 重新打开（设置 → 快捷键与关于）。失败时返回可见原因。
    pub(super) fn reopen(&mut self) -> Option<String> {
        let persisted = self.store.reset();
        self.persist_error = (!persisted).then(|| e2::ONBOARDING_RESET_FAILED.to_owned());
        self.persist_error_source = (!persisted)
            .then(|| crate::i18n::LocalizedSource::from_localized(e2::ONBOARDING_RESET_FAILED));
        self.state.show();
        self.persist_error.clone()
    }

    pub(super) fn persist_error_source(&self) -> Option<crate::i18n::LocalizedSource> {
        self.persist_error_source.clone()
    }

    /// 前进一步；走到最后一步时写入完成标记，写失败时返回可见原因。
    pub(super) fn advance(&mut self) -> Option<String> {
        if self.state.complete() {
            return self.persist_completion();
        }
        self.state.advance();
        None
    }

    /// 后退一步。
    pub(super) fn retreat(&mut self) {
        self.state.retreat();
    }

    /// 跳过引导：同样写入完成标记，避免下次启动反复弹出。
    pub(super) fn skip(&mut self) -> Option<String> {
        self.state.skip();
        self.persist_completion()
    }

    /// 语言切换后就地重渲染已存储的失败原因。
    pub(super) fn relocalize(&mut self) {
        if let (Some(source), Some(error)) = (&self.persist_error_source, &mut self.persist_error) {
            *error = source.render();
        }
    }

    fn persist_completion(&mut self) -> Option<String> {
        let persisted = self.store.mark_completed();
        self.persist_error = (!persisted).then(|| e2::ONBOARDING_PERSIST_FAILED.to_owned());
        self.persist_error_source = (!persisted)
            .then(|| crate::i18n::LocalizedSource::from_localized(e2::ONBOARDING_PERSIST_FAILED));
        self.persist_error.clone()
    }
}

pub(super) fn render(
    panel: &OnboardingPanel,
    context: &OverlayContext,
    focus: &gpui::FocusHandle,
    pairing_code: Option<&str>,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    let step = panel.state.step();
    let back = hooks.run(|shell, _, cx| shell.onboarding_back(cx));
    let skip = hooks.run(|shell, window, cx| shell.onboarding_skip(window, cx));
    let card = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_4_PX))
        .w(px(CARD_WIDTH_PX))
        .p(px(CARD_PADDING_PX))
        .rounded(px(CARD_RADIUS_PX))
        .bg(palette.surface_card)
        .border_1()
        .border_color(palette.border_strong)
        .text_color(palette.text_primary)
        .child(render_progress(panel, palette))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(
                    div()
                        .debug_selector(|| {
                            format!("onboarding-step-counter:{}", panel.state.step_counter())
                        })
                        .child(panel.state.step_counter()),
                )
                .child(
                    Button::new("onboarding-skip", e2::ONBOARDING_SKIP)
                        .variant(ButtonVariant::Ghost)
                        .on_click(skip),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(spacing::SPACE_2_PX))
                .child(
                    div()
                        .text_size(px(typography::TEXT_TITLE_PX))
                        .child(step.title()),
                )
                .child(
                    div()
                        .text_size(px(typography::TEXT_CAPTION_PX))
                        .text_color(palette.text_secondary)
                        .child(step.subtitle()),
                ),
        )
        .child(render_body(
            step,
            panel,
            context,
            pairing_code,
            palette,
            hooks,
        ))
        .children(panel.persist_error.as_ref().map(|message| {
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.semantic_danger)
                .child(message.clone())
        }))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .child(if step.previous().is_some() {
                    Button::new("onboarding-back", e2::ONBOARDING_PREVIOUS)
                        .variant(ButtonVariant::Ghost)
                        .on_click(back)
                        .into_any_element()
                } else {
                    div().into_any_element()
                })
                .child(PrimaryButton {
                    label: step.primary_action(),
                    hooks: hooks.clone(),
                }),
        );
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(palette.surface_scrim)
        .occlude()
        .track_focus(focus)
        .tab_group()
        .debug_selector(|| "onboarding-scrim".into())
        .child(card)
}

#[derive(gpui::IntoElement)]
struct PrimaryButton {
    label: crate::i18n::LocalizedStr,
    hooks: Hooks,
}

impl RenderOnce for PrimaryButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window.use_keyed_state("onboarding-primary-focus", cx, |window, cx| {
            let focus = cx.focus_handle();
            soxu_ui::popup::focus_after_layout(focus.clone(), window);
            focus
        });
        Button::new("onboarding-next", self.label)
            .focus(focus.read(cx).clone())
            .on_click(
                self.hooks
                    .run(|shell, window, cx| shell.onboarding_next(window, cx)),
            )
    }
}

fn render_progress(panel: &OnboardingPanel, palette: &Palette) -> Div {
    let filled = panel.state.progress_filled();
    let mut row = div()
        .flex()
        .flex_row()
        .gap(px(spacing::SPACE_1_PX))
        .h(px(spacing::SPACE_1_PX));
    for index in 0..panel.state.progress_total() {
        row = row.child(
            div()
                .flex_1()
                .h(px(spacing::SPACE_1_PX))
                .rounded(px(radius::RADIUS_PILL_PX))
                .bg(if index < filled {
                    palette.semantic_accent
                } else {
                    palette.surface_control
                }),
        );
    }
    row
}

fn render_body(
    step: OnboardingStep,
    panel: &OnboardingPanel,
    context: &OverlayContext,
    pairing_code: Option<&str>,
    palette: &Palette,
    hooks: &Hooks,
) -> Div {
    match step {
        OnboardingStep::Ecosystem => render_ecosystem(panel, palette),
        OnboardingStep::Project => render_project(context, palette, hooks),
        OnboardingStep::Pairing => render_pairing(pairing_code, palette),
    }
}

fn render_ecosystem(panel: &OnboardingPanel, palette: &Palette) -> Div {
    let magpie = panel.ecosystem.magpie();
    let mut column = div().flex().flex_col().gap(px(spacing::SPACE_2_PX));
    column = column.child(Badge::new(
        match magpie {
            crate::onboarding::MagpieStatus::Managed => e2::ONBOARDING_MAGPIE,
            crate::onboarding::MagpieStatus::StandaloneNative => e2::ONBOARDING_STANDALONE,
        },
        match magpie {
            crate::onboarding::MagpieStatus::Managed => BadgeTone::Accent,
            crate::onboarding::MagpieStatus::StandaloneNative => BadgeTone::Neutral,
        },
    ));
    let clis = panel.ecosystem.clis_in_order();
    if clis.is_empty() {
        column = column.child(note_line(e2::ONBOARDING_CLI_EMPTY, palette));
    } else {
        let mut row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .gap(px(spacing::SPACE_1_PX));
        for cli in clis {
            row = row.child(Badge::new(cli, BadgeTone::Success));
        }
        column = column.child(row);
    }
    column.child(
        div()
            .p(px(spacing::SPACE_3_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .bg(palette.interaction_selection)
            .text_size(px(typography::TEXT_CAPTION_PX))
            .child(PROMISE_BANNER),
    )
}

fn render_project(context: &OverlayContext, palette: &Palette, hooks: &Hooks) -> Div {
    let mut column = div().flex().flex_col().gap(px(spacing::SPACE_2_PX));
    if context.workspaces.is_empty() {
        column = column.child(note_line(e2::ONBOARDING_PROJECT_HINT, palette));
        let actions = hooks.chrome().clone();
        column = column.child(
            Button::new("onboarding-project-pick", e2::ONBOARDING_PROJECT_PICK).on_click(
                move |window, cx| {
                    actions.send(crate::ui::state::WorkbenchAction::OpenWorkspace, window, cx)
                },
            ),
        );
        // 克隆与初始化当前协议没有对应 RPC：诚实置灰并给出原因，不造假入口。
        column = column
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(spacing::SPACE_1_PX))
                    .child(
                        Button::new("onboarding-project-clone", e2::ONBOARDING_PROJECT_CLONE)
                            .variant(ButtonVariant::Ghost)
                            .disabled(true),
                    )
                    .child(
                        Button::new("onboarding-project-init", e2::ONBOARDING_PROJECT_INIT)
                            .variant(ButtonVariant::Ghost)
                            .disabled(true),
                    ),
            )
            .child(note_line(e2::ONBOARDING_PROJECT_UNAVAILABLE, palette));
    } else {
        for workspace in context.workspaces.iter().take(4) {
            column = column.child(
                div()
                    .flex()
                    .flex_col()
                    .px(px(spacing::SPACE_3_PX))
                    .py(px(spacing::SPACE_2_PX))
                    .rounded(px(radius::RADIUS_SM_PX))
                    .bg(palette.surface_card_muted)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .child(
                        div()
                            .text_size(px(typography::TEXT_CAPTION_PX))
                            .text_color(palette.text_primary)
                            .child(SharedString::from(format!(
                                "{} · {}",
                                workspace.project, workspace.branch
                            ))),
                    )
                    .child(
                        div()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(palette.text_tertiary)
                            .child(workspace.path.clone()),
                    ),
            );
        }
    }
    column.child(note_line(SHARED_TARGET_HINT, palette))
}

fn render_pairing(pairing_code: Option<&str>, palette: &Palette) -> Div {
    let column = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .child(
            div()
                .p(px(spacing::SPACE_3_PX))
                .rounded(px(radius::RADIUS_XS_PX))
                .bg(palette.surface_terminal)
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_code)
                .child(PAIRING_URL_PREFIX),
        )
        .child(note_line(
            match pairing_code {
                Some(code) => e2::onboarding_pairing_code(code),
                None => e2::ONBOARDING_PAIRING_CODE_EMPTY.to_owned(),
            },
            palette,
        ))
        .child(note_line(e2::ONBOARDING_PAIRING_HINT, palette));
    let mut row = div().flex().flex_row().gap(px(spacing::SPACE_1_PX));
    for (chord, label) in SHORTCUT_CARDS {
        let chord_label = if cfg!(target_os = "macos") {
            chord.to_owned()
        } else {
            chord.replace('⌘', "Ctrl+").replace('⏎', "Enter")
        };
        let chord_selector = format!("onboarding-chord:{chord_label}");
        row = row.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(spacing::SPACE_HALF_PX))
                .px(px(spacing::SPACE_2_PX))
                .py(px(spacing::SPACE_1_PX))
                .rounded(px(radius::RADIUS_XS_PX))
                .bg(palette.surface_card_muted)
                .child(
                    div()
                        .debug_selector(move || chord_selector)
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_primary)
                        .child(chord_label),
                )
                .child(
                    div()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(label),
                ),
        );
    }
    column.child(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{lookup_str, set_runtime_locale};

    #[test]
    fn reopen_and_completion_failures_carry_and_refresh_structured_sources() {
        set_runtime_locale("zh-CN");
        let mut panel = OnboardingPanel::with_store(OnboardingStore::new(None));
        let error = panel.reopen().expect("无目录时重开必须报错");
        assert_eq!(error, e2::ONBOARDING_RESET_FAILED.text());
        assert_eq!(
            panel.persist_error_source(),
            Some(crate::i18n::LocalizedSource::from_localized(
                e2::ONBOARDING_RESET_FAILED
            ))
        );
        let mut persisted = OnboardingPanel::with_store(OnboardingStore::in_memory());
        assert_eq!(persisted.reopen(), None);
        assert!(persisted.persist_error.is_none());
        assert!(persisted.persist_error_source().is_none());

        set_runtime_locale("en-US");
        panel.relocalize();
        assert_eq!(
            panel.persist_error.as_deref(),
            Some(lookup_str("en-US", "legacy.e2.onboarding_reset_failed").expect("英文重置失败"))
        );
        assert!(
            !panel
                .persist_error
                .as_deref()
                .unwrap_or_default()
                .chars()
                .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}'))
        );
        set_runtime_locale("zh-TW");
        panel.relocalize();
        assert_eq!(
            panel.persist_error.as_deref(),
            Some(lookup_str("zh-TW", "legacy.e2.onboarding_reset_failed").expect("繁体重置失败"))
        );
        assert!(
            !panel
                .persist_error
                .as_deref()
                .unwrap_or_default()
                .contains("引导"),
            "zh-TW 不得残留简体文案"
        );

        let mut completion = OnboardingPanel::with_store(OnboardingStore::new(None));
        let error = completion.skip().expect("无法落盘完成标记时必须报错");
        assert_eq!(error, e2::ONBOARDING_PERSIST_FAILED.text());
        assert_eq!(
            completion.persist_error_source(),
            Some(crate::i18n::LocalizedSource::from_localized(
                e2::ONBOARDING_PERSIST_FAILED
            ))
        );
        set_runtime_locale("en-US");
        completion.relocalize();
        assert_eq!(
            completion.persist_error.as_deref(),
            Some(lookup_str("en-US", "legacy.e2.onboarding_persist_failed").expect("英文落盘失败"))
        );
        set_runtime_locale("zh-CN");
    }
}

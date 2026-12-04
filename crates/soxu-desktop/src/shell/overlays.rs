//! 浮层只消费当前打开的域和可见 Toast；关闭时由壳层卸载其元素。

use gpui::{
    Context, Entity, Focusable, IntoElement, ParentElement, Render, SharedString, Styled, Window,
    div, prelude::*, px,
};
use soxu_ui::Icon;
use soxu_ui::components::{Button, ButtonVariant, Dialog, IconButton, Keycap, Toast};

use super::chrome::ChromeActions;
use crate::modals::{ModalKind, PairingModal};
use crate::search::{self, PaletteState};
use crate::settings::{self, SettingsDialog};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{sizing, spacing, typography};
use crate::ui::state::{
    Density, Toast as ToastMessage, ToastLevel, WorkbenchAction, WorkbenchState,
};
use crate::ui::text_field::TextField;

#[derive(PartialEq, Eq)]
enum Layer {
    Search(PaletteState),
    Settings {
        dialog: SettingsDialog,
        theme: crate::theme::theme_state::ThemeMode,
        locale: String,
        density: Density,
        reduce_motion: bool,
    },
    Modal(ModalKind, Option<PairingModal>),
}

pub(super) struct OverlayHost {
    actions: ChromeActions,
    search: Entity<TextField>,
    settings: Entity<TextField>,
    pairing: Entity<TextField>,
    layers: Vec<Layer>,
    toasts: Vec<ToastMessage>,
    palette: Palette,
}

impl OverlayHost {
    pub(super) fn new(
        actions: ChromeActions,
        fields: [Entity<TextField>; 3],
        palette: Palette,
    ) -> Self {
        let [search, settings, pairing] = fields;
        Self {
            actions,
            search,
            settings,
            pairing,
            layers: Vec::new(),
            toasts: Vec::new(),
            palette,
        }
    }

    pub(super) fn sync(
        &mut self,
        state: &WorkbenchState,
        palette: Palette,
        cx: &mut Context<Self>,
    ) {
        let mut layers = Vec::new();
        if state.overlay.palette().is_open() {
            layers.push(Layer::Search(state.overlay.palette().clone()));
        }
        if state.overlay.settings().is_open() {
            layers.push(Layer::Settings {
                dialog: state.overlay.settings().clone(),
                theme: state.theme,
                locale: state.locale.clone(),
                density: state.density,
                reduce_motion: state.reduce_motion,
            });
        }
        if let Some(kind) = state.overlay.modals().kind() {
            layers.push(Layer::Modal(
                kind,
                (kind == ModalKind::Pairing).then(|| state.pairing.clone()),
            ));
        }
        let toasts_changed = !self.toasts.iter().eq(state.toasts.iter());
        if self.layers != layers || toasts_changed || self.palette != palette {
            self.layers = layers;
            if toasts_changed {
                self.toasts = state.toasts.iter().cloned().collect();
            }
            self.palette = palette;
            if !self.layers.is_empty() || !self.toasts.is_empty() {
                cx.notify();
            }
        }
    }

    #[cfg(test)]
    pub(super) fn displayed_palette(&self) -> Palette {
        self.palette
    }

    pub(super) fn is_visible(&self) -> bool {
        !self.layers.is_empty() || !self.toasts.is_empty()
    }
}

impl Render for OverlayHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let mut container = div().size_full();
        for layer in &self.layers {
            container = match layer {
                Layer::Search(state) => container.child(
                    Dialog::new("workbench-palette")
                        .open(true)
                        .initial_focus(self.search.read(cx).focus_handle(cx))
                        .on_dismiss(self.actions.control(WorkbenchAction::Escape))
                        .child(render_palette(
                            state,
                            &self.search,
                            &self.palette,
                            &self.actions,
                        )),
                ),
                Layer::Settings {
                    dialog,
                    theme,
                    locale,
                    density,
                    reduce_motion,
                } => container.child(
                    Dialog::new("workbench-settings")
                        .open(true)
                        .initial_focus(self.settings.read(cx).focus_handle(cx))
                        .on_dismiss(self.actions.control(WorkbenchAction::CloseSettings))
                        .child(settings::render_interactive(
                            dialog,
                            (*theme, locale, *density, *reduce_motion),
                            &self.settings,
                            &self.palette,
                            viewport,
                            &self.actions,
                        )),
                ),
                Layer::Modal(kind, pairing) => {
                    let mut dialog = Dialog::new("workbench-modal")
                        .open(true)
                        .on_dismiss(self.actions.control(WorkbenchAction::CloseModal));
                    if pairing.is_some() {
                        dialog = dialog.initial_focus(self.pairing.read(cx).focus_handle(cx));
                    }
                    container.child(dialog.child(render_modal(
                        *kind,
                        pairing.as_ref(),
                        &self.pairing,
                        &self.palette,
                        &self.actions,
                    )))
                }
            };
        }
        container.when(!self.toasts.is_empty(), |container| {
            container.child(
                ToastHost {
                    messages: &self.toasts,
                    actions: &self.actions,
                }
                .render(),
            )
        })
    }
}

struct ToastHost<'a> {
    messages: &'a [ToastMessage],
    actions: &'a ChromeActions,
}

impl ToastHost<'_> {
    fn render(&self) -> impl IntoElement + use<> {
        div()
            .debug_selector(|| "workbench-toasts".into())
            .absolute()
            .right(px(spacing::SPACE_4_PX))
            .bottom(px(sizing::STATUSBAR_HEIGHT_PX + spacing::SPACE_3_PX))
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_2_PX))
            .max_w(px(360.0))
            .children(self.messages.iter().map(|toast| {
                let mut message = format!("{} · {}", toast.level.label(), toast.title);
                if let Some(detail) = &toast.detail {
                    message.push('\n');
                    message.push_str(detail);
                }
                div()
                    .id(SharedString::from(format!("toast:{}", toast.id)))
                    .flex()
                    .items_center()
                    .child(Toast::new(
                        message,
                        matches!(toast.level, ToastLevel::Danger | ToastLevel::Warning),
                    ))
                    .child(
                        IconButton::new("dismiss", Icon::X, "关闭提示").on_click(
                            self.actions
                                .control(WorkbenchAction::DismissToast(toast.id)),
                        ),
                    )
            }))
    }
}

fn render_palette(
    state: &PaletteState,
    field: &Entity<TextField>,
    palette: &Palette,
    actions: &ChromeActions,
) -> impl IntoElement {
    let mut results = div()
        .id("palette-results")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll();
    for section in state.results().sections() {
        results = results.child(
            div()
                .flex()
                .items_center()
                .flex_none()
                .h(px(search::SECTION_HEADER_HEIGHT_PX))
                .px(px(spacing::SPACE_4_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(section.section().header()),
        );
        for item in section.items() {
            let selected = state.active_id() == Some(item.id());
            results = results.child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .min_w_0()
                    .h(px(search::row_height(item)))
                    .px(px(spacing::SPACE_4_PX))
                    .gap(px(spacing::SPACE_2_PX))
                    .overflow_hidden()
                    .when(selected, |row| row.bg(palette.interaction_selected))
                    .child(
                        Button::new(
                            SharedString::from(format!("palette:{}", item.id())),
                            item.title().to_owned(),
                        )
                        .variant(if selected {
                            ButtonVariant::Secondary
                        } else {
                            ButtonVariant::Ghost
                        })
                        .on_click(
                            actions
                                .control(WorkbenchAction::RunSearchAction(item.action().clone())),
                        ),
                    )
                    .children(item.subtitle().map(|text| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(palette.text_tertiary)
                            .child(text.to_owned())
                    })),
            );
        }
    }
    if state.results().is_empty() {
        results = results.child(
            div()
                .p(px(spacing::SPACE_4_PX))
                .text_color(palette.text_tertiary)
                .child("没有匹配结果"),
        );
    }
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .w(px(search::PALETTE_WIDTH_PX))
        .max_w_full()
        .max_h(px(search::PALETTE_MAX_HEIGHT_PX))
        .overflow_hidden()
        .child(
            div()
                .flex()
                .items_center()
                .flex_none()
                .h(px(search::PALETTE_INPUT_HEIGHT_PX))
                .gap(px(spacing::SPACE_2_PX))
                .px(px(spacing::SPACE_4_PX))
                .border_b_1()
                .border_color(palette.border_hairline)
                .child(Icon::Search.render(sizing::ICON_MD_PX, palette.text_tertiary))
                .child({
                    let actions = actions.clone();
                    let input = field.downgrade();
                    div()
                        .flex_1()
                        .min_w_0()
                        .on_key_down(move |event, window, cx| {
                            let key = &event.keystroke;
                            if key.key != "tab"
                                || (gpui::Modifiers {
                                    shift: false,
                                    ..key.modifiers
                                })
                                .modified()
                            {
                                return;
                            }
                            let Some(input) = input.upgrade() else {
                                return;
                            };
                            let input = input.read(cx);
                            if !input.focus_handle(cx).is_focused(window) {
                                return;
                            }
                            // 搜索输入持焦时，Tab 属于分区导航，不进入 Dialog 的焦点遍历。
                            if let Some(action) =
                                crate::ui::keyboard::palette_action(key, true, input.is_composing())
                            {
                                actions.send(action, window, cx);
                            }
                            cx.stop_propagation();
                        })
                        .child(field.clone())
                }),
        )
        .child(results)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(spacing::SPACE_4_PX))
                .p(px(spacing::SPACE_2_PX))
                .children(search::FOOTER_HINTS.map(Keycap::new)),
        )
}

fn render_modal(
    kind: ModalKind,
    pairing: Option<&PairingModal>,
    field: &Entity<TextField>,
    palette: &Palette,
    actions: &ChromeActions,
) -> impl IntoElement {
    let body = match kind {
        ModalKind::Inspector => inspector_body(palette),
        ModalKind::Pairing => {
            pairing.map_or_else(div, |state| pairing_body(state, field, palette, actions))
        }
        ModalKind::Commit => {
            read_only_body("结构化提交需要守护进程提供提交预览和审批票据", palette)
        }
        ModalKind::Rewind => read_only_body("回退需要检查点预览和安全暂存", palette),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_3_PX))
        .w(px(kind.width_px()))
        .max_w_full()
        .text_color(palette.text_primary)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(px(typography::TEXT_TITLE_PX))
                        .child(kind.label()),
                )
                .child(
                    IconButton::new("modal-close", Icon::X, "关闭对话框")
                        .on_click(actions.control(WorkbenchAction::CloseModal)),
                ),
        )
        .child(body)
}

fn inspector_body(palette: &Palette) -> gpui::Div {
    // 真实数据：本进程启动环境（只读 + 敏感键脱敏 + 主目录折叠）。
    use crate::modals::inspector::redact_home_in_paths;
    use crate::modals::{is_sensitive_key, redact_value};

    let mut list = div().flex().flex_col().gap(px(spacing::SPACE_HALF_PX));
    let mut shown = 0usize;
    for key in [
        "PATH",
        "HOME",
        "USERPROFILE",
        "SOXU_DAEMON_ADDR",
        "CARGO_TARGET_DIR",
        "MISE_DISABLE_TOOLS",
        "PYTHONUTF8",
        "SOXU_LOG",
    ] {
        let Ok(raw) = std::env::var(key) else {
            continue;
        };
        shown += 1;
        let value = if is_sensitive_key(key) {
            redact_value(key, &raw)
        } else {
            redact_home_in_paths(&raw)
        };
        list = list.child(
            div()
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_CAPTION_PX))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(180.0))
                        .text_color(palette.text_secondary)
                        .child(key.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(palette.text_tertiary)
                        .child(value),
                ),
        );
    }
    if shown == 0 {
        list = list.child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_tertiary)
                .child("未设置任何可展示的启动环境变量"),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_ghost)
                .child("只读 · 敏感键已脱敏 · 主目录已折叠"),
        )
        .child(list)
}

fn read_only_body(note: &str, palette: &Palette) -> gpui::Div {
    div()
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(palette.text_tertiary)
        .child(note.to_owned())
}

fn pairing_body(
    pairing: &PairingModal,
    field: &Entity<TextField>,
    palette: &Palette,
    actions: &ChromeActions,
) -> gpui::Div {
    use soxu_protocol::PairingTransportMode::{EncryptedRelay, LanDirect};
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .child(
            div()
                .text_color(palette.text_tertiary)
                .child("输入 6 位一次性配对码，或粘贴 #offer= 链接"),
        )
        .child(field.clone())
        .children(pairing.error.map(|error| {
            div()
                .text_color(palette.semantic_danger)
                .child(error.message())
        }))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(spacing::SPACE_2_PX))
                .children(
                    [(LanDirect, "局域网直连"), (EncryptedRelay, "加密中继")].map(
                        |(mode, label)| {
                            Button::new(label, label)
                                .variant(if pairing.mode == mode {
                                    ButtonVariant::Secondary
                                } else {
                                    ButtonVariant::Ghost
                                })
                                .on_click(actions.control(WorkbenchAction::SetPairingMode(mode)))
                        },
                    ),
                )
                .child(
                    Button::new("pairing-submit", "提交配对请求")
                        .on_click(actions.control(WorkbenchAction::PairingSubmit)),
                ),
        )
}

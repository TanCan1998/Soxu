//! 浮层渲染与命令面板。

use crate::i18n::wave_e2_text as e2;
use gpui::{
    Context, Div, Entity, Focusable, IntoElement, ParentElement, Render, SharedString, Styled,
    Window, div, prelude::*, px,
};
use soxu_ui::a11y::A11yExt;
use soxu_ui::components::{Dialog, IconButton, Sheet, SheetSide};
use soxu_ui::text_input::TextField;
use soxu_ui::{Icon, TypographyExt, rhythm};

use super::{
    ChromeActions, Layer, ModalKind, OverlayHost, Palette, PaletteState, ToastHost,
    WorkbenchAction, commit, inbox, inspector, onboarding, pairing, rewind, settings,
};
use crate::search;
use crate::tokens::{sizing, spacing, typography};

impl Render for OverlayHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(cx.entity_id());
        let viewport = window.viewport_size();
        let hooks = self.hooks();
        let palette = self.palette;
        // 引导面板的焦点捕获必须在遍历层之前完成（层集合只读借用）。
        let mut container = div().size_full();
        let open = !self.is_leaving();
        for layer in self.leaving.iter().chain(&self.layers) {
            container = match layer {
                Layer::Search(state) => container.child(
                    Dialog::new("workbench-palette")
                        .top_inset(viewport.height * (search::PALETTE_TOP_INSET_VH / 100.0))
                        .open(open)
                        .initial_focus(self.search.read(cx).focus_handle(cx))
                        .on_dismiss(self.actions.control(WorkbenchAction::Escape))
                        .child(render_palette(
                            state,
                            &self.search,
                            &palette,
                            &self.actions,
                            viewport,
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
                        .flush()
                        .open(open)
                        .initial_focus(self.settings.read(cx).focus_handle(cx))
                        .on_dismiss(self.actions.control(WorkbenchAction::CloseSettings))
                        .child(settings::render_interactive(
                            dialog,
                            (*theme, locale, *density, *reduce_motion),
                            &self.settings,
                            &palette,
                            viewport,
                            &settings::SettingsHooks {
                                chrome: self.actions.clone(),
                                shell: self.shell.clone(),
                                diagnostics: &self.inspector.diagnostics,
                                connected: self.context.connected,
                                endpoint_loopback: self.context.endpoint_loopback,
                                diagnostics_supported: self.context.diagnostics,
                                devices: &self.context.devices,
                            },
                            cx,
                        )),
                ),
                Layer::Modal(kind, pairing) => {
                    let mut dialog = Dialog::new("workbench-modal")
                        .padding(px(if *kind == ModalKind::Pairing {
                            rhythm::MODAL_PAD_LG_PX
                        } else {
                            rhythm::MODAL_PAD_PX
                        }))
                        .open(open)
                        .on_dismiss(self.actions.control(WorkbenchAction::CloseModal));
                    if pairing.is_some() {
                        dialog = dialog.initial_focus(self.pairing_field.read(cx).focus_handle(cx));
                    }
                    let body = match kind {
                        ModalKind::Inspector => {
                            inspector::render(&self.inspector, &self.context, &palette, &hooks, cx)
                        }
                        ModalKind::Pairing => pairing::render(
                            pairing.as_ref(),
                            &self.pairing_field,
                            &self.pairing,
                            &self.context,
                            &palette,
                            &hooks,
                            cx,
                        ),
                        ModalKind::Commit => commit::render(
                            &self.commit,
                            &self.fields,
                            &self.context,
                            &palette,
                            &hooks,
                            viewport,
                            cx,
                        ),
                        ModalKind::Rewind => rewind::render(
                            &self.rewind,
                            &self.fields.rewind_safety,
                            &self.context,
                            &palette,
                            &hooks,
                            viewport,
                        ),
                    };
                    container.child(dialog.child(render_modal_frame(
                        *kind,
                        body,
                        &palette,
                        &self.actions,
                        viewport,
                        cx,
                    )))
                }
                Layer::Onboarding => {
                    // 引导面板自持焦点捕获与 `Esc` 跳过（不用 Dialog 动画帧，避免扰动壳层局部重绘）。
                    container.child(onboarding::render(
                        &self.onboarding,
                        (&self.context, &self.inspector.diagnostics),
                        &self.onboarding_focus,
                        &self.pairing,
                        &hooks,
                        window,
                        cx,
                    ))
                }
                Layer::InboxTriage => container.child(
                    Sheet::new("workbench-inbox-triage")
                        .open(open)
                        .side(SheetSide::Left)
                        .width(crate::tokens::layout::SIDEBAR_MAX_PX)
                        .aria_label(e2::INBOX_TITLE)
                        .on_dismiss(self.actions.control(WorkbenchAction::ToggleInbox))
                        .pane(inbox::render(
                            &self.inbox,
                            &self.context,
                            &palette,
                            &hooks,
                            cx,
                        )),
                ),
            };
        }
        container
    }
}

impl OverlayHost {
    /// Toast 动效状态仍由同一宿主提供，但渲染节点在主画布中自然占位；
    /// 绘制层级由主画布把返回节点包进 `deferred(...).with_priority(TOAST)` 提升到最上层。
    pub(in crate::shell) fn render_toasts(
        &self,
        canvas_width: f32,
        max_height: Option<gpui::Pixels>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Option<gpui::AnyElement> {
        (!self.toasts.is_empty()).then(|| {
            ToastHost {
                messages: &self.toasts,
                actions: &self.actions,
                viewport_width: canvas_width,
                max_height,
            }
            .render(window, cx)
            .into_any_element()
        })
    }
}

/// 模态外框：定宽 + 标题 + 关闭键。正文由各域渲染。
fn render_modal_frame(
    kind: ModalKind,
    body: gpui::Div,
    palette: &Palette,
    actions: &ChromeActions,
    viewport: gpui::Size<gpui::Pixels>,
    cx: &gpui::App,
) -> gpui::Div {
    let max_height = kind
        .max_height_vh()
        .map(|vh| viewport.height * (vh / 100.0));
    // 配对弹窗按视口收窄，保证左右各留清晰边距；其余模态保持定宽。
    let width = if kind == ModalKind::Pairing {
        pairing::modal_content_width(viewport.width.as_f32())
    } else {
        kind.width_px()
    };
    div()
        .debug_selector(|| "soxu-modal-frame".into())
        .flex()
        .flex_col()
        .gap(px(rhythm::GAP_SECTION_PX))
        .w(px(width))
        .max_w_full()
        .when_some(max_height, |card, height| card.max_h(height))
        .text_color(palette.text_primary)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .flex_none()
                .child(div().text_title_app(palette, cx).child(kind.label()))
                .child(
                    IconButton::new("modal-close", Icon::X, e2::MODAL_CLOSE)
                        .on_click(actions.control(WorkbenchAction::CloseModal)),
                ),
        )
        .child(body)
}

fn render_palette(
    state: &PaletteState,
    field: &Entity<TextField>,
    palette: &Palette,
    actions: &ChromeActions,
    viewport: gpui::Size<gpui::Pixels>,
) -> impl IntoElement {
    let results = render_palette_results(state, palette, actions);
    let available =
        viewport.height * (1.0 - search::PALETTE_TOP_INSET_VH / 100.0) - px(spacing::SPACE_4_PX);
    div()
        .debug_selector(|| "palette-panel".into())
        .flex()
        .flex_col()
        .min_h_0()
        .w(px(search::PALETTE_WIDTH_PX).min(viewport.width - px(spacing::SPACE_4_PX)))
        .h(px(search::palette_height(state.results())).min(available))
        .overflow_hidden()
        .child(render_palette_input(field, palette, actions))
        .child(results)
        .child(render_palette_footer(palette))
}

fn render_palette_results(
    state: &PaletteState,
    palette: &Palette,
    actions: &ChromeActions,
) -> impl IntoElement {
    let mut results = div()
        .id("palette-results")
        .debug_selector(|| "palette-results".into())
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll();
    for section in state.results().sections() {
        let section_id = section.section().debug_id();
        results = results.child(
            div()
                .debug_selector(move || format!("palette-section:{section_id}"))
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
            let item_id = item.id().to_owned();
            let row_selector = format!("palette-action:{item_id}");
            let title = item.title().to_owned();
            let confirm = actions.confirm_search_item(item.id().to_owned());
            results = results.child(
                div()
                    .id(SharedString::from(format!("palette-row:{item_id}")))
                    .debug_selector(move || row_selector.clone())
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .min_w_0()
                    .h(px(search::row_height(item)))
                    .px(px(spacing::SPACE_4_PX))
                    .gap(px(spacing::SPACE_2_PX))
                    .overflow_hidden()
                    .cursor_pointer()
                    .a11y_button(title.clone())
                    .when(selected, |row| row.bg(palette.interaction_selected))
                    .when(!selected, |row| {
                        row.hover(|style| style.bg(palette.interaction_hover))
                    })
                    .when(selected, |row| {
                        row.child(
                            div()
                                .debug_selector(|| "palette-active-bar".into())
                                .absolute()
                                .left_0()
                                .top(px(spacing::SPACE_1_PX))
                                .bottom(px(spacing::SPACE_1_PX))
                                .w(px(2.0))
                                .rounded_full()
                                .bg(palette.semantic_accent),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(if selected {
                                palette.text_primary
                            } else {
                                palette.text_secondary
                            })
                            .child(title),
                    )
                    .children(item.subtitle().map(|text| {
                        div()
                            .flex_none()
                            .min_w_0()
                            .truncate()
                            .text_color(palette.text_tertiary)
                            .child(text.to_owned())
                    }))
                    .on_click(move |_: &gpui::ClickEvent, window, cx| {
                        confirm(window, cx);
                    }),
            );
        }
    }
    if state.results().is_empty() {
        results = results.child(
            div()
                .p(px(spacing::SPACE_4_PX))
                .text_color(palette.text_tertiary)
                .child(e2::SEARCH_EMPTY),
        );
    }
    results
}

fn render_palette_input(
    field: &Entity<TextField>,
    palette: &Palette,
    actions: &ChromeActions,
) -> Div {
    let actions = actions.clone();
    let input = field.downgrade();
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
        .child(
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
                    if let Some(action) =
                        crate::ui::keyboard::palette_action(key, true, input.is_composing())
                    {
                        actions.send(action, window, cx);
                    }
                    cx.stop_propagation();
                })
                .child(crate::ui::input_refresh::PlaceholderInput::new(
                    field,
                    crate::i18n::text::shell::SEARCH_PLACEHOLDER,
                    palette,
                )),
        )
}

fn render_palette_footer(palette: &Palette) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(spacing::SPACE_4_PX))
        .p(px(spacing::SPACE_2_PX))
        .bg(palette.surface_card)
        .border_t_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_tertiary)
        .debug_selector(|| "palette-footer".into())
        .h(px(search::FOOTER_HEIGHT_PX))
        .children(
            search::FOOTER_HINTS
                .into_iter()
                .map(|hint| search::view::footer_hint(hint.text())),
        )
}

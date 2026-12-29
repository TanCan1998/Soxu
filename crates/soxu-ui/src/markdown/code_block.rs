//! Markdown 围栏代码块：语言头 + 一键复制按钮 + 高亮代码视图。

use gpui::{
    App, ClipboardItem, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::LinkHandler;
use crate::components::CodeView;
use crate::components::TooltipExt;
use crate::keynav::ActivationExt;
use crate::theme::{Palette, tokens};

/// 代码块复制按钮的固定热区（`28px`，与卡片紧凑按钮同族）。
const COPY_HEIGHT_PX: f32 = 28.0;

/// 代码块渲染参数（避免块级渲染函数参数过多）。
pub(super) struct CodeBlockProps<'a> {
    pub(super) id: SharedString,
    pub(super) language: Option<&'a str>,
    pub(super) code: String,
    pub(super) palette: &'a Palette,
    pub(super) copy_label: SharedString,
    pub(super) on_code_copy: Option<LinkHandler>,
}

/// 渲染带语言头与复制按钮的围栏代码块。
pub(super) fn code_block(
    props: CodeBlockProps<'_>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let CodeBlockProps {
        id,
        language,
        code,
        palette,
        copy_label,
        on_code_copy,
    } = props;
    let lines = super::highlight::highlight(language, &code);
    let lang_label = language.unwrap_or("plaintext").to_owned();
    let copy_focus = window.use_keyed_state(
        SharedString::from(format!("{id:?}-code-copy-focus")),
        cx,
        |_, cx| cx.focus_handle(),
    );
    let focus = copy_focus.read(cx).clone().tab_index(0).tab_stop(true);
    let copy_code = code.clone();
    let callback = on_code_copy;
    let focus_ring = palette.border_focus_ring;
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let copy_button = div()
        .id(SharedString::from(format!("{id:?}-code-copy")))
        .debug_selector(|| "markdown-code-copy".to_owned())
        .role(Role::Button)
        .aria_label(copy_label.clone())
        .track_focus(&focus)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(tokens::spacing::SPACE_1_PX))
        .h(px(COPY_HEIGHT_PX))
        .px(px(tokens::spacing::SPACE_2_PX))
        .rounded(px(tokens::radius::RADIUS_SM_PX))
        .border_1()
        .border_color(gpui::transparent_black())
        .cursor_pointer()
        .text_size(px(tokens::typography::TEXT_CAPTION_PX))
        .text_color(palette.text_secondary)
        .hover(move |style| style.bg(hover_bg))
        .active(move |style| style.bg(pressed_bg))
        .focus_visible(move |style| style.border_color(focus_ring))
        .with_tooltip(copy_label)
        .child(
            crate::assets::Icon::Copy
                .render(tokens::typography::TEXT_CAPTION_PX, palette.text_tertiary),
        )
        .child(crate::labels::current(cx).copy)
        .on_activate(move |window, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copy_code.clone()));
            if let Some(handler) = callback.as_ref() {
                handler(&copy_code, window, cx);
            }
        });

    let frame_id = SharedString::from(format!("{id:?}-frame"));
    let code_id = SharedString::from(format!("{id:?}-code"));
    div()
        .id(frame_id)
        .w_full()
        .min_w_0()
        .rounded(px(tokens::radius::RADIUS_MD_PX))
        .border_1()
        .border_color(palette.border_subtle)
        .bg(palette.surface_terminal)
        .overflow_hidden()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(tokens::spacing::SPACE_2_PX))
                .px(px(tokens::spacing::SPACE_3_PX))
                .py(px(tokens::spacing::SPACE_1_PX))
                .border_b_1()
                .border_color(palette.border_hairline)
                .child(
                    div()
                        .debug_selector(|| "markdown-code-language".to_owned())
                        .text_size(px(tokens::typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(
                            div()
                                .debug_selector({
                                    let lang_label = lang_label.clone();
                                    move || format!("markdown-code-language-{lang_label}")
                                })
                                .child(SharedString::from(lang_label)),
                        ),
                )
                .child(copy_button),
        )
        .child(
            div()
                .p(px(tokens::spacing::SPACE_3_PX))
                .child(CodeView::new(code_id, lines)),
        )
}

//! 行级内联批注输入条（固定在补丁列表上方，避免破坏等高虚拟化）。

use crate::i18n::right_panel_text as copy;
use crate::right_panel::PanelHost;
use crate::right_panel::RightPanelCommand;
use crate::right_panel::cmd;
use crate::right_panel::diff::annotations::AnnotationTarget;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use gpui::{Context, Div, Entity, div, prelude::*, px};
use soxu_ui::a11y::A11yExt;
use soxu_ui::text_input::TextField;

/// 行级内联批注输入条（固定在补丁列表上方，避免破坏等高虚拟化）。
pub(crate) fn annotation_bar<V: PanelHost>(
    target: &AnnotationTarget,
    field: &Entity<TextField>,
    palette: &Palette,
    cx: &mut Context<V>,
) -> gpui::Stateful<Div> {
    let action = |label: crate::i18n::LocalizedStr,
                  id: &'static str,
                  command: RightPanelCommand,
                  emphasis: bool,
                  cx: &mut Context<V>| {
        let label = label.text();
        let mut chip = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .flex_none()
            .px(px(spacing::SPACE_1_5_PX))
            .py(px(spacing::SPACE_HALF_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .text_size(px(typography::TEXT_MICRO_PX))
            .a11y_button(label)
            .tab_index(0)
            .cursor_pointer()
            .on_click(cmd(cx, command))
            .child(label);
        chip = if emphasis {
            chip.bg(palette.action_inverse)
                .text_color(palette.action_on_inverse)
        } else {
            chip.text_color(palette.text_tertiary)
        };
        chip
    };
    div()
        .id("diff-annotation-bar")
        .debug_selector(|| "diff-annotation-bar".into())
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_1_PX))
        .w_full()
        .px(px(spacing::SPACE_3_PX))
        .py(px(spacing::SPACE_1_5_PX))
        .bg(palette.surface_card)
        .border_b_1()
        .border_color(palette.border_hairline)
        .a11y(gpui::Role::Group, copy::ann_row_aria(target.key.line))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_secondary)
                .child(target.key.anchor()),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .child(
                    div()
                        .id("annotation-input")
                        .debug_selector(|| "annotation-input".into())
                        .flex_1()
                        .min_w_0()
                        .child(crate::ui::input_refresh::PlaceholderInput::new(
                            field,
                            copy::ANN_PLACEHOLDER,
                            palette,
                        )),
                )
                .child(action(
                    copy::ANN_CONFIRM,
                    "annotation-commit",
                    RightPanelCommand::CommitAnnotationDraft,
                    true,
                    cx,
                ))
                .child(action(
                    copy::ANN_CANCEL,
                    "annotation-cancel",
                    RightPanelCommand::CancelAnnotationDraft,
                    false,
                    cx,
                )),
        )
}

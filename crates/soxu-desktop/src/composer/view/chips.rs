//! 上下文芯片行、移交范围微开关、变更药丸与状态微条的渲染与交互。

use gpui::{
    Div, ElementId, Hsla, ParentElement, SharedString, Styled, Svg, Window, div, prelude::*, px,
};
use soxu_protocol::{ComposerChip, ComposerChipKind};
use soxu_ui::Icon;
use soxu_ui::components::TooltipExt;

use super::controls::button_base;
use super::keys::activate_control;
use super::{ComposerEvent, ComposerMenu, ComposerView};
use crate::composer::changes::ChangeSummary;
use crate::composer::handoff::HandoffToggleRow;
use crate::composer::spec;
use crate::composer::{hsla_transparent, with_alpha};
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

impl ComposerView {
    /// 上下文芯片行：代码/文件芯片带移除键，移交芯片以紫罗兰高亮。
    pub(crate) fn chips_row(
        &mut self,
        chips: &[ComposerChip],
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap(px(spacing::SPACE_1_5_PX))
            .px(px(spacing::SPACE_2_PX))
            .pt(px(spacing::SPACE_2_PX));

        for (index, chip) in chips.iter().enumerate() {
            let chip_id = chip.id.clone();
            let is_handoff = matches!(chip.kind, ComposerChipKind::Handoff);
            let (background, text_color) = if is_handoff {
                (
                    with_alpha(palette.semantic_handoff, 0.14),
                    palette.semantic_handoff,
                )
            } else {
                (palette.surface_card, palette.text_secondary)
            };
            let mut pill = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_1_PX))
                .px(px(spacing::SPACE_1_5_PX))
                .h(px(spec::CHIP_HEIGHT_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .bg(background)
                .border_1()
                .border_color(palette.border_subtle)
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(text_color)
                .child(chip_icon(chip, palette, text_color))
                .child(SharedString::from(chip.label.clone()));

            let focus = self.focus_for(format!("composer-chip-remove:{chip_id}"), cx);
            let remove_aria: SharedString = if is_handoff {
                copy::CHIP_HANDOFF_ARIA.into()
            } else {
                format!("{}{}", copy::CHIP_REMOVE_ARIA, chip.label).into()
            };
            let remove = div()
                .id(ElementId::Name(SharedString::from(format!(
                    "composer-chip-{chip_id}"
                ))))
                .w(px(spec::CHIP_REMOVE_PX))
                .h(px(spec::CHIP_REMOVE_PX))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(radius::RADIUS_XS_PX))
                .border_1()
                .border_color(hsla_transparent())
                .cursor_pointer()
                .text_color(palette.text_tertiary)
                .aria_label(remove_aria.clone())
                .with_tooltip(remove_aria)
                .hover(|style| style.text_color(palette.text_primary))
                .child(Icon::X.render(spec::INLINE_ICON_PX, palette.text_tertiary));
            pill = pill.child(activate_control(
                remove,
                true,
                100 + index,
                &focus,
                palette,
                cx,
                move |this, _window, cx| {
                    if let Some(session) = this.current_session_mut() {
                        if is_handoff {
                            session.state.handoff.clear();
                        }
                        session.state.chips.remove(&chip_id);
                    } else if this.can_submit_quick_chat() {
                        this.sessionless_chips.remove(&chip_id);
                    }
                    cx.notify();
                },
            ));
            row = row.child(pill);
        }
        row
    }

    /// 移交范围微开关行（最近 3 轮摘要 / 未提交 Diff 路径 / 新建独立 Worktree）。
    pub(crate) fn handoff_scope_row(
        &mut self,
        rows: &[HandoffToggleRow],
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let mut scope_row = div()
            .flex()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap(px(spacing::SPACE_1_PX))
            .px(px(spacing::SPACE_2_PX))
            .pt(px(spacing::SPACE_1_5_PX));

        let typo = soxu_ui::theme::typography::current(cx);
        for (index, row) in rows.iter().enumerate() {
            let toggle = row.toggle;
            let focus = self.focus_for(format!("handoff-scope:{toggle:?}"), cx);
            let button = button_base(
                ElementId::Name(SharedString::from(format!("handoff-scope-{toggle:?}"))),
                format!("{} · {}", row.label, row.mark),
                true,
                palette,
                cx,
            )
            .h(px(spec::CHIP_HEIGHT_PX))
            .text_size(typo.scaled_px(typography::TEXT_MICRO_PX))
            .border_color(if row.enabled {
                with_alpha(palette.semantic_handoff, 0.48)
            } else {
                palette.border_subtle
            })
            .bg(if row.enabled {
                with_alpha(palette.semantic_handoff, 0.14)
            } else {
                palette.surface_card_muted
            })
            .text_color(if row.enabled {
                palette.semantic_handoff
            } else {
                palette.text_tertiary
            })
            .aria_label(copy::handoff_scope_aria(row.label.text(), row.enabled));
            scope_row = scope_row.child(activate_control(
                button,
                true,
                80 + index,
                &focus,
                palette,
                cx,
                move |this, _window, cx| {
                    if let Some(session) = this.current_session_mut() {
                        session.state.toggle_handoff_scope(toggle);
                    }
                    cx.notify();
                },
            ));
        }
        scope_row
    }

    /// 居中变更摘要浮药丸：点击聚焦 Diff 面板。
    pub(crate) fn change_pill(
        &mut self,
        changes: ChangeSummary,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let focus = self.focus_for("composer-change-pill", cx);
        let pill = button_base(
            ElementId::Name(SharedString::from("composer-change-pill")),
            changes.pill_label(),
            true,
            palette,
            cx,
        )
        .rounded(px(radius::RADIUS_PILL_PX))
        .bg(palette.surface_floating)
        .border_1()
        .border_color(palette.border_strong)
        .aria_label(changes.aria_label());
        div().flex().flex_none().child(activate_control(
            pill,
            true,
            0,
            &focus,
            palette,
            cx,
            |_this, _window, cx| {
                cx.emit(ComposerEvent::FocusDiff);
            },
        ))
    }

    /// `lost-controls` / 离线 / 内联状态微条（`24px` 高，非阻塞、不夺焦）。
    pub(crate) fn hint_bar(&self, text: String, color: Hsla, palette: &Palette) -> Div {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_5_PX))
            .h(px(spec::HINT_HEIGHT_PX))
            .px(px(spacing::SPACE_3_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .bg(palette.surface_card_muted)
            .border_1()
            .border_color(palette.border_hairline)
            .text_size(px(typography::TEXT_MICRO_PX))
            .text_color(color)
            .child(Icon::Info.render(spec::INLINE_ICON_PX, color))
            .child(text)
    }

    /// 打开系统文件/目录选择器；结果在异步回执里转成上下文芯片。
    pub(crate) fn prompt_paths(
        &mut self,
        directories: bool,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) {
        let receiver = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: !directories,
            directories,
            multiple: true,
            prompt: Some(SharedString::from(if directories {
                copy::PICKER_PROMPT_DIRS
            } else {
                copy::PICKER_PROMPT_FILES
            })),
        });
        self.menu = ComposerMenu::None;
        let kind = if directories {
            ComposerChipKind::Folder
        } else {
            ComposerChipKind::File
        };
        cx.spawn_in(window, async move |this, window| {
            let result = receiver.await;
            let _ = this.update_in(window, |this, _window, cx| match result {
                Ok(Ok(Some(paths))) if !paths.is_empty() => {
                    this.add_path_chips(kind, &paths, cx);
                }
                Ok(Ok(Some(_))) | Ok(Ok(None)) => {}
                Ok(Err(error)) => {
                    this.set_inline_status_source(
                        false,
                        copy::status_path_prompt_failed_source(error),
                        cx,
                    );
                }
                Err(error) => {
                    this.set_inline_status_source(
                        false,
                        copy::status_path_result_lost_source(error),
                        cx,
                    );
                }
            });
        })
        .detach();
    }

    pub(crate) fn add_path_chips(
        &mut self,
        kind: ComposerChipKind,
        paths: &[std::path::PathBuf],
        cx: &mut gpui::Context<Self>,
    ) {
        let chips = if self.can_submit_quick_chat() {
            &mut self.sessionless_chips
        } else if let Some(session) = self.current_session_mut() {
            &mut session.state.chips
        } else {
            return;
        };
        for (index, path) in paths.iter().enumerate() {
            let label = path
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
                .unwrap_or_else(|| path.display().to_string());
            chips.push(ComposerChip {
                id: format!("{kind:?}-{}-{index}", path.display()),
                kind,
                label,
                path_or_ref: Some(path.display().to_string()),
                target_agent: None,
                target_model: None,
                target_thinking: None,
            });
        }
        self.set_inline_status_source(true, copy::chips_added_source(paths.len()), cx);
    }

    /// 引用当前工作树 Git Diff（无变更时给出明确说明，不伪造引用）。
    pub(crate) fn add_diff_chip(&mut self, cx: &mut gpui::Context<Self>) {
        let Some(session) = self.current_session_mut() else {
            return;
        };
        if session.state.changes.is_empty() {
            self.set_inline_status_source(
                false,
                crate::i18n::LocalizedSource::from_localized(copy::STATUS_NO_DIFF),
                cx,
            );
            return;
        }
        let chip = ComposerChip {
            id: "git-diff-current".to_owned(),
            kind: ComposerChipKind::Diff,
            label: "Git Diff".to_owned(),
            path_or_ref: Some(session.workspace_label.clone()),
            target_agent: None,
            target_model: None,
            target_thinking: None,
        };
        if session.state.chips.push(chip) {
            self.set_inline_status_source(
                true,
                crate::i18n::LocalizedSource::from_localized(copy::STATUS_DIFF_REFERENCED),
                cx,
            );
        } else {
            cx.notify();
        }
    }
}

/// 芯片的类型图标（由 `ComposerChipKind` 决定，绝不使用字符占位）。
fn chip_icon(chip: &ComposerChip, palette: &Palette, color: Hsla) -> Svg {
    let icon = match chip.kind {
        ComposerChipKind::File => Icon::FileCode,
        ComposerChipKind::Folder => Icon::Folder,
        ComposerChipKind::Diff => Icon::FileDiff,
        ComposerChipKind::Handoff => Icon::AtSign,
        _ => Icon::Hash,
    };
    let _ = palette;
    icon.render(spec::INLINE_ICON_PX, color)
}

//! `产物 (Artifact)` 页签（`pages/01` §8.3）：计划 / 审阅报告的只读预览。
//!
//! 数据边界（如实披露，不伪造联动）：产物正文来自会话时间线的产物卡片，
//! 右栏只做**只读预览 + 复制**；「批准执行」这类写入动作留在时间线卡片中完成，
//! 本页签不提供任何写入口。条目通过 [`ArtifactState::set_entries`] 由壳层回填，
//! 未回填时渲染高对比空态而不是空白面板。

use gpui::{Context, Div, div, prelude::*, px};
use soxu_ui::{a11y::A11yExt, markdown::MarkdownView};

use crate::i18n::LocalizedStr;
use crate::i18n::right_panel_text as copy;
use crate::right_panel::{
    PanelHost, RightPanelCommand, RightPanelEmpty, RightPanelState, cmd, widgets,
};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};

/// 产物类别（决定图标与排序语义）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArtifactKind {
    /// 执行计划。
    #[default]
    Plan,
    /// 审阅报告。
    Review,
    /// 摘要 / 交接说明。
    Summary,
}

impl ArtifactKind {
    /// 线性矢量图标（禁止 Unicode 占位字形）。
    pub const fn icon(self) -> soxu_ui::Icon {
        use soxu_ui::Icon;
        match self {
            Self::Plan => Icon::FileCode,
            Self::Review => Icon::Eye,
            Self::Summary => Icon::MessageSquare,
        }
    }
}

/// 产物审阅态（只读展示）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArtifactReviewState {
    /// 待审阅。
    #[default]
    Pending,
    /// 已在时间线批准。
    Approved,
    /// 已附加评审意见。
    Noted,
}

impl ArtifactReviewState {
    /// 状态文案。
    pub const fn label(self) -> LocalizedStr {
        match self {
            Self::Pending => copy::ART_PENDING,
            Self::Approved => copy::ART_APPROVED,
            Self::Noted => copy::ART_NOTED,
        }
    }
}

/// 一条产物条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactEntry {
    /// 稳定标识（时间线卡片 id）。
    pub id: String,
    /// 卡片标题。
    pub title: String,
    /// 类别。
    pub kind: ArtifactKind,
    /// 正文（Markdown 源）。
    pub body: String,
    /// 审阅态。
    pub review: ArtifactReviewState,
}

/// 产物页签状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArtifactState {
    /// 条目（按时间线顺序）。
    pub entries: Vec<ArtifactEntry>,
    /// 当前选中条目。
    pub selected: Option<usize>,
}

impl ArtifactState {
    /// 权威工作区切换时失效。
    pub fn reset_for_workspace(&mut self) {
        self.entries.clear();
        self.selected = None;
    }

    /// 回填条目（壳层负责从时间线投影；空列表即空态）。
    pub fn set_entries(&mut self, entries: Vec<ArtifactEntry>) {
        self.entries = entries;
        self.selected = (!self.entries.is_empty()).then_some(0);
    }

    /// 当前选中条目。
    pub fn selected_entry(&self) -> Option<&ArtifactEntry> {
        self.selected.and_then(|index| self.entries.get(index))
    }

    /// 选中条目（越界忽略）。
    pub fn select(&mut self, index: usize) {
        if index < self.entries.len() {
            self.selected = Some(index);
        }
    }

    /// 选择移动（夹紧，不回绕）。
    pub fn select_step(&mut self, delta: i32) {
        if self.entries.is_empty() {
            self.selected = None;
            return;
        }
        let last = i32::try_from(self.entries.len() - 1).unwrap_or(i32::MAX);
        let current = i32::try_from(self.selected.unwrap_or(0)).unwrap_or(0);
        let next = (current + delta).clamp(0, last);
        self.selected = Some(usize::try_from(next).unwrap_or(0));
    }

    /// 首/末项。
    pub fn select_boundary(&mut self, last: bool) {
        self.selected = if self.entries.is_empty() {
            None
        } else {
            Some(if last { self.entries.len() - 1 } else { 0 })
        };
    }

    /// 当前选中条目的非空正文（复制用）。
    pub fn selected_body(&self) -> Option<&str> {
        self.selected_entry()
            .map(|entry| entry.body.as_str())
            .filter(|body| !body.is_empty())
    }
}

/// 产物工具栏：条目计数 + 复制（只读边界显式说明）。
pub(crate) fn artifact_toolbar<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    cx: &mut Context<V>,
) -> gpui::Stateful<Div> {
    let count = state.artifact.entries.len();
    let copy_enabled = state.artifact.selected_body().is_some();
    let copy_button = widgets::toolbar_chip_state(
        "artifact-copy",
        copy::ART_COPY,
        false,
        copy_enabled,
        palette,
        None,
        cx,
    )
    .debug_selector(|| "artifact-copy".into())
    .when(copy_enabled, |button| {
        button.on_click(cmd(cx, RightPanelCommand::CopyArtifact))
    });
    div()
        .id("artifact-toolbar")
        .debug_selector(|| "artifact-toolbar".into())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(sizing::TABBAR_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .bg(widgets::bar_surface(palette))
        .border_b_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .child(
            div()
                .flex_none()
                .text_color(palette.text_tertiary)
                .child(copy::item_count(count)),
        )
        .child(div().flex_1().min_w_0())
        .when(!copy_enabled, |toolbar| {
            toolbar.child(
                div()
                    .id("artifact-copy-disabled-reason")
                    .debug_selector(|| "artifact-copy-disabled-reason".into())
                    .min_w_0()
                    .text_color(palette.text_tertiary)
                    .child(copy::ART_COPY_DISABLED),
            )
        })
        .child(copy_button)
}

/// 产物页签内容区：空态 / 条目列表 + Markdown 只读预览。
pub(crate) fn artifact_body<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    cx: &mut Context<V>,
) -> gpui::AnyElement {
    if state.artifact.entries.is_empty() {
        let empty = RightPanelEmpty {
            title: copy::ART_EMPTY_TITLE.to_owned(),
            description: copy::ART_EMPTY_DESC.to_owned(),
            is_error: false,
            remediation: Some(copy::ART_EMPTY_HINT.to_owned()),
        };
        return div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(spacing::SPACE_3_PX))
            .child(widgets::empty_card(&empty, palette, None, cx))
            .child(
                div()
                    .pt(px(spacing::SPACE_2_PX))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(copy::ART_SOURCE_HINT),
            )
            .into_any_element();
    }

    let mut body = div()
        .id("artifact-body")
        .debug_selector(|| "artifact-body".into())
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full();
    let mut list = div().flex().flex_col().w_full().flex_none();
    for (index, entry) in state.artifact.entries.iter().enumerate() {
        let selected = state.artifact.selected == Some(index);
        let hover_bg = palette.interaction_hover;
        list = list.child(
            div()
                .id(("artifact-row", index))
                .debug_selector(move || format!("artifact-row:{index}"))
                .a11y(gpui::Role::ListBoxOption, entry.title.clone())
                .aria_selected(selected)
                .tab_index(0)
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .h(px(sizing::SIDEBAR_ROW_HEIGHT_PX))
                .pl(px(spacing::SPACE_3_PX))
                .pr(px(widgets::SCROLLBAR_SAFE_RIGHT_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .text_size(px(typography::TEXT_CAPTION_PX))
                .hover(move |style| style.bg(hover_bg))
                .cursor_pointer()
                .when(selected, |row| row.bg(palette.interaction_selected))
                .on_click(cmd(cx, RightPanelCommand::SelectArtifact(index)))
                .child(widgets::row_icon(entry.kind.icon(), palette.text_tertiary))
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
                        .child(entry.title.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(palette.text_tertiary)
                        .child(entry.review.label()),
                ),
        );
    }
    body = body.child(list);

    if let Some((index, entry)) = state.artifact.selected.and_then(|index| {
        state
            .artifact
            .entries
            .get(index)
            .map(|entry| (index, entry))
    }) {
        body = body.child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .pl(px(spacing::SPACE_3_PX))
                .pr(px(widgets::SCROLLBAR_SAFE_RIGHT_PX))
                .py(px(spacing::SPACE_2_PX))
                .bg(palette.surface_canvas)
                .child(
                    div()
                        .pb(px(spacing::SPACE_1_PX))
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(copy::ART_READONLY_HINT),
                )
                .child(
                    div()
                        .id("artifact-preview-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(MarkdownView::from_markdown(
                            ("artifact-preview", index),
                            &entry.body,
                        )),
                ),
        );
    }
    body.into_any_element()
}

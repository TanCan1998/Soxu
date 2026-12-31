//! 时间线视图的纯布局辅助、卡片 UI 状态与测试探针（由 `mod.rs` 统一再导出）。

use std::collections::{BTreeMap, BTreeSet, HashMap};

use soxu_protocol::ApprovalResolutionKind;

use crate::timeline::model::{RowId, TURN_GAP_PX, TimelineSnapshot, estimate_height_px};
use crate::timeline::window;

#[derive(Clone, Debug, Default)]
pub(crate) struct ApprovalUiState {
    pub(super) guidance_open: bool,
    pub(super) pending: bool,
    pub(super) pending_action: Option<ApprovalResolutionKind>,
    pub(super) error: Option<String>,
    /// `error` 的显式 UI 结构化来源；外部文本为 `None`。
    pub(super) error_source: Option<crate::i18n::LocalizedSource>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AskUiState {
    pub(super) current: usize,
    pub(super) selections: BTreeMap<String, BTreeSet<String>>,
    pub(super) pending: bool,
    pub(super) error: Option<String>,
    /// `error` 的显式 UI 结构化来源；外部文本为 `None`。
    pub(super) error_source: Option<crate::i18n::LocalizedSource>,
}

/// 首帧布局前的保守高度估算。
///
/// 输入舱的实际高度会随草稿、队列、状态提示和移交开关变化，只能通过
/// [`soxu_ui::measure::PrepaintMeasure`] 测量。这里仅用于首帧，且主动
/// 扣除 Tab 条和默认输入舱，避免在实测值到达前高估虚拟视口。
pub(crate) fn fallback_viewport_height(window_height: f32) -> f32 {
    (window_height
        - crate::theme::tokens::sizing::TITLEBAR_HEIGHT_PX
        - crate::theme::tokens::sizing::STATUSBAR_HEIGHT_PX
        - crate::theme::tokens::sizing::TABBAR_HEIGHT_PX
        - 112.0)
        .max(0.0)
}

pub(crate) const VIEWPORT_HEIGHT_EPSILON_PX: f32 = 0.5;

/// 当前视图展开态下的行高度量与轮次顶部偏移。
pub(crate) fn layout_for(
    snapshot: &TimelineSnapshot,
    expanded: &HashMap<RowId, bool>,
) -> (window::RowMetrics, Vec<f32>) {
    let rows = snapshot.rows();
    let metrics = window::RowMetrics::from_heights(
        rows.iter()
            .enumerate()
            .map(|(index, row)| {
                estimate_height_px(
                    row.kind,
                    expanded.get(&row.id).copied().unwrap_or(row.expanded),
                    row.body_lines,
                ) + if index + 1 < rows.len() {
                    TURN_GAP_PX
                } else {
                    0.0
                }
            })
            .collect(),
    );
    let turn_tops = snapshot
        .turns()
        .iter()
        .map(|turn| metrics.top_of(turn.first_row))
        .collect();
    (metrics, turn_tops)
}

/// 时间线渲染消费的排版签名字段；界面字号缩放用户气泡等界面文字，变化必须触发重绘。
#[derive(PartialEq)]
pub(crate) struct RenderedTypography {
    ui_family: gpui::SharedString,
    ui_size_px: f32,
    code_family: gpui::SharedString,
    ui_line_height: f32,
    code_size_px: f32,
    tab_size: u8,
    code_word_wrap: bool,
    show_line_numbers: bool,
    code_ligatures: bool,
}

pub(crate) fn rendered_typography(cx: &gpui::App) -> RenderedTypography {
    let typography = soxu_ui::theme::typography::current(cx);
    let code_family = typography.effective_code_family();
    RenderedTypography {
        ui_family: typography.ui_family,
        ui_size_px: typography.ui_size_px,
        code_family,
        ui_line_height: typography.ui_line_height,
        code_size_px: typography.code_size_px,
        tab_size: typography.tab_size,
        code_word_wrap: typography.code_word_wrap,
        show_line_numbers: typography.show_line_numbers,
        code_ligatures: typography.code_ligatures,
    }
}

/// 工具卡伪命令行/输出预览与审批命令块共用的已解析代码字体族、字号及连字。
pub(crate) fn resolved_code(cx: &gpui::App) -> (gpui::SharedString, f32, gpui::FontFeatures) {
    let typography = soxu_ui::theme::typography::current(cx);
    (
        typography.effective_code_family(),
        typography.code_size_px,
        typography.code_font_features(),
    )
}

#[cfg(test)]
pub(crate) type AssistantLayout = (
    gpui::Point<gpui::Pixels>,
    gpui::Bounds<gpui::Pixels>,
    gpui::Bounds<gpui::Pixels>,
);

#[cfg(test)]
thread_local! {
    pub(crate) static ASSISTANT_LAYOUTS: std::cell::RefCell<BTreeMap<RowId, AssistantLayout>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

#[cfg(test)]
pub(crate) fn assistant_layout(row_id: RowId) -> Option<AssistantLayout> {
    ASSISTANT_LAYOUTS.with_borrow(|rows| rows.get(&row_id).copied())
}

#[cfg(test)]
pub(crate) const CARD_FONT_SURFACE_TOOL_PSEUDO: &str = "tool-pseudo";
#[cfg(test)]
pub(crate) const CARD_FONT_SURFACE_TOOL_PREVIEW: &str = "tool-preview";
#[cfg(test)]
pub(crate) const CARD_FONT_SURFACE_APPROVAL_COMMAND: &str = "approval-command";

#[cfg(test)]
thread_local! {
    /// 测试辅助：记录工具卡/审批卡各代码表面在真实渲染路径里实际采用的字体族与字号。
    pub(crate) static CARD_CODE_FAMILIES: std::cell::RefCell<BTreeMap<(gpui::EntityId, RowId, &'static str), String>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
    pub(crate) static CARD_CODE_SIZES: std::cell::RefCell<BTreeMap<(gpui::EntityId, RowId, &'static str), f32>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
    pub(crate) static CARD_CODE_FEATURES: std::cell::RefCell<BTreeMap<(gpui::EntityId, RowId, &'static str), gpui::FontFeatures>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

#[cfg(test)]
pub(crate) fn card_code_features_probe(
    view: gpui::EntityId,
    row_id: RowId,
    surface: &'static str,
) -> impl gpui::IntoElement {
    soxu_ui::measure::PrepaintMeasure::new(move |_, window, _| {
        CARD_CODE_FEATURES.with_borrow_mut(|features| {
            features.insert((view, row_id, surface), window.text_style().font_features);
        });
    })
}

#[cfg(test)]
pub(crate) fn record_card_code_family(
    view: gpui::EntityId,
    row_id: RowId,
    surface: &'static str,
    family: &gpui::SharedString,
    size_px: f32,
) {
    CARD_CODE_FAMILIES.with_borrow_mut(|families| {
        families.insert((view, row_id, surface), family.to_string());
    });
    CARD_CODE_SIZES.with_borrow_mut(|sizes| {
        sizes.insert((view, row_id, surface), size_px);
    });
}

#[cfg(test)]
pub(crate) fn rendered_card_code_family(
    view: gpui::EntityId,
    row_id: RowId,
    surface: &'static str,
) -> Option<String> {
    CARD_CODE_FAMILIES.with_borrow(|families| families.get(&(view, row_id, surface)).cloned())
}

#[cfg(test)]
pub(crate) fn rendered_card_code_size(
    view: gpui::EntityId,
    row_id: RowId,
    surface: &'static str,
) -> Option<f32> {
    CARD_CODE_SIZES.with_borrow(|sizes| sizes.get(&(view, row_id, surface)).copied())
}

#[cfg(test)]
pub(crate) fn clear_card_code_families() {
    CARD_CODE_FAMILIES.with_borrow_mut(BTreeMap::clear);
    CARD_CODE_SIZES.with_borrow_mut(BTreeMap::clear);
    CARD_CODE_FEATURES.with_borrow_mut(BTreeMap::clear);
}

//! 右栏共享原子：空态卡、列表提示条、工具栏药丸按钮与过滤槽。
//!
//! 所有「没有数据」的形态都从这里出，保证读起来是同一套语言：
//! 加载骨架不说成空、能力缺失不说成失败、失败必须带修复路径。
//! 文案统一引用 [`crate::i18n::right_panel_text`]，渲染文件不写裸字面量。

use gpui::{AnyElement, Context, Div, Entity, Hsla, SharedString, Stateful, div, prelude::*, px};
use soxu_ui::{TypographyExt, a11y::A11yExt, components::Skeleton, rhythm, text_input::TextField};

use crate::right_panel::PanelHost;
use crate::right_panel::act;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 空态/错误态卡片内容。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RightPanelEmpty {
    /// 主文案。
    pub title: String,
    /// 说明文案。
    pub description: String,
    /// 是否为错误态（错误态用绯红描边高亮）。
    pub is_error: bool,
    /// 可执行修复建议（空态/失败/降级态必须给出）。
    pub remediation: Option<String>,
}

/// UI 生成的右栏提示（标题/分段说明/处置建议）显式结构化来源。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LocalizedNoticeText {
    /// 标题来源。
    pub(crate) title: crate::i18n::LocalizedSource,
    /// 说明分段来源（按当前语言分隔符拼接）。
    pub(crate) description_parts: Vec<crate::i18n::LocalizedSource>,
    /// 说明分段分隔符词典键。
    pub(crate) description_separator: &'static str,
    /// 处置建议来源。
    pub(crate) remediation: Option<crate::i18n::LocalizedSource>,
}

impl LocalizedNoticeText {
    pub(crate) fn new(
        title: crate::i18n::LocalizedSource,
        description_parts: Vec<crate::i18n::LocalizedSource>,
        description_separator: &'static str,
        remediation: Option<crate::i18n::LocalizedSource>,
    ) -> Self {
        Self {
            title,
            description_parts,
            description_separator,
            remediation,
        }
    }

    fn description(&self) -> String {
        let separator = crate::i18n::tr(self.description_separator);
        self.description_parts
            .iter()
            .map(crate::i18n::LocalizedSource::render)
            .collect::<Vec<_>>()
            .join(separator)
    }

    /// 按当前语言渲染为右栏提示。
    pub(crate) fn render_empty(&self) -> RightPanelEmpty {
        RightPanelEmpty {
            title: self.title.render(),
            description: self.description(),
            is_error: false,
            remediation: self
                .remediation
                .as_ref()
                .map(crate::i18n::LocalizedSource::render),
        }
    }

    /// 语言切换时就地刷新已存储的提示文案。
    pub(crate) fn relocalize_into(&self, target: &mut RightPanelEmpty) {
        target.title = self.title.render();
        target.description = self.description();
        target.remediation = self
            .remediation
            .as_ref()
            .map(crate::i18n::LocalizedSource::render);
    }
}

/// 右侧叠加滚动条安全留白：`13px` 轨道（含内缩）之外保留可读间隙，避免压住数字与操作键。
pub(crate) const SCROLLBAR_SAFE_RIGHT_PX: f32 = spacing::SPACE_4_PX;

/// 携带 alpha 的颜色副本（柔和行底色，不新增令牌）。
pub(crate) fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla { a: alpha, ..color }
}

/// 右栏页签条/工具栏底色：Solid 沿用侧栏底色零变化；毛玻璃纸面内改为透明，
/// 避免 `surface_sidebar` 再叠在 `surface_card` 纸面上形成双重半透明灰带。
pub(crate) fn bar_surface(palette: &Palette) -> Hsla {
    if palette.material == soxu_ui::SurfaceMaterial::Solid {
        palette.surface_sidebar
    } else {
        Hsla {
            a: 0.0,
            ..palette.surface_sidebar
        }
    }
}

/// 空态/错误态/降级态卡片：最小高度 160px，标题 + 说明 + 修复建议 + 可选重试。
pub(crate) fn empty_card<V: PanelHost>(
    empty: &RightPanelEmpty,
    palette: &crate::theme::gpui_colors::Palette,
    retry: Option<WorkbenchAction>,
    cx: &mut Context<V>,
) -> Div {
    let mut card = div()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(spacing::SPACE_1_5_PX))
        .min_h(px(crate::right_panel::EMPTY_STATE_HEIGHT_PX))
        .w_full()
        .p(px(rhythm::GAP_GROUP_PX))
        .bg(palette.surface_card)
        .rounded(px(radius::RADIUS_MD_PX));
    if empty.is_error {
        card = card.border_1().border_color(palette.semantic_danger);
    }
    card = card.child(
        div()
            .debug_selector(|| "right-panel-empty-title".into())
            .text_title_app(palette, cx)
            .child(empty.title.clone()),
    );
    card = card.child(
        div()
            .text_meta_app(palette, cx)
            .child(empty.description.clone()),
    );
    if let Some(remediation) = &empty.remediation {
        card = card.child(div().text_meta_app(palette, cx).child(remediation.clone()));
    }
    if let Some(action) = retry {
        card = card.child(
            toolbar_chip(
                "empty-retry",
                crate::i18n::right_panel_text::COMMON_RETRY,
                true,
                palette,
                action,
                cx,
            )
            .mt(px(rhythm::CARD_PAD_PX))
            .h(px(rhythm::PILL_HEIGHT_LG_PX))
            .px(px(rhythm::CARD_PAD_PX))
            .flex()
            .items_center()
            .justify_center()
            .text_body_strong_app(palette, cx),
        );
    }
    card
}

/// 列表级提示条（未跟踪未纳入比较 / 预算截断）：不抢眼但必须可见。
pub(crate) fn notice_banner(
    notice: &RightPanelEmpty,
    palette: &crate::theme::gpui_colors::Palette,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .w_full()
        .px(px(spacing::SPACE_3_PX))
        .py(px(spacing::SPACE_1_5_PX))
        .bg(palette.surface_card)
        .border_b_1()
        .border_color(palette.border_hairline)
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(if notice.is_error {
                    palette.semantic_danger
                } else {
                    palette.text_secondary
                })
                .child(notice.title.clone()),
        )
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(notice.description.clone()),
        )
}

/// 加载态脉冲骨架屏：中性灰 `Skeleton` 条带，自动尊重减弱动效与窗口失活停表。
///
/// `id_prefix` 与行下标组成稳定元素 ID；`widths` 指定每条骨架的宽度（px）。
pub(crate) fn loading_skeleton(id_prefix: &'static str, widths: &[f32]) -> Div {
    div()
        .debug_selector(move || format!("loading-skeleton:{id_prefix}"))
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .w_full()
        .p(px(spacing::SPACE_3_PX))
        .children(widths.iter().enumerate().map(|(index, width)| {
            div().flex_none().child(Skeleton::new(
                (id_prefix, index),
                *width,
                typography::TEXT_CAPTION_PX,
            ))
        }))
}

/// 工具栏药丸按钮（可禁用）：`enabled = false` 时去掉点击并降为弱化文本。
///
/// 禁用态是真实状态（例如终端未运行时清屏/复制没有意义），不是「画了不响应」：
/// 它同时带 `aria_label`，让读屏用户知道这个控件现在不可用。
#[allow(clippy::too_many_arguments)]
pub(crate) fn toolbar_chip_state<V: PanelHost>(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    emphasis: bool,
    enabled: bool,
    palette: &crate::theme::gpui_colors::Palette,
    action: Option<WorkbenchAction>,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    let label: SharedString = label.into();
    let id: SharedString = id.into();
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let mut chip = div()
        .id(id)
        .flex_none()
        .px(px(spacing::SPACE_1_5_PX))
        .py(px(spacing::SPACE_HALF_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .text_size(px(typography::TEXT_MICRO_PX))
        .a11y_button(label.clone())
        .a11y_disabled(!enabled)
        .tab_index(0)
        .tab_stop(enabled)
        .border_1()
        .border_color(gpui::transparent_black())
        .child(label);
    if enabled {
        chip = chip
            .hover(move |style| style.bg(hover_bg))
            .active(move |style| style.bg(pressed_bg))
            .focus_visible(|style| style.border_color(palette.border_focus_ring))
            .cursor_pointer();
        if let Some(action) = action {
            chip = chip.on_click(act(cx, action));
        }
        chip = if emphasis {
            chip.bg(palette.surface_raised)
                .border_1()
                .border_color(palette.border_subtle)
                .text_color(palette.text_secondary)
        } else {
            chip.text_color(palette.text_tertiary)
        };
    } else {
        chip = chip.text_color(palette.text_tertiary);
    }
    chip
}

/// 工具栏药丸按钮：点击触发 `action`，带 hover / pressed 反馈。
pub(crate) fn toolbar_chip<V: PanelHost>(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    emphasis: bool,
    palette: &crate::theme::gpui_colors::Palette,
    action: WorkbenchAction,
    cx: &mut Context<V>,
) -> Stateful<Div> {
    toolbar_chip_state(id, label, emphasis, true, palette, Some(action), cx)
}

/// 单行 Diff 工具栏：窄栏保留图标热区，宽栏显示文字，动作与可访问名称一致。
pub(crate) fn diff_toolbar_action<V: PanelHost>(
    id: &'static str,
    label: crate::i18n::LocalizedStr,
    icon: soxu_ui::Icon,
    compact: bool,
    palette: &Palette,
    action: WorkbenchAction,
    cx: &mut Context<V>,
) -> AnyElement {
    let control = if compact {
        let weak = cx.weak_entity();
        soxu_ui::components::IconButton::new(id, icon, label)
            .compact(true)
            .on_click(move |window, cx| {
                let _ = weak.update(cx, |this, cx| {
                    this.dispatch_panel(action.clone(), window, cx)
                });
            })
            .into_any_element()
    } else {
        toolbar_chip(id, label, false, palette, action, cx)
            .h(px(32.0))
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_meta_app(palette, cx)
            .into_any_element()
    };
    div()
        .debug_selector(move || id.into())
        .flex_shrink_0()
        .child(control)
        .into_any_element()
}

/// 输入始终可聚焦；占位文案由桌面层按当前语言动态叠加。
pub(crate) fn filter_slot(
    slot_id: &'static str,
    field: &Entity<TextField>,
    placeholder: crate::i18n::LocalizedStr,
    palette: &Palette,
) -> Stateful<Div> {
    div()
        .id(slot_id)
        .debug_selector(move || slot_id.into())
        .flex_1()
        .min_w_0()
        .child(crate::ui::input_refresh::PlaceholderInput::new(
            field,
            placeholder,
            palette,
        ))
}

/// 线性矢量图标（统一 `14px`，禁止 Unicode 占位字形）。
pub(crate) fn row_icon(icon: soxu_ui::Icon, color: Hsla) -> impl IntoElement {
    icon.render(ICON_INLINE_PX, color)
}

/// 行内图标尺寸（`14px` 已在 tokens.json 登记）。
pub(crate) const ICON_INLINE_PX: f32 = 14.0;

#[cfg(test)]
mod tests {
    use super::*;
    use soxu_ui::SurfaceMaterial;

    #[test]
    fn bar_surface_is_transparent_only_on_glass_materials() {
        let solid = Palette::dark();
        assert_eq!(
            bar_surface(&solid),
            solid.surface_sidebar,
            "Solid 工具栏保持原侧栏底色零变化"
        );
        for material in [
            SurfaceMaterial::Mica,
            SurfaceMaterial::MicaAlt,
            SurfaceMaterial::Acrylic,
        ] {
            let glass = Palette::dark().with_material(material);
            assert_eq!(
                bar_surface(&glass).a,
                0.0,
                "{material:?} 工具栏必须透明，避免在纸面上双重半透明叠加发灰"
            );
        }
    }
}

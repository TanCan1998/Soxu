//! 排版配置（GPUI `Global`）：界面铬层 `sp()` 与内容表面 `px()` 双尺度隔离。
//!
//! 参考 `design-system/soxu/MASTER.md` §3.1：界面铬层（按钮、页签、侧栏标题）随
//! 宿主 `window.set_rem_size` 等比缩放，一律用 [`sp`]；对话、代码、Diff、终端等内容
//! 表面使用固定逻辑像素 [`px`](TypographyConfig::px)，由本配置统一托管字体族、字号、
//! 行高、换行、行号、连字与 Tab 宽度。
//!
//! 未初始化本全局时，所有读取点回落到 [`TypographyConfig::default`]，其值与原硬编码
//! 常量完全一致（`FONT_SANS` / `FONT_UI_SIZE_PX` / `FONT_MONO` / `13px`），因此既有
//! 单测与宿主行为不变。

use gpui::{App, FontFeatures, Global, Pixels, Rems, SharedString, px, rems};
use std::sync::{Arc, LazyLock};

use super::tokens;

/// 字体与内容排版配置。
#[derive(Clone, Debug, PartialEq)]
pub struct TypographyConfig {
    /// 界面字体族（CSS 字体栈字符串）。
    pub ui_family: SharedString,
    /// 界面基准字号（逻辑 px），同时作为 `sp()` 的 1rem 基准。
    pub ui_size_px: f32,
    /// 界面行高倍数（相对 `ui_size_px`）。
    pub ui_line_height: f32,
    /// 代码 / 等宽字体族。
    pub code_family: SharedString,
    /// 代码字体是否跟随界面字体（开启时 [`Self::effective_code_family`] 返回界面族）。
    pub code_follows_ui: bool,
    /// 代码字号（逻辑 px）。
    pub code_size_px: f32,
    /// 代码内容是否自动换行；关闭时由唯一横滚条承接。
    pub code_word_wrap: bool,
    /// 代码视图是否显示行号槽。
    pub show_line_numbers: bool,
    /// 是否启用连字。
    pub code_ligatures: bool,
    /// Tab 展开宽度（列数，1..=8）。
    pub tab_size: u8,
}

impl Default for TypographyConfig {
    fn default() -> Self {
        Self {
            ui_family: SharedString::from(tokens::typography::FONT_SANS),
            ui_size_px: tokens::typography::FONT_UI_SIZE_PX,
            ui_line_height: 1.45,
            code_family: SharedString::from(tokens::typography::FONT_MONO),
            code_follows_ui: false,
            code_size_px: tokens::typography::FONT_CODE_SIZE_PX,
            code_word_wrap: true,
            show_line_numbers: false,
            code_ligatures: tokens::typography::CODE_LIGATURES,
            tab_size: 4,
        }
    }
}

impl TypographyConfig {
    /// 更新界面字号（宿主字体缩放入口）。
    pub fn with_ui_size_px(mut self, size_px: f32) -> Self {
        self.ui_size_px = size_px.clamp(9.0, 32.0);
        self
    }

    /// 更新代码字号（内容表面入口）。
    pub fn with_code_size_px(mut self, size_px: f32) -> Self {
        self.code_size_px = size_px.clamp(8.0, 40.0);
        self
    }

    /// 实际生效的代码字体族。
    ///
    /// [`Self::code_follows_ui`] 为真时返回界面字体，与 `pages/07` 的「跟随界面字体」
    /// 单选一致；否则返回托管等宽字体。
    pub fn effective_code_family(&self) -> SharedString {
        if self.code_follows_ui {
            self.ui_family.clone()
        } else {
            self.code_family.clone()
        }
    }

    /// 代码字体的 OpenType 连字特性，适用于容器样式及显式文本运行。
    ///
    /// 同时控制上下文替换 `calt` 与标准连字 `liga`：开启时显式传入 1，
    /// 关闭时显式传入 0，避免字体或平台默认开启连字。实际替换取决于字体支持。
    pub fn code_font_features(&self) -> FontFeatures {
        static ENABLED: LazyLock<FontFeatures> =
            LazyLock::new(|| FontFeatures(Arc::new(vec![("calt".into(), 1), ("liga".into(), 1)])));
        static DISABLED: LazyLock<FontFeatures> =
            LazyLock::new(|| FontFeatures(Arc::new(vec![("calt".into(), 0), ("liga".into(), 0)])));
        if self.code_ligatures {
            ENABLED.clone()
        } else {
            DISABLED.clone()
        }
    }

    /// 代码行高（逻辑 px）：字号 × 1.55，与既有 `CodeView` 度量一致。
    pub fn code_line_height(&self) -> Pixels {
        px(self.code_size_px * 1.55)
    }

    /// 界面行高（逻辑 px）。
    pub fn ui_line_height_px(&self) -> Pixels {
        px(self.ui_size_px * self.ui_line_height)
    }

    /// 界面铬层尺寸：设计像素 → rem，随 `window.set_rem_size` 等比缩放。
    pub fn sp(&self, design_px: f32) -> Rems {
        if self.ui_size_px <= 0.0 {
            return rems(design_px / tokens::typography::FONT_UI_SIZE_PX);
        }
        rems(design_px / self.ui_size_px)
    }

    /// 内容表面尺寸：设计像素 → 逻辑像素，不随界面缩放。
    pub fn px(&self, design_px: f32) -> Pixels {
        px(design_px)
    }

    /// 归一化后的 Tab 宽度（1..=8）。
    pub fn tab_width(&self) -> usize {
        usize::from(self.tab_size.clamp(1, 8))
    }
}

impl Global for TypographyConfig {}

/// 读取全局排版配置；未初始化时返回设计默认值。
pub fn current(cx: &App) -> TypographyConfig {
    if cx.has_global::<TypographyConfig>() {
        cx.global::<TypographyConfig>().clone()
    } else {
        TypographyConfig::default()
    }
}

/// 覆盖全局排版配置。
pub fn set(config: TypographyConfig, cx: &mut App) {
    cx.set_global(config);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_ligatures_explicitly_enable_and_disable_both_features() {
        for enabled in [true, false] {
            let config = TypographyConfig {
                code_ligatures: enabled,
                ..Default::default()
            };
            let value = u32::from(enabled);
            assert_eq!(
                config.code_font_features().tag_value_list(),
                &[("calt".to_owned(), value), ("liga".to_owned(), value)]
            );
        }
    }

    #[test]
    fn defaults_match_the_existing_hardcoded_typography() {
        let config = TypographyConfig::default();
        assert_eq!(config.ui_family, tokens::typography::FONT_SANS);
        assert_eq!(config.code_family, tokens::typography::FONT_MONO);
        assert_eq!(config.code_size_px, 13.0);
        assert_eq!(config.effective_code_family(), config.code_family);
        assert_eq!(config.code_line_height(), px(13.0 * 1.55));
    }

    #[test]
    fn code_follows_ui_switches_the_effective_family_and_clamps_sizes() {
        let config = TypographyConfig {
            code_follows_ui: true,
            ..TypographyConfig::default()
        };
        assert_eq!(config.effective_code_family(), config.ui_family);
        assert_eq!(
            TypographyConfig::default()
                .with_code_size_px(2.0)
                .code_size_px,
            8.0
        );
        assert_eq!(
            TypographyConfig::default()
                .with_ui_size_px(100.0)
                .ui_size_px,
            32.0
        );
        assert_eq!(
            TypographyConfig {
                tab_size: 0,
                ..TypographyConfig::default()
            }
            .tab_width(),
            1
        );
    }

    #[test]
    fn sp_scales_with_the_ui_size_while_px_stays_fixed() {
        let config = TypographyConfig::default().with_ui_size_px(18.0);
        assert_eq!(config.sp(18.0), rems(1.0));
        assert_eq!(config.px(18.0), px(18.0));
    }

    #[gpui::test]
    fn global_falls_back_to_defaults_before_installation(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert!(!cx.has_global::<TypographyConfig>());
            assert_eq!(current(cx), TypographyConfig::default());
            set(TypographyConfig::default().with_code_size_px(16.0), cx);
            assert_eq!(current(cx).code_size_px, 16.0);
        });
    }
}

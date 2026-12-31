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

use gpui::{
    App, FontFeatures, FontWeight, Global, Pixels, Rems, SharedString, Styled, px, relative, rems,
};
use std::sync::{Arc, LazyLock};

use super::Palette;
use super::tokens;

/// 全局亲密性间距与控件几何节奏常量（方向一 · 静谧纸面）。
///
/// 统一托管栏高、分段控件、输入框、导航行、胶囊标签与容器留白，供 `soxu-ui`
/// 共享组件与 `soxu-desktop` 视图同源复用，避免各处散落魔法数字。
pub mod rhythm {
    use super::tokens;

    /// 亲密间距（标题与副标、主名称与说明之间）。
    pub const GAP_TIGHT_PX: f32 = 4.0;
    /// 内部紧凑间距（触发键与浮层、图标与文案之间）。
    pub const GAP_INNER_PX: f32 = 8.0;
    /// 卡片内常规区块间距。
    pub const GAP_CARD_PX: f32 = 12.0;
    /// 章节与设置行垂直节奏间距。
    pub const GAP_SECTION_PX: f32 = 20.0;
    /// 大分组之间外间距。
    pub const GAP_GROUP_PX: f32 = 24.0;
    /// 可滚动视图底部呼吸留白。
    pub const SCROLL_BOTTOM_PAD_PX: f32 = 28.0;

    /// 顶部栏 / 会话 Tab 栏 / 右侧面板 Tab 栏 / 顶部悬浮展开工具条统一高度。
    pub const BAR_HEIGHT_PX: f32 = tokens::sizing::TITLEBAR_HEIGHT_PX;

    /// 分段控制器外框高度。
    pub const SEGMENTED_HEIGHT_PX: f32 = 38.0;
    /// 分段控制器内边距（轨道与滑块间隙）。
    pub const SEGMENTED_PAD_PX: f32 = 4.0;
    /// 分段控制器内部滑块高度。
    pub const SEGMENTED_ITEM_HEIGHT_PX: f32 = 30.0;

    /// 标准单行输入框高度。
    pub const INPUT_HEIGHT_PX: f32 = 38.0;
    /// 大号输入框高度。
    pub const INPUT_HEIGHT_LG_PX: f32 = 40.0;
    /// 输入框与舒适按钮水平内边距。
    pub const INPUT_PAD_X_PX: f32 = 14.0;

    /// 导航行最小高度（单行）。
    pub const NAV_ROW_MIN_HEIGHT_PX: f32 = 36.0;
    /// 导航行舒适高度。
    pub const NAV_ROW_COMFORT_HEIGHT_PX: f32 = 38.0;

    /// 常规胶囊标签 / 紧凑胶囊按钮高度。
    pub const PILL_HEIGHT_PX: f32 = 30.0;
    /// 大号胶囊按钮高度。
    pub const PILL_HEIGHT_LG_PX: f32 = 34.0;
    /// 常规胶囊水平内边距。
    pub const PILL_PAD_X_PX: f32 = 12.0;
    /// 大号胶囊水平内边距。
    pub const PILL_PAD_X_LG_PX: f32 = 14.0;

    /// 紧凑状态徽标高度。
    pub const COMPACT_PILL_HEIGHT_PX: f32 = 26.0;
    /// 紧凑状态徽标高档高度。
    pub const COMPACT_PILL_HEIGHT_LG_PX: f32 = 28.0;
    /// 紧凑状态徽标水平内边距。
    pub const COMPACT_PILL_PAD_X_PX: f32 = 10.0;

    /// 双列健康矩阵微缩能力徽标高度。
    pub const MATRIX_BADGE_HEIGHT_PX: f32 = 24.0;
    /// 双列健康矩阵微缩能力徽标水平内边距。
    pub const MATRIX_BADGE_PAD_X_PX: f32 = 8.0;

    /// 常规卡片内边距。
    pub const CARD_PAD_PX: f32 = 16.0;
    /// 宽裕卡片内边距。
    pub const CARD_PAD_LG_PX: f32 = 20.0;

    /// 常规模态对话框内边距。
    pub const MODAL_PAD_PX: f32 = 20.0;
    /// 宽裕模态对话框内边距。
    pub const MODAL_PAD_LG_PX: f32 = 24.0;
}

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

    /// 当前界面字号相对设计基准（14px）的等比缩放系数。
    pub fn ui_scale(&self) -> f32 {
        (self.ui_size_px / tokens::typography::FONT_UI_SIZE_PX).clamp(0.6, 2.5)
    }

    /// 将设计稿字号（px）按当前 [`Self::ui_scale`] 换算为逻辑像素。
    pub fn scaled_px(&self, design_px: f32) -> Pixels {
        px(design_px * self.ui_scale())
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

/// 统一排版层次样式扩展（方向一 · 静谧纸面）。
///
/// 收敛 Hero / Title / Body Strong / Body / Meta 五级排版体系，自动绑定
/// 字号缩放、字重、相对行高与三级灰度颜色，确保全端视觉层次一致。
pub trait TypographyExt: Styled + Sized {
    /// 空态主问候 Hero 级大标题：`24px SemiBold · 1.3 · text_primary`。
    fn text_hero(self, palette: &Palette, typo: &TypographyConfig) -> Self {
        self.text_size(typo.scaled_px(tokens::typography::TEXT_HERO_PX))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(relative(1.3))
            .text_color(palette.text_primary)
    }

    /// 面板与弹窗主标题：`17px SemiBold · 1.4 · text_primary`。
    fn text_title(self, palette: &Palette, typo: &TypographyConfig) -> Self {
        self.text_size(typo.scaled_px(tokens::typography::TEXT_TITLE_PX))
            .font_weight(FontWeight::SEMIBOLD)
            .line_height(relative(1.4))
            .text_color(palette.text_primary)
    }

    /// 强调正文（设置行名称、卡片主标题）：`14px Medium · 1.5 · text_primary`。
    fn text_body_strong(self, palette: &Palette, typo: &TypographyConfig) -> Self {
        self.text_size(typo.scaled_px(tokens::typography::TEXT_BODY_PX))
            .font_weight(FontWeight::MEDIUM)
            .line_height(relative(1.5))
            .text_color(palette.text_primary)
    }

    /// 常规正文：`14px Normal · 1.6 · text_secondary`。
    fn text_body(self, palette: &Palette, typo: &TypographyConfig) -> Self {
        self.text_size(typo.scaled_px(tokens::typography::TEXT_BODY_PX))
            .font_weight(FontWeight::NORMAL)
            .line_height(relative(1.6))
            .text_color(palette.text_secondary)
    }

    /// 弱化元信息（时间、路径、说明文案）：`12px Normal · 1.5 · text_muted`。
    fn text_meta(self, palette: &Palette, typo: &TypographyConfig) -> Self {
        self.text_size(typo.scaled_px(tokens::typography::TEXT_CAPTION_PX))
            .font_weight(FontWeight::NORMAL)
            .line_height(relative(1.5))
            .text_color(palette.text_muted())
    }

    /// 默认缩放下的 Hero 级大标题（适用于无 `App` 的纯构建函数）。
    fn text_hero_default(self, palette: &Palette) -> Self {
        self.text_hero(palette, &TypographyConfig::default())
    }

    /// 默认缩放下的面板主标题（适用于无 `App` 的纯构建函数）。
    fn text_title_default(self, palette: &Palette) -> Self {
        self.text_title(palette, &TypographyConfig::default())
    }

    /// 默认缩放下的强调正文（适用于无 `App` 的纯构建函数）。
    fn text_body_strong_default(self, palette: &Palette) -> Self {
        self.text_body_strong(palette, &TypographyConfig::default())
    }

    /// 默认缩放下的常规正文（适用于无 `App` 的纯构建函数）。
    fn text_body_default(self, palette: &Palette) -> Self {
        self.text_body(palette, &TypographyConfig::default())
    }

    /// 默认缩放下的弱化元信息（适用于无 `App` 的纯构建函数）。
    fn text_meta_default(self, palette: &Palette) -> Self {
        self.text_meta(palette, &TypographyConfig::default())
    }

    /// 读取全局 [`TypographyConfig`] 应用 Hero 级大标题样式。
    fn text_hero_app(self, palette: &Palette, cx: &App) -> Self {
        let typo = current(cx);
        self.text_hero(palette, &typo)
    }

    /// 读取全局 [`TypographyConfig`] 应用面板主标题样式。
    fn text_title_app(self, palette: &Palette, cx: &App) -> Self {
        let typo = current(cx);
        self.text_title(palette, &typo)
    }

    /// 读取全局 [`TypographyConfig`] 应用强调正文样式。
    fn text_body_strong_app(self, palette: &Palette, cx: &App) -> Self {
        let typo = current(cx);
        self.text_body_strong(palette, &typo)
    }

    /// 读取全局 [`TypographyConfig`] 应用常规正文样式。
    fn text_body_app(self, palette: &Palette, cx: &App) -> Self {
        let typo = current(cx);
        self.text_body(palette, &typo)
    }

    /// 读取全局 [`TypographyConfig`] 应用弱化元信息样式。
    fn text_meta_app(self, palette: &Palette, cx: &App) -> Self {
        let typo = current(cx);
        self.text_meta(palette, &typo)
    }
}

impl<T: Styled + Sized> TypographyExt for T {}

#[cfg(test)]
#[path = "typography_tests.rs"]
mod tests;

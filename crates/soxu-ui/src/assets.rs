//! 内嵌矢量图标：同一份 1.75px 线性 SVG 既供 `svg()` 渲染，也作为应用 `AssetSource`。

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, Result, SharedString, Styled, Svg, px, svg};

/// 强类型图标集；名称与 Lucide 云源一致，便于和移动端保持同一语义词汇。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Check,
    ChevronDown,
    ChevronRight,
    Copy,
    Info,
    /// 展开工具坞的网格。
    LayoutGrid,
    /// 最小化窗口。
    Minus,
    /// 左侧面板。
    PanelLeft,
    /// 右侧面板。
    PanelRight,
    Plus,
    Search,
    Settings,
    Square,
    Sun,
    Moon,
    X,
}

impl Icon {
    pub const ALL: [Self; 16] = [
        Self::Check,
        Self::ChevronDown,
        Self::ChevronRight,
        Self::Copy,
        Self::Info,
        Self::LayoutGrid,
        Self::Minus,
        Self::PanelLeft,
        Self::PanelRight,
        Self::Plus,
        Self::Search,
        Self::Settings,
        Self::Square,
        Self::Sun,
        Self::Moon,
        Self::X,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::ChevronDown => "chevron-down",
            Self::ChevronRight => "chevron-right",
            Self::Copy => "copy",
            Self::Info => "info",
            Self::LayoutGrid => "layout-grid",
            Self::Minus => "minus",
            Self::PanelLeft => "panel-left",
            Self::PanelRight => "panel-right",
            Self::Plus => "plus",
            Self::Search => "search",
            Self::Settings => "settings",
            Self::Square => "square",
            Self::Sun => "sun",
            Self::Moon => "moon",
            Self::X => "x",
        }
    }

    pub const fn path(self) -> &'static str {
        match self {
            Self::Check => "icons/check.svg",
            Self::ChevronDown => "icons/chevron-down.svg",
            Self::ChevronRight => "icons/chevron-right.svg",
            Self::Copy => "icons/copy.svg",
            Self::Info => "icons/info.svg",
            Self::LayoutGrid => "icons/layout-grid.svg",
            Self::Minus => "icons/minus.svg",
            Self::PanelLeft => "icons/panel-left.svg",
            Self::PanelRight => "icons/panel-right.svg",
            Self::Plus => "icons/plus.svg",
            Self::Search => "icons/search.svg",
            Self::Settings => "icons/settings.svg",
            Self::Square => "icons/square.svg",
            Self::Sun => "icons/sun.svg",
            Self::Moon => "icons/moon.svg",
            Self::X => "icons/x.svg",
        }
    }

    pub const fn source(self) -> &'static [u8] {
        match self {
            Self::Check => include_bytes!("../assets/icons/check.svg"),
            Self::ChevronDown => include_bytes!("../assets/icons/chevron-down.svg"),
            Self::ChevronRight => include_bytes!("../assets/icons/chevron-right.svg"),
            Self::Copy => include_bytes!("../assets/icons/copy.svg"),
            Self::Info => include_bytes!("../assets/icons/info.svg"),
            Self::LayoutGrid => include_bytes!("assets/layout-grid.svg"),
            Self::Minus => include_bytes!("assets/minus.svg"),
            Self::PanelLeft => include_bytes!("assets/panel-left.svg"),
            Self::PanelRight => include_bytes!("assets/panel-right.svg"),
            Self::Plus => include_bytes!("../assets/icons/plus.svg"),
            Self::Search => include_bytes!("../assets/icons/search.svg"),
            Self::Settings => include_bytes!("../assets/icons/settings.svg"),
            Self::Square => include_bytes!("../assets/icons/square.svg"),
            Self::Sun => include_bytes!("../assets/icons/sun.svg"),
            Self::Moon => include_bytes!("../assets/icons/moon.svg"),
            Self::X => include_bytes!("../assets/icons/x.svg"),
        }
    }

    /// 三档规范尺寸：14px 内联、16px 工具栏、20px 主操作。
    pub fn render(self, size: f32, color: Hsla) -> Svg {
        svg()
            .path(self.path())
            .w(px(size))
            .h(px(size))
            .flex_none()
            .text_color(color)
    }
}

/// 应用资源源；未知名返回 `None`，让 GPUI 走自身回退。
pub struct SoxuAssets;

impl AssetSource for SoxuAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(Icon::ALL
            .iter()
            .find(|icon| icon.path() == path)
            .map(|icon| Cow::Borrowed(icon.source())))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Icon::ALL
            .iter()
            .filter(|icon| icon.path().starts_with(path))
            .map(|icon| SharedString::from(icon.path()))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_resolves_through_the_asset_source() {
        for icon in Icon::ALL {
            let bytes = SoxuAssets
                .load(icon.path())
                .expect("资源源不可失败")
                .expect("图标必须内嵌");
            assert!(
                bytes.windows(4).any(|w| w == b"<svg"),
                "{} 不是 SVG",
                icon.name()
            );
            assert!(
                String::from_utf8_lossy(&bytes).contains("stroke-width=\"1.75\""),
                "{} 必须保持 1.75px 描边",
                icon.name()
            );
        }
    }

    #[test]
    fn listing_filters_by_prefix_and_unknown_paths_are_none() {
        assert!(
            SoxuAssets
                .load("icons/missing.svg")
                .expect("不可失败")
                .is_none()
        );
        assert_eq!(
            SoxuAssets.list("icons/").expect("不可失败").len(),
            Icon::ALL.len()
        );
    }
}

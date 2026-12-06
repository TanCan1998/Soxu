//! 内嵌矢量资产：统一 1.75px Lucide 线性图标与 7 大原生 CLI 官方品牌矢量。
//!
//! 同一份 SVG 既是 `svg()` 渲染源，也作为应用 `AssetSource`：
//! - [`Icon`]：界面结构图标（输入舱、工具卡、左右栏、设置、模态、状态栏），
//!   路径 `assets/icons/<kebab-name>.svg`，名称与 Lucide 云源一致；
//! - [`BrandIcon`]：`Claude` / `Codex` / `Pi` / `Agy` / `OpenCode` / `Copilot` / `Qwen`
//!   七大 CLI 官方原版品牌矢量（与 `apps/mobile-web/src/components/AgentIcon.tsx`
//!   1:1 同源）以及 Soxu 自有双几何徽标，路径 `assets/brands/<name>.svg`。
//!
//! 新增图标只需放置 SVG 并在 [`Icon`] / [`BrandIcon`] 的清单里登记；
//! `every_icon_resolves_through_the_asset_source` 会强制校验存在性与 1.75px 描边。

use std::borrow::Cow;

use gpui::{AssetSource, Hsla, Result, SharedString, Styled, Svg, px, svg};

macro_rules! linear_icons {
    ($($(#[$meta:meta])* $variant:ident => $name:literal),* $(,)?) => {
        /// 强类型线性图标集；每枚图标为 24×24、1.75px 描边的 Lucide 兼容矢量。
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Icon {
            $(
                $(#[$meta])*
                #[doc = concat!("Lucide `", $name, "`。")]
                $variant,
            )*
        }

        impl Icon {
            /// 全部图标，顺序即登记顺序（Gallery 与测试共用）。
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// Lucide 资源名（kebab-case），与移动端保持同一语义词汇。
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            /// 相对资源根路径，供 `svg().path(..)` 与 `AssetSource` 共用。
            pub const fn path(self) -> &'static str {
                match self {
                    $(Self::$variant => concat!("icons/", $name, ".svg"),)*
                }
            }

            /// 编译期内嵌字节。
            pub fn source(self) -> &'static [u8] {
                match self {
                    $(Self::$variant => include_bytes!(concat!("../assets/icons/", $name, ".svg")),)*
                }
            }
        }
    };
}

linear_icons! {
    AlertTriangle => "alert-triangle",
    Archive => "archive",
    ArrowUp => "arrow-up",
    AtSign => "at-sign",
    Bot => "bot",
    Check => "check",
    CheckCircle2 => "check-circle-2",
    ChevronDown => "chevron-down",
    ChevronRight => "chevron-right",
    Clock => "clock",
    Copy => "copy",
    Cpu => "cpu",
    ExternalLink => "external-link",
    Eye => "eye",
    FileCode => "file-code",
    FileDiff => "file-diff",
    Folder => "folder",
    FolderPlus => "folder-plus",
    GitBranch => "git-branch",
    GitCommitHorizontal => "git-commit-horizontal",
    GitFork => "git-fork",
    Hash => "hash",
    History => "history",
    Inbox => "inbox",
    Info => "info",
    Keyboard => "keyboard",
    /// 展开工具坞的网格。
    LayoutGrid => "layout-grid",
    ListPlus => "list-plus",
    LoaderCircle => "loader-circle",
    Maximize2 => "maximize-2",
    MessageSquare => "message-square",
    Minimize2 => "minimize-2",
    /// 最小化窗口。
    Minus => "minus",
    Monitor => "monitor",
    Moon => "moon",
    OctagonX => "octagon-x",
    Palette => "palette",
    /// 左侧面板。
    PanelLeft => "panel-left",
    /// 右侧面板。
    PanelRight => "panel-right",
    Pause => "pause",
    Play => "play",
    Plug => "plug",
    Plus => "plus",
    QrCode => "qr-code",
    RefreshCw => "refresh-cw",
    Search => "search",
    Settings => "settings",
    Shield => "shield",
    ShieldAlert => "shield-alert",
    Slash => "slash",
    Smartphone => "smartphone",
    Sparkles => "sparkles",
    Square => "square",
    Star => "star",
    Sun => "sun",
    Terminal => "terminal",
    Trash2 => "trash-2",
    Type => "type",
    X => "x",
    Zap => "zap",
}

macro_rules! brand_icons {
    ($($(#[$meta:meta])* $variant:ident => $name:literal),* $(,)?) => {
        /// 原生 CLI 品牌矢量与 Soxu 自有徽标；颜色随资产内定义，不参与主题着色。
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum BrandIcon {
            $(
                $(#[$meta])*
                $variant,
            )*
        }

        impl BrandIcon {
            /// 全部品牌矢量，顺序即登记顺序。
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// 品牌资源名（小写 kebab-case）。
            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            /// 相对资源根路径，供 `svg().path(..)` 与 `AssetSource` 共用。
            pub const fn path(self) -> &'static str {
                match self {
                    $(Self::$variant => concat!("brands/", $name, ".svg"),)*
                }
            }

            /// 编译期内嵌字节。
            pub fn source(self) -> &'static [u8] {
                match self {
                    $(Self::$variant => include_bytes!(concat!("../assets/brands/", $name, ".svg")),)*
                }
            }
        }
    };
}

brand_icons! {
    /// 克劳德（Claude Code）。
    Claude => "claude",
    /// Codex CLI。
    Codex => "codex",
    /// Pi。
    Pi => "pi",
    /// Antigravity（`agy`）。
    Agy => "agy",
    /// OpenCode。
    OpenCode => "opencode",
    /// GitHub Copilot CLI。
    Copilot => "copilot",
    /// Qwen Code。
    Qwen => "qwen",
    /// Soxu 自有双几何徽标。
    Soxu => "soxu",
}

impl Icon {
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

impl BrandIcon {
    /// 官方品牌色（与 `apps/mobile-web/src/components/AgentIcon.tsx` 的
    /// `AGENT_BRAND_COLORS` 一致）；未指定官方色的品牌返回 `None`，表示随主题前景色。
    pub fn brand_color(self) -> Option<Hsla> {
        match self {
            Self::Claude => Some(crate::theme::palette::solid_hsla(
                crate::theme::palette::brand::CLAUDE,
            )),
            Self::Agy => Some(crate::theme::palette::solid_hsla(
                crate::theme::palette::brand::AGY,
            )),
            Self::Qwen => Some(crate::theme::palette::solid_hsla(
                crate::theme::palette::brand::QWEN,
            )),
            Self::Codex | Self::Pi | Self::OpenCode | Self::Copilot | Self::Soxu => None,
        }
    }

    /// 按给定逻辑尺寸渲染品牌矢量；多色资产（如 Codex 渐变）保持原始配比。
    pub fn render(self, size: f32) -> Svg {
        svg().path(self.path()).w(px(size)).h(px(size)).flex_none()
    }

    /// 按官方品牌色渲染；无官方色者回落到传入色板的前景色。
    pub fn render_in(self, size: f32, palette: &crate::theme::Palette) -> Svg {
        let color = self.brand_color().unwrap_or(palette.text_primary);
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
        if let Some(icon) = Icon::ALL.iter().find(|icon| icon.path() == path) {
            return Ok(Some(Cow::Borrowed(icon.source())));
        }
        Ok(BrandIcon::ALL
            .iter()
            .find(|brand| brand.path() == path)
            .map(|brand| Cow::Borrowed(brand.source())))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Icon::ALL
            .iter()
            .map(|icon| icon.path())
            .chain(BrandIcon::ALL.iter().map(|brand| brand.path()))
            .filter(|candidate| candidate.starts_with(path))
            .map(SharedString::from)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroked_icons() -> impl Iterator<Item = (&'static str, &'static [u8])> {
        Icon::ALL
            .iter()
            .map(|icon| icon.name())
            .zip(Icon::ALL.iter().map(|icon| icon.source()))
    }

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
    fn icon_set_covers_the_full_wave_a2_surface() {
        assert!(
            Icon::ALL.len() >= 45,
            "Wave A2 要求至少 45 枚线性图标，实际 {}",
            Icon::ALL.len()
        );
        for required in [
            "arrow-up",
            "square",
            "zap",
            "list-plus",
            "octagon-x",
            "shield",
            "shield-alert",
            "folder",
            "folder-plus",
            "git-branch",
            "git-commit-horizontal",
            "terminal",
            "file-code",
            "file-diff",
            "star",
            "inbox",
            "archive",
            "history",
            "clock",
            "play",
            "pause",
            "refresh-cw",
            "trash-2",
            "maximize-2",
            "minimize-2",
            "git-fork",
            "external-link",
            "monitor",
            "qr-code",
            "alert-triangle",
            "check-circle-2",
            "loader-circle",
            "sparkles",
            "bot",
            "plug",
            "cpu",
            "palette",
            "type",
            "smartphone",
            "keyboard",
            "at-sign",
            "slash",
            "hash",
            "eye",
            "message-square",
        ] {
            assert!(
                stroked_icons().any(|(name, _)| name == required),
                "缺少必需图标 {required}"
            );
        }
    }

    #[test]
    fn brand_vectors_resolve_and_stay_authoritative() {
        assert_eq!(BrandIcon::ALL.len(), 8);
        for brand in BrandIcon::ALL {
            let bytes = SoxuAssets
                .load(brand.path())
                .expect("资源源不可失败")
                .unwrap_or_else(|| panic!("{} 必须内嵌", brand.name()));
            let text = String::from_utf8_lossy(&bytes);
            assert!(text.contains("<svg"), "{} 不是 SVG", brand.name());
            assert!(
                text.contains("viewBox"),
                "{} 缺少 viewBox，无法按尺寸缩放",
                brand.name()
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
        assert_eq!(
            SoxuAssets.list("brands/").expect("不可失败").len(),
            BrandIcon::ALL.len()
        );
        assert!(
            SoxuAssets
                .load("assets/check.svg")
                .expect("不可失败")
                .is_none()
        );
    }
}

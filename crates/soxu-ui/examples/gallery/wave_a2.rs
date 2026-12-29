//! Wave A2 原语展示：品牌矢量、45+ 图标、Popup 菜单、Markdown 与高刷原语。

use gpui::{
    App, AppContext as _, Div, Entity, InteractiveElement as _, ParentElement as _, SharedString,
    Styled as _, Window, div, px,
};
use soxu_ui::{
    BrandIcon, Icon, Palette,
    components::{
        Badge, BadgeTone, Collapsible, CollapsibleState, EmptyState, Keycap, NoticeBanner,
        NoticeTone, ProgressRing, Sheet, Skeleton, Spinner, TabItem, TreeRow, TreeTone,
    },
    markdown::MarkdownView,
    popup::{Menu, MenuItem, MenuState},
    theme::{state, tokens::spacing},
};

use crate::{caption, column, panel, row, section};

/// Wave A2 分组的本地状态。
pub struct WaveA2 {
    collapsible: Entity<CollapsibleState>,
    menu: Entity<MenuState>,
    expanded: bool,
    sheet_open: bool,
}

impl WaveA2 {
    /// 创建分组所需的跨帧状态。
    pub fn new(cx: &mut App) -> Self {
        Self {
            collapsible: cx.new(|_| CollapsibleState::new()),
            menu: cx.new(|_| MenuState::new()),
            expanded: true,
            sheet_open: false,
        }
    }
}

impl WaveA2 {
    /// 渲染切分组的全部区块。
    pub fn render(&self, window: &mut Window, cx: &mut App) -> Div {
        let palette = state::current(cx).palette();
        let sample = sample_markdown();
        column(spacing::SPACE_6_PX)
            .child(self.brand_section(palette))
            .child(self.icon_section(palette))
            .child(self.menu_section())
            .child(self.motion_section(palette))
            .child(self.markdown_section(&sample))
            .child(self.surface_section(palette))
            .child(self.sheet_preview(palette, window))
    }

    fn brand_section(&self, palette: Palette) -> Div {
        let mut grid = row().flex_wrap().gap(px(spacing::SPACE_3_PX));
        for brand in BrandIcon::ALL {
            grid = grid.child(
                column(spacing::SPACE_1_PX)
                    .items_center()
                    .child(brand.render_in(24.0, &palette))
                    .child(caption(palette, brand.name())),
            );
        }
        section(
            "wave-a2-brands",
            "7 大 CLI 官方品牌矢量（官方品牌色）与 Soxu 双几何徽标",
            panel("wave-a2-brands-panel", "品牌图标", grid),
        )
    }

    fn icon_section(&self, palette: Palette) -> Div {
        let mut grid = row().flex_wrap().gap(px(spacing::SPACE_3_PX));
        for icon in Icon::ALL {
            grid = grid.child(
                column(spacing::SPACE_1_PX)
                    .items_center()
                    .w(px(78.0))
                    .child(icon.render(18.0, palette.text_secondary))
                    .child(caption(palette, icon.name())),
            );
        }
        section(
            "wave-a2-icons",
            "Lucide 1.75px 线性图标全量",
            panel("wave-a2-icons-panel", "结构图标", grid),
        )
    }

    fn menu_section(&self) -> Div {
        let items = vec![
            MenuItem::header("会话"),
            MenuItem::entry("gallery-menu-rename", "重命名")
                .icon(Icon::Type)
                .kbd("F2"),
            MenuItem::entry("gallery-menu-archive", "归档").icon(Icon::Archive),
            MenuItem::entry("gallery-menu-disabled", "无权限项")
                .icon(Icon::Shield)
                .disabled(true),
            MenuItem::submenu(
                "gallery-menu-more",
                "更多",
                vec![
                    MenuItem::entry("gallery-menu-copy", "复制 ID").icon(Icon::Copy),
                    MenuItem::entry("gallery-menu-external", "在浏览器打开")
                        .icon(Icon::ExternalLink),
                ],
            ),
            MenuItem::separator("gallery-menu-sep"),
            MenuItem::entry("gallery-menu-delete", "删除会话")
                .icon(Icon::Trash2)
                .destructive(true),
        ];
        section(
            "wave-a2-menu",
            "Menu：禁用项占位、子菜单与危险语义",
            panel(
                "wave-a2-menu-panel",
                "菜单",
                div()
                    .max_w(px(280.0))
                    .child(Menu::new("gallery-menu", items, self.menu.clone())),
            ),
        )
    }

    fn motion_section(&self, palette: Palette) -> Div {
        let rings = row().gap(px(spacing::SPACE_4_PX)).child(
            ProgressRing::new("gallery-ring-low", 42.0)
                .label("42%")
                .diameter(28.0),
        );
        let rings = rings
            .child(
                ProgressRing::new("gallery-ring-warn", 72.0)
                    .label("72%")
                    .diameter(28.0),
            )
            .child(
                ProgressRing::new("gallery-ring-danger", 93.0)
                    .label("93%")
                    .diameter(28.0),
            );
        let dots = row()
            .gap(px(spacing::SPACE_4_PX))
            .child(Spinner::new("gallery-spinner").size(18.0))
            .child(
                Spinner::new("gallery-spinner-accent")
                    .size(18.0)
                    .color(palette.semantic_accent),
            )
            .child(Keycap::new("⌘"))
            .child(Badge::new("运行中", BadgeTone::Success));
        let skeleton = row()
            .debug_selector(|| "wave-a2-skeleton".into())
            .gap(px(spacing::SPACE_3_PX))
            .items_center()
            .child(
                div()
                    .debug_selector(|| "gallery-skeleton-primary".into())
                    .child(Skeleton::new("gallery-skeleton-primary", 160.0, 12.0)),
            )
            .child(Skeleton::new("gallery-skeleton-secondary", 96.0, 12.0).radius(6.0))
            .child(Skeleton::new("gallery-skeleton-avatar", 24.0, 24.0).radius(12.0));
        let collapsible = Collapsible::new("gallery-collapsible", "高级设置", &self.collapsible)
            .open(self.expanded)
            .content(caption(palette, "折叠内容：高度 200ms 进入 / 150ms 退出。"));
        section(
            "wave-a2-motion",
            "进度圆环、骨架屏、加载环、折叠与徽标",
            panel(
                "wave-a2-motion-panel",
                "高刷原语",
                column(spacing::SPACE_3_PX)
                    .child(rings)
                    .child(dots)
                    .child(skeleton)
                    .child(collapsible),
            ),
        )
    }

    fn markdown_section(&self, sample: &str) -> Div {
        section(
            "wave-a2-markdown",
            "MarkdownView：标题、列表、引用、表格与代码高亮",
            panel(
                "wave-a2-markdown-panel",
                "Markdown",
                div()
                    .max_w(px(560.0))
                    .child(MarkdownView::from_markdown("gallery-markdown", sample)),
            ),
        )
    }

    fn surface_section(&self, palette: Palette) -> Div {
        let _ = &palette;
        let tree = column(0.0)
            .child(TreeRow::new("gallery-tree-project", "Soxu").leading(Icon::Folder))
            .child(
                TreeRow::new("gallery-tree-wt", "feat-354 UI 原语")
                    .depth(1)
                    .tone(TreeTone::Running)
                    .leading(Icon::GitBranch)
                    .selected(true),
            )
            .child(
                TreeRow::new("gallery-tree-failed", "构建失败")
                    .depth(1)
                    .tone(TreeTone::Failed)
                    .leading(Icon::OctagonX),
            );
        let tabs = row()
            .gap(px(spacing::SPACE_2_PX))
            .child(TabItem::new("gallery-tab-1", "时间线").selected(true))
            .child(TabItem::new("gallery-tab-2", "审阅").badge("3"))
            .child(TabItem::new("gallery-tab-3", "终端").dirty(true));
        let banner = NoticeBanner::new(
            "gallery-banner",
            NoticeTone::Warning,
            "会话已离线，正在重连…",
        );
        let empty = div().h(px(140.0)).child(
            EmptyState::new("gallery-empty", Icon::Inbox, "收件箱已清空")
                .description("新到的审批与提问会出现在这里。"),
        );
        section(
            "wave-a2-surfaces",
            "树行、页签、横幅与空态",
            panel(
                "wave-a2-surfaces-panel",
                "表面原语",
                column(spacing::SPACE_3_PX)
                    .child(tree)
                    .child(tabs)
                    .child(banner)
                    .child(empty),
            ),
        )
    }

    fn sheet_preview(&self, palette: Palette, window: &Window) -> Div {
        let _ = window;
        section(
            "wave-a2-sheet",
            "Sheet 抽屉",
            panel(
                "wave-a2-sheet-panel",
                "抽屉",
                column(spacing::SPACE_2_PX)
                    .child(caption(palette, "默认关闭；宿主打开时右侧停靠 + 遮罩。"))
                    .child(
                        Sheet::new("gallery-sheet").open(self.sheet_open).pane(
                            div()
                                .p(px(spacing::SPACE_4_PX))
                                .child(caption(palette, "抽屉内容")),
                        ),
                    ),
            ),
        )
    }
}

fn sample_markdown() -> SharedString {
    SharedString::from(
        "# 标题一\n\n正文包含 **加粗**、*斜体*、~~删除线~~ 与 `行内代码`，以及 [文件链接](src/main.rs:12)。\n\n- 列表项一\n- 列表项二\n\n> 引用块用于强调边界条件。\n\n| 指标 | 值 |\n| --- | --- |\n| 通过 | 95 |\n| 失败 | 0 |\n\n```rust\nfn main() {\n    let ready = true; // 注释\n    println!(\"{ready}\");\n}\n```\n",
    )
}

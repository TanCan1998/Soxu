//! 树行：12px 导引线、状态圆点、双行副标题/意图槽位与渐进揭示操作簇。
//!
//! 供左栏项目 / Worktree 树复用；主行高 `36px`，带副标题或运行意图时升为 `42px`。

use std::rc::Rc;

use gpui::{
    App, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::common::*;
use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::theme::{state as theme_state, tokens};

/// 单行树行高度（px）。
pub const TREE_ROW_HEIGHT_PX: f32 = 36.0;
/// 带副标题或运行意图的双行树行高度（px）。
pub const TREE_ROW_TWO_LINE_HEIGHT_PX: f32 = 42.0;
/// 每层缩进使用的导引线列宽（px）。
const TREE_GUIDE_WIDTH_PX: f32 = tokens::spacing::SPACE_3_PX;

/// 树行语义色调。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TreeTone {
    /// 中性（默认）。
    #[default]
    Neutral,
    /// 运行中。
    Running,
    /// 需要输入。
    Attention,
    /// 失败。
    Failed,
    /// 已完成。
    Done,
}

impl TreeTone {
    fn color(self, palette: &crate::theme::Palette) -> Option<Hsla> {
        match self {
            Self::Neutral => None,
            Self::Running => Some(palette.semantic_running),
            Self::Attention => Some(palette.semantic_warning),
            Self::Failed => Some(palette.semantic_danger),
            Self::Done => Some(palette.semantic_success),
        }
    }
}

/// 一行树节点。
#[derive(gpui::IntoElement)]
pub struct TreeRow {
    id: ElementId,
    label: SharedString,
    subtitle: Option<SharedString>,
    intent: Option<SharedString>,
    depth: usize,
    tone: TreeTone,
    selected: bool,
    disabled: bool,
    expanded: Option<bool>,
    leading: Option<Icon>,
    trailing: Vec<gpui::AnyElement>,
    reveal: Vec<gpui::AnyElement>,
    group: Option<SharedString>,
    click: Option<ClickHandler>,
}

impl TreeRow {
    /// 以稳定 id 与文案创建树行。
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            subtitle: None,
            intent: None,
            depth: 0,
            tone: TreeTone::default(),
            selected: false,
            disabled: false,
            expanded: None,
            leading: None,
            trailing: Vec::new(),
            reveal: Vec::new(),
            group: None,
            click: None,
        }
    }

    /// 层级深度（每层 16px 缩进列，列内绘制 12px 树导引线）。
    pub fn depth(mut self, depth: usize) -> Self {
        self.depth = depth;
        self
    }

    /// 状态色调（同时输出圆点）。
    pub fn tone(mut self, tone: TreeTone) -> Self {
        self.tone = tone;
        self
    }

    /// 选中态。
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 禁用态。
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 可展开节点的展开态（自动渲染前置折叠箭头）。
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = Some(expanded);
        self
    }

    /// 前导图标。
    pub fn leading(mut self, icon: Icon) -> Self {
        self.leading = Some(icon);
        self
    }

    /// 副标题槽位（项目脱敏路径等）；存在副标题时行高升为 `42px`。
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 运行意图第二行（运行中 / 待输入工作区）；存在时行高升为 `42px`。
    pub fn intent(mut self, intent: impl Into<SharedString>) -> Self {
        self.intent = Some(intent.into());
        self
    }

    /// 右侧常驻附加元素（徽标等）。
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing.push(element.into_any_element());
        self
    }

    /// 右侧悬停渐进揭示元素（归档等操作簇）。
    pub fn reveal_trailing(mut self, element: impl IntoElement) -> Self {
        self.reveal.push(element.into_any_element());
        self
    }

    /// 显式指定 `.group_hover` 组名；缺省由行 id 派生。
    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// 行点击回调。
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.click = Some(Rc::new(handler));
        self
    }

    /// 当前行高（px）：单行 `36px`，双行 `42px`。
    pub fn row_height(&self) -> f32 {
        if self.subtitle.is_some() || self.intent.is_some() {
            TREE_ROW_TWO_LINE_HEIGHT_PX
        } else {
            TREE_ROW_HEIGHT_PX
        }
    }
}

impl RenderOnce for TreeRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let dot = self.tone.color(&palette);
        let disabled = self.disabled;
        let height = self.row_height();
        let group = self
            .group
            .clone()
            .unwrap_or_else(|| SharedString::from(format!("tree-row:{}", self.id)));
        let fg = if disabled {
            palette.action_disabled_fg
        } else if self.selected {
            palette.text_primary
        } else {
            palette.text_secondary
        };
        let mut row = div()
            .id(self.id.clone())
            .debug_selector({
                let id = self.id.to_string();
                move || format!("tree-row:{id}")
            })
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(tokens::spacing::SPACE_2_PX))
            .h(px(height))
            .pl(px(tokens::spacing::SPACE_2_PX))
            .pr(px(tokens::spacing::SPACE_2_PX))
            .rounded(px(tokens::radius::RADIUS_SM_PX))
            .role(Role::TreeItem)
            .aria_label(self.label.clone())
            .text_size(px(tokens::typography::TEXT_BODY_PX))
            .text_color(fg)
            .when(self.selected, |row| row.bg(palette.interaction_selected));
        if self.depth > 0 {
            let mut guide = div()
                .flex_none()
                .flex()
                .h(px(height))
                .child(div().w(px(tokens::spacing::SPACE_1_PX)).flex_none());
            for _ in 0..self.depth {
                guide = guide.child(
                    div()
                        .w(px(TREE_GUIDE_WIDTH_PX - tokens::spacing::SPACE_1_PX))
                        .h_full()
                        .flex()
                        .justify_center()
                        .child(div().w(px(1.0)).h_full().bg(palette.border_hairline)),
                );
            }
            row = row.child(guide);
        }
        if let Some(expanded) = self.expanded {
            let icon = if expanded {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            row = row.child(icon.render(14.0, palette.text_tertiary));
        }
        if let Some(dot_color) = dot {
            row = row.child(div().size(px(6.0)).rounded_full().flex_none().bg(dot_color));
        }
        if let Some(icon) = self.leading {
            row = row.child(icon.render(16.0, palette.text_tertiary));
        }
        let mut label_column = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(tokens::spacing::SPACE_HALF_PX))
            .child(div().min_w_0().truncate().child(self.label.clone()));
        if let Some(subtitle) = self.subtitle {
            label_column = label_column.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_tertiary)
                    .child(subtitle),
            );
        }
        if let Some(intent) = self.intent {
            label_column = label_column.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child(intent),
            );
        }
        row = row.child(label_column);
        for trailing in self.trailing {
            row = row.child(div().flex_none().child(trailing));
        }
        for reveal in self.reveal {
            row = row.child(
                div()
                    .flex_none()
                    .opacity(0.0)
                    .hover(|style| style.opacity(1.0))
                    .group_hover(group.clone(), |style| style.opacity(1.0))
                    .child(reveal),
            );
        }
        if disabled {
            row.a11y_disabled(true)
        } else {
            row = row.cursor_pointer();
            if let Some(click) = self.click {
                row = row
                    .hover(|style| style.bg(palette.interaction_hover))
                    .on_click(move |_, window, cx| click(window, cx));
            }
            row
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    #[test]
    fn row_heights_follow_single_and_two_line_contract() {
        let single = TreeRow::new("tree-single", "Soxu");
        assert_eq!(single.row_height(), 36.0);
        let subtitle = TreeRow::new("tree-subtitle", "Soxu").subtitle("~/soxu");
        assert_eq!(subtitle.row_height(), 42.0);
        let intent = TreeRow::new("tree-intent", "feat").intent("running");
        assert_eq!(intent.row_height(), 42.0);
    }

    #[gpui::test]
    fn subtitle_and_intent_slots_raise_rendered_height(cx: &mut gpui::TestAppContext) {
        struct Host;
        impl gpui::Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                div()
                    .flex()
                    .flex_col()
                    .w(px(260.0))
                    .child(TreeRow::new("probe-single", "Soxu"))
                    .child(
                        TreeRow::new("probe-double", "Soxu")
                            .depth(1)
                            .subtitle("~/soxu")
                            .intent("running"),
                    )
            }
        }
        let (_, visual) = cx.add_window_view(|_, _| Host);
        visual.run_until_parked();
        let single = visual.debug_bounds("tree-row:probe-single").expect("单行");
        let double = visual.debug_bounds("tree-row:probe-double").expect("双行");
        assert_eq!(single.size.height, px(36.0));
        assert_eq!(double.size.height, px(42.0));
    }
}

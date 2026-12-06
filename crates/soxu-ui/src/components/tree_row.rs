//! 树行：12px 导引线、状态圆点与彩色标签，供左栏项目 / Worktree 树复用。

use std::rc::Rc;

use gpui::{
    App, ElementId, Hsla, InteractiveElement, IntoElement, ParentElement, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};

use super::common::*;
use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::theme::{state as theme_state, tokens};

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
    depth: usize,
    tone: TreeTone,
    selected: bool,
    disabled: bool,
    leading: Option<Icon>,
    trailing: Option<gpui::AnyElement>,
    click: Option<ClickHandler>,
}

impl TreeRow {
    /// 以稳定 id 与文案创建树行。
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            depth: 0,
            tone: TreeTone::default(),
            selected: false,
            disabled: false,
            leading: None,
            trailing: None,
            click: None,
        }
    }

    /// 层级深度（每层 16px 缩进 + 12px 导引线）。
    pub fn depth(mut self, depth: usize) -> Self {
        self.depth = depth;
        self
    }

    /// 状态色调（同时输出圆点与读屏名称）。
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

    /// 前导图标。
    pub fn leading(mut self, icon: Icon) -> Self {
        self.leading = Some(icon);
        self
    }

    /// 右侧附加元素（徽标、悬停操作）。
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }

    /// 行点击回调。
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for TreeRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let dot = self.tone.color(&palette);
        let disabled = self.disabled;
        let fg = if disabled {
            palette.action_disabled_fg
        } else if self.selected {
            palette.text_primary
        } else {
            palette.text_secondary
        };
        let mut row = div()
            .id(self.id.clone())
            .flex()
            .items_center()
            .gap(px(6.0))
            .h(px(32.0))
            .pl(px(8.0 + 16.0 * self.depth as f32))
            .pr(px(8.0))
            .rounded(px(tokens::radius::RADIUS_SM_PX))
            .role(Role::TreeItem)
            .aria_label(self.label.clone())
            .text_size(px(tokens::typography::TEXT_BODY_PX))
            .text_color(fg)
            .when(self.selected, |row| row.bg(palette.interaction_selected))
            .when_some(dot, |row, color| {
                row.child(div().size(px(6.0)).rounded_full().flex_none().bg(color))
            })
            .when_some(self.leading, |row, icon| {
                row.child(icon.render(16.0, palette.text_secondary))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(self.label.clone()),
            );
        if let Some(trailing) = self.trailing {
            row = row.child(trailing);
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

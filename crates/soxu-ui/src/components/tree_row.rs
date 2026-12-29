//! 树行：12px 树导引线列、状态圆点、双行副标题/意图槽位与渐进揭示操作簇。
//!
//! 供左栏项目 / Worktree 树复用；主行高舒适档 `36px`、紧凑档 `32px`，
//! 带副标题或运行意图的双行槽位分别升为 `42px` / `38px`。

use std::rc::Rc;

use gpui::{
    AnyElement, App, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, Role, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::common::*;
use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::theme::{state as theme_state, tokens};

/// 单行树行高度（舒适档，px）。
pub const TREE_ROW_HEIGHT_PX: f32 = 36.0;
/// 带副标题或运行意图的双行树行高度（舒适档，px）。
pub const TREE_ROW_TWO_LINE_HEIGHT_PX: f32 = 42.0;
/// 单行树行高度（紧凑档，px）。
pub const TREE_ROW_COMPACT_HEIGHT_PX: f32 = 32.0;
/// 双行树行高度（紧凑档，px）。
pub const TREE_ROW_COMPACT_TWO_LINE_HEIGHT_PX: f32 = 38.0;
/// 每层缩进列宽（px），列内居中绘制 1px 树导引线。
const TREE_GUIDE_WIDTH_PX: f32 = tokens::spacing::SPACE_3_PX;

/// 树行密度档位：舒适或紧凑（响应设置页界面密度）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TreeRowDensity {
    /// 舒适档（单行 `36px` / 双行 `42px`）。
    #[default]
    Comfortable,
    /// 紧凑档（单行 `32px` / 双行 `38px`）。
    Compact,
}

impl TreeRowDensity {
    /// 按是否双行槽位返回对应行高（px）。
    const fn height_px(self, two_line: bool) -> f32 {
        match (self, two_line) {
            (Self::Comfortable, false) => TREE_ROW_HEIGHT_PX,
            (Self::Comfortable, true) => TREE_ROW_TWO_LINE_HEIGHT_PX,
            (Self::Compact, false) => TREE_ROW_COMPACT_HEIGHT_PX,
            (Self::Compact, true) => TREE_ROW_COMPACT_TWO_LINE_HEIGHT_PX,
        }
    }
}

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

type RevealBuilder = Box<dyn FnOnce(FocusHandle) -> AnyElement>;

/// 一行树节点。
#[derive(gpui::IntoElement)]
pub struct TreeRow {
    id: ElementId,
    label: SharedString,
    subtitle: Option<SharedString>,
    intent: Option<SharedString>,
    depth: usize,
    density: TreeRowDensity,
    tone: TreeTone,
    selected: bool,
    disabled: bool,
    expanded: Option<bool>,
    leading: Option<Icon>,
    trailing: Vec<AnyElement>,
    reveal: Vec<RevealBuilder>,
    group: Option<SharedString>,
    focus: Option<FocusHandle>,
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
            density: TreeRowDensity::default(),
            tone: TreeTone::default(),
            selected: false,
            disabled: false,
            expanded: None,
            leading: None,
            trailing: Vec::new(),
            reveal: Vec::new(),
            group: None,
            focus: None,
            click: None,
        }
    }

    /// 层级深度（每层 12px 缩进列，列内居中绘制 1px 树导引线）。
    pub fn depth(mut self, depth: usize) -> Self {
        self.depth = depth;
        self
    }

    /// 行密度档位（默认舒适；紧凑档收窄单/双行行高）。
    pub fn density(mut self, density: TreeRowDensity) -> Self {
        self.density = density;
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

    /// 副标题槽位（项目脱敏路径等）；存在副标题时行高升为双行档。
    ///
    /// 与 [`Self::intent`] 共用同一第二行槽位：`intent` 存在时优先展示 `intent`，
    /// 副标题不再同时渲染，避免 3 行文字挤爆双行容器。
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// 运行意图第二行（运行中 / 待输入工作区）；存在时行高升为双行档并覆盖副标题。
    pub fn intent(mut self, intent: impl Into<SharedString>) -> Self {
        self.intent = Some(intent.into());
        self
    }

    /// 右侧常驻附加元素（徽标等）。
    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing.push(element.into_any_element());
        self
    }

    /// 右侧悬停/聚焦渐进揭示控件（归档等操作簇）。
    ///
    /// 闭包必须把传入的焦点句柄绑定到内部可聚焦控件（如 `IconButton::focus`），
    /// 保证键盘聚焦进入该控件时容器显影为 `opacity(1.0)`，绝不出现焦点落入不可见元素。
    pub fn reveal_trailing(
        mut self,
        build: impl FnOnce(FocusHandle) -> AnyElement + 'static,
    ) -> Self {
        self.reveal.push(Box::new(build));
        self
    }

    /// 显式指定 `.group_hover` 组名；缺省由行 id 派生。
    pub fn group(mut self, group: impl Into<SharedString>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// 使用宿主提供的稳定焦点句柄，供浮层关闭时还焦。
    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// 行点击 / 键盘激活回调（鼠标点击、`Enter`、`Space` 与读屏 Click 同源）。
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.click = Some(Rc::new(handler));
        self
    }

    /// 当前行高（px）：舒适单行 `36` / 双行 `42`，紧凑单行 `32` / 双行 `38`。
    pub fn row_height(&self) -> f32 {
        self.density
            .height_px(self.subtitle.is_some() || self.intent.is_some())
    }
}

impl RenderOnce for TreeRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let dot = self.tone.color(&palette);
        let disabled = self.disabled;
        let height = self.row_height();
        let group = self
            .group
            .clone()
            .unwrap_or_else(|| SharedString::from(format!("tree-row:{}", self.id)));
        let state = control_state_with_focus(&self.id, self.focus, window, cx);
        let focus = state.read(cx).focus.clone();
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
                let focused = focus.is_focused(window);
                move || {
                    if focused {
                        "focused-control".into()
                    } else {
                        format!("tree-row:{id}")
                    }
                }
            })
            .group(group.clone())
            .flex()
            .items_center()
            .gap(px(tokens::spacing::SPACE_2_PX))
            .h(px(height))
            .pl(px(tokens::spacing::SPACE_2_PX))
            .pr(px(tokens::spacing::SPACE_2_PX))
            .rounded(px(tokens::radius::RADIUS_SM_PX))
            .border_1()
            .border_color(gpui::transparent_black())
            .track_focus(&focus.clone().tab_stop(!disabled))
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
        // 第二行槽位单占：intent 优先覆盖 subtitle，绝不同时渲染两行造成三行溢出。
        if let Some(intent) = self.intent {
            label_column = label_column.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child(intent),
            );
        } else if let Some(subtitle) = self.subtitle {
            label_column = label_column.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_tertiary)
                    .child(subtitle),
            );
        }
        row = row.child(label_column);
        for trailing in self.trailing {
            row = row.child(div().flex_none().child(trailing));
        }
        for (index, reveal) in self.reveal.into_iter().enumerate() {
            let key = SharedString::from(format!("tree-row-reveal:{}:{index}", self.id));
            let reveal_focus = window
                .use_keyed_state(key, cx, |_, cx| cx.focus_handle())
                .read(cx)
                .clone();
            let focused = reveal_focus.is_focused(window);
            let element = reveal(reveal_focus);
            row = row.child(
                div()
                    .flex_none()
                    .opacity(if focused { 1.0 } else { 0.0 })
                    .hover(|style| style.opacity(1.0))
                    .group_hover(group.clone(), |style| style.opacity(1.0))
                    .child(element),
            );
        }
        if disabled {
            row.a11y_disabled(true)
        } else {
            row = pressable(row, &state, palette.border_focus_ring, false);
            if let Some(click) = self.click {
                row = row
                    .hover(|style| style.bg(palette.interaction_hover))
                    .on_activate(move |window, cx| click(window, cx));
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
        let compact = TreeRow::new("tree-compact", "Soxu").density(TreeRowDensity::Compact);
        assert_eq!(compact.row_height(), 32.0);
        let compact_two = TreeRow::new("tree-compact-two", "feat")
            .density(TreeRowDensity::Compact)
            .intent("running");
        assert_eq!(compact_two.row_height(), 38.0);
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

    #[gpui::test]
    fn keyboard_tab_and_enter_or_space_activate_tree_row(cx: &mut gpui::TestAppContext) {
        use std::cell::Cell;
        use std::rc::Rc;

        struct Host {
            activations: Rc<Cell<usize>>,
        }
        impl gpui::Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                let activations = self.activations.clone();
                div().size_full().child(
                    TreeRow::new("probe-keyboard", "键盘可达")
                        .on_click(move |_, _| activations.set(activations.get() + 1)),
                )
            }
        }
        let activations = Rc::new(Cell::new(0));
        let handle = activations.clone();
        let (_, visual) = cx.add_window_view(|_, _| Host {
            activations: handle,
        });
        visual.run_until_parked();
        // 桌壳把 Tab 翻译为 focus_next；此处等价推进到首个 Tab 停靠点。
        visual.update(|window, cx| window.focus_next(cx));
        visual.run_until_parked();
        assert!(
            visual.debug_bounds("focused-control").is_some(),
            "Tab 必须把焦点移到 TreeRow"
        );
        visual.simulate_keystrokes("enter");
        visual.run_until_parked();
        assert_eq!(activations.get(), 1, "Enter 激活 TreeRow");
        visual.simulate_keystrokes("space");
        visual.run_until_parked();
        assert_eq!(activations.get(), 2, "Space 激活 TreeRow");
    }
}

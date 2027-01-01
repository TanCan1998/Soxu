//! 树行：12px 树导引线列、状态圆点、双行副标题/意图槽位、右侧元信息与渐进揭示操作簇。
//!
//! 供左栏项目 / Worktree 树复用；主行高舒适档 `36px`、紧凑档 `32px`，
//! 带副标题或运行意图的双行槽位分别升为 `52px` / `44px`。

use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, ElementId, FocusHandle, FontWeight, Hsla, InteractiveElement,
    IntoElement, ParentElement, Pixels, Point, RenderOnce, Role, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Subscription, Window, div, px,
};

use super::common::*;
use crate::a11y::A11yExt;
use crate::assets::Icon;
use crate::theme::{TypographyExt, rhythm, state as theme_state, tokens};

/// 单行树行高度（舒适档，px）。
pub const TREE_ROW_HEIGHT_PX: f32 = 36.0;
/// 带副标题或运行意图的双行树行高度（舒适档，px）。
pub const TREE_ROW_TWO_LINE_HEIGHT_PX: f32 = 52.0;
/// 单行树行高度（紧凑档，px）。
pub const TREE_ROW_COMPACT_HEIGHT_PX: f32 = 32.0;
/// 双行树行高度（紧凑档，px）。
pub const TREE_ROW_COMPACT_TWO_LINE_HEIGHT_PX: f32 = 44.0;
/// 每层缩进列宽（px），列内居中绘制 1px 树导引线。
const TREE_GUIDE_WIDTH_PX: f32 = tokens::spacing::SPACE_3_PX;

/// 树行密度档位：舒适或紧凑（响应设置页界面密度）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TreeRowDensity {
    /// 舒适档（单行 `36px` / 双行 `52px`）。
    #[default]
    Comfortable,
    /// 紧凑档（单行 `32px` / 双行 `44px`）。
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
type ContextHandler = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

/// 渐进揭示控件焦点态：跨帧持有焦点句柄与焦点进出订阅。
struct RevealFocusState {
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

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
    muted: bool,
    expanded: Option<bool>,
    leading: Option<Icon>,
    trailing_meta: Option<SharedString>,
    trailing: Vec<AnyElement>,
    reveal: Vec<RevealBuilder>,
    group: Option<SharedString>,
    focus: Option<FocusHandle>,
    click: Option<ClickHandler>,
    context: Option<ContextHandler>,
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
            muted: false,
            expanded: None,
            leading: None,
            trailing_meta: None,
            trailing: Vec::new(),
            reveal: Vec::new(),
            group: None,
            focus: None,
            click: None,
            context: None,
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

    /// 禁用但需要保持可读的提示行（如侧栏未连接说明）改用三级灰度 `text_muted`，
    /// 而非低对比度的 `action_disabled_fg`；不改变禁用交互与不可 Tab 属性。
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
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

    /// 右侧常驻元信息（相对时间等，使用 `text_meta` 样式右对齐）。
    pub fn trailing_meta(mut self, meta: impl Into<SharedString>) -> Self {
        self.trailing_meta = Some(meta.into());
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

    /// 右键（辅键点击）与 `Shift+F10` 上下文菜单回调，参数为触发时的指针锚点。
    pub fn on_context_menu(
        mut self,
        handler: impl Fn(Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.context = Some(Rc::new(handler));
        self
    }

    /// 当前行高（px）：舒适单行 `36` / 双行 `52`，紧凑单行 `32` / 双行 `44`。
    pub fn row_height(&self) -> f32 {
        self.density
            .height_px(self.subtitle.is_some() || self.intent.is_some())
    }
}

fn guide_column(depth: usize, height: f32, palette: &crate::theme::Palette) -> Div {
    let mut guide = div()
        .flex_none()
        .flex()
        .h(px(height))
        .child(div().w(px(tokens::spacing::SPACE_1_PX)).flex_none());
    for _ in 0..depth {
        guide = guide.child(
            div()
                .w(px(TREE_GUIDE_WIDTH_PX - tokens::spacing::SPACE_1_PX))
                .h_full()
                .flex()
                .justify_center()
                .child(div().w(px(1.0)).h_full().bg(palette.border_hairline)),
        );
    }
    guide
}

fn label_column(
    label: SharedString,
    intent: Option<SharedString>,
    subtitle: Option<SharedString>,
    palette: &crate::theme::Palette,
) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(tokens::spacing::SPACE_HALF_PX))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(label),
        );
    // 第二行槽位单占：intent 优先覆盖 subtitle，绝不同时渲染两行造成三行溢出。
    if let Some(intent) = intent {
        column = column.child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                .text_color(palette.text_secondary)
                .child(intent),
        );
    } else if let Some(subtitle) = subtitle {
        column = column.child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                .text_color(palette.text_muted())
                .child(subtitle),
        );
    }
    column
}

fn reveal_element(
    id: &ElementId,
    index: usize,
    reveal: RevealBuilder,
    group: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let key = SharedString::from(format!("tree-row-reveal:{id}:{index}"));
    let owner = window.current_view();
    let state = window.use_keyed_state(key, cx, |window, cx| {
        let focus = cx.focus_handle();
        let focus_in = cx.on_focus_in(&focus, window, move |_, _, cx| {
            gpui::App::notify(cx, owner);
        });
        let focus_out = cx.on_focus_out(&focus, window, move |_, _, _, cx| {
            gpui::App::notify(cx, owner);
        });
        RevealFocusState {
            focus,
            _subscriptions: [focus_in, focus_out],
        }
    });
    let reveal_focus = state.read(cx).focus.clone();
    let focused = reveal_focus.is_focused(window);
    let element = reveal(reveal_focus);
    div()
        .flex_none()
        .opacity(if focused { 1.0 } else { 0.0 })
        .hover(|style| style.opacity(1.0))
        .group_hover(group, |style| style.opacity(1.0))
        .child(element)
        .into_any_element()
}

fn attach_context_menu(
    row: Stateful<Div>,
    focus_handle: FocusHandle,
    context: ContextHandler,
) -> Stateful<Div> {
    let key_ctx = context.clone();
    row.on_aux_click(move |event, window, cx| {
        focus_handle.focus(window, cx);
        cx.stop_propagation();
        context(event.position(), window, cx);
    })
    .on_key_down(move |event, window, cx| {
        if event.keystroke.key == "f10" && event.keystroke.modifiers.shift {
            cx.stop_propagation();
            let position = window.mouse_position();
            key_ctx(position, window, cx);
        }
    })
}

/// 树行前景色：禁用提示行未指定 `muted` 时保留原禁用色，指定后使用三级灰度。
fn row_foreground(
    palette: &crate::theme::Palette,
    disabled: bool,
    muted: bool,
    selected: bool,
) -> gpui::Hsla {
    if disabled {
        if muted {
            palette.text_muted()
        } else {
            palette.action_disabled_fg
        }
    } else if selected {
        palette.text_primary
    } else {
        palette.text_secondary
    }
}

impl RenderOnce for TreeRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let typo = crate::theme::typography::current(cx);
        let TreeRow {
            id,
            label,
            subtitle,
            intent,
            depth,
            density,
            tone,
            selected,
            disabled,
            muted,
            expanded,
            leading,
            trailing_meta,
            trailing,
            reveal,
            group,
            focus,
            click,
            context,
        } = self;
        let dot = tone.color(&palette);
        let two_line = subtitle.is_some() || intent.is_some();
        let height = density.height_px(two_line);
        let group = group.unwrap_or_else(|| SharedString::from(format!("tree-row:{id}")));
        let state = control_state_with_focus(&id, focus, window, cx);
        let focus_handle = state.read(cx).focus.clone();
        let fg = row_foreground(&palette, disabled, muted, selected);
        let mut row = div()
            .id(id.clone())
            .debug_selector({
                let id = id.to_string();
                let focused = focus_handle.is_focused(window);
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
            .px(px(rhythm::GAP_CARD_PX))
            .rounded(px(tokens::radius::RADIUS_SM_PX))
            .border_1()
            .border_color(gpui::transparent_black())
            .track_focus(&focus_handle.clone().tab_stop(!disabled))
            .role(Role::TreeItem)
            .aria_label(label.clone())
            .text_size(px(tokens::typography::TEXT_BODY_PX))
            .text_color(fg)
            .when(selected, |row| row.bg(palette.interaction_selected));
        if depth > 0 {
            row = row.child(guide_column(depth, height, &palette));
        }
        if let Some(expanded) = expanded {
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
        if let Some(icon) = leading {
            row = row.child(icon.render(16.0, palette.text_tertiary));
        }
        row = row.child(label_column(label, intent, subtitle, &palette));
        if let Some(meta) = trailing_meta {
            let meta_selector = format!("tree-row-meta:{id}");
            row = row.child(
                div()
                    .debug_selector(move || meta_selector.clone())
                    .flex_none()
                    .whitespace_nowrap()
                    .text_meta(&palette, &typo)
                    .child(meta),
            );
        }
        for trailing in trailing {
            row = row.child(div().flex_none().child(trailing));
        }
        for (index, reveal) in reveal.into_iter().enumerate() {
            row = row.child(reveal_element(
                &id,
                index,
                reveal,
                group.clone(),
                window,
                cx,
            ));
        }
        if disabled {
            return row.a11y_disabled(true);
        }
        if let Some(context) = context {
            row = attach_context_menu(row, focus_handle.clone(), context);
        }
        row = pressable(row, &state, palette.border_focus_ring, false);
        if let Some(click) = click {
            row = row
                .hover(|style| style.bg(palette.interaction_hover))
                .on_activate(move |window, cx| click(window, cx));
        }
        row
    }
}

#[cfg(test)]
#[path = "tree_row_tests.rs"]
mod tests;

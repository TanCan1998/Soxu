//! 浮层状态机与渲染壳：触发器豁免、单活互斥、退场 `inert()` 与 IME 守卫。

use std::{rc::Rc, time::Instant};

use gpui::{
    Anchor, AnyElement, App, Bounds, Context, ElementId, Entity, EntityId, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, MouseDownEvent, ParentElement, Pixels, Point,
    RenderOnce, SharedString, Size, Styled, WeakEntity, Window, anchored, deferred, div,
    prelude::FluentBuilder, px,
};

use super::focus::{focus_after_layout, restore_focus};
use super::place;
use crate::motion::inert;
use crate::theme::{state as theme_state, tokens};

/// 入场时长（`ease_out_expo`）。
pub const POPUP_ENTER_MS: u64 = 160;
/// 退场时长（`ease_fast`）。
pub const POPUP_EXIT_MS: u64 = 120;

/// 浮层最小可用高度：视口再小也保留一行菜单的可交互区。
const POPUP_MIN_HEIGHT_PX: f32 = 64.0;

/// 浮层内容渲染闭包：延迟到真正渲染帧再构建子树。
type PanelRenderer = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// 浮层可见阶段的归一化进度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PopupPhase {
    /// 完全关闭，不渲染任何节点。
    Closed,
    /// 入场中，携带 `0..=1` 进度。
    Entering(f32),
    /// 稳定展开。
    Open,
    /// 退场中，携带 `0..=1` 进度。
    Leaving(f32),
}

impl PopupPhase {
    /// 当前是否处于动画中间帧（需要请求下一帧）。
    pub fn is_animating(self) -> bool {
        matches!(self, Self::Entering(progress) if progress < 1.0)
            || matches!(self, Self::Leaving(progress) if progress < 1.0)
    }

    /// 内容不透明度：入场渐显、退场渐隐。
    pub fn opacity(self) -> f32 {
        match self {
            Self::Closed => 0.0,
            Self::Entering(progress) => ease_out_expo(progress),
            Self::Open => 1.0,
            Self::Leaving(progress) => 1.0 - progress,
        }
    }
}

/// 退场进度归一化到 `0..=1`（`ease_fast` 直接线性即可满足 120ms 刻度）。
fn ease_out_expo(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        1.0
    } else {
        1.0 - 2.0_f32.powf(-10.0 * t)
    }
}

/// 点外按下时的处置结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DismissOutcome {
    /// 未开启或点落在触发器矩形内：交由触发器自身 toggle。
    Ignored,
    /// 点落在触发器矩形内，宿主不得抢先关闭。
    TriggerExempt,
    /// 点在外侧，已开始退场。
    Dismissed,
}

/// 触发器点击后的状态转移。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToggleOutcome {
    /// 本次点击打开了浮层。
    Opened,
    /// 本次点击开始了退场。
    Closing,
    /// 退场中再次点击：保持单次关闭，不重新打开。
    AlreadyClosing,
}

/// 浮层键盘语义。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupKey {
    /// 退出（含两段式：先清空搜索，再关闭）。
    Escape,
    /// 确认。
    Enter,
    /// 空格确认。
    Space,
    /// 上移。
    Up,
    /// 下移。
    Down,
    /// 跳至首项。
    Home,
    /// 跳至末项。
    End,
    /// 进入子菜单。
    Right,
    /// 退回父菜单。
    Left,
}

/// 键盘处置结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyOutcome {
    /// 未处理，交给下层（含 IME 组合态）。
    Ignored,
    /// 已消费但未关闭浮层。
    Handled,
    /// 已开始退场。
    Dismissed,
}

/// 浮层开关与焦点状态；由宿主以 `Entity<PopupState>` 持有。
pub struct PopupState {
    open: bool,
    trigger_bounds: Option<Bounds<Pixels>>,
    restore: Option<FocusHandle>,
    focus: FocusHandle,
    parent: Option<EntityId>,
    ime_marked: bool,
    has_search: bool,
    escape_stage: u8,
    opened_at: Option<Instant>,
    leaving_at: Option<Instant>,
    focus_pending: bool,
}

impl PopupState {
    /// 创建一个关闭状态的浮层状态机。
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            open: false,
            trigger_bounds: None,
            restore: None,
            focus: cx.focus_handle(),
            parent: None,
            ime_marked: false,
            has_search: false,
            escape_stage: 0,
            opened_at: None,
            leaving_at: None,
            focus_pending: false,
        }
    }

    /// 浮层内部焦点句柄（用于 `.track_focus`）。
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// 是否处于展开状态（退场中已算关闭）。
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 是否处于退场中间帧。
    pub fn is_leaving(&self) -> bool {
        self.leaving_at.is_some()
    }

    /// 当前触发器矩形。
    pub fn trigger_bounds(&self) -> Option<Bounds<Pixels>> {
        self.trigger_bounds
    }

    /// 更新触发器矩形；上下文菜单通常显式传 `None`（点外即关闭）。
    pub fn set_trigger_bounds(&mut self, bounds: Option<Bounds<Pixels>>) {
        self.trigger_bounds = bounds;
    }

    /// 标记合法父菜单，用于单活互斥豁免。
    pub fn set_parent(&mut self, parent: Option<EntityId>) {
        self.parent = parent;
    }

    /// 合法父菜单身份。
    pub fn parent(&self) -> Option<EntityId> {
        self.parent
    }

    /// 声明浮层内是否含搜索框（决定两段式 `Esc`）。
    pub fn set_has_search(&mut self, has_search: bool) {
        self.has_search = has_search;
    }

    /// 由宿主在渲染前同步焦点输入框的 IME 组合态。
    pub fn set_ime_marked(&mut self, marked: bool) {
        self.ime_marked = marked;
    }

    /// 打开浮层：记录触发器矩形与还焦句柄。
    pub fn open_at(
        &mut self,
        trigger: Option<Bounds<Pixels>>,
        restore: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) {
        self.open = true;
        self.trigger_bounds = trigger;
        self.restore = restore;
        self.opened_at = Some(Instant::now());
        self.leaving_at = None;
        self.escape_stage = 0;
        self.focus_pending = true;
        cx.notify();
    }

    /// 触发器点击：开启 / 开始退场 / 保持在退场中。
    pub fn on_trigger_click(
        &mut self,
        trigger: Option<Bounds<Pixels>>,
        restore: Option<FocusHandle>,
        cx: &mut Context<Self>,
    ) -> ToggleOutcome {
        if self.leaving_at.is_some() {
            return ToggleOutcome::AlreadyClosing;
        }
        if self.open {
            self.begin_close(cx);
            ToggleOutcome::Closing
        } else {
            self.open_at(trigger, restore, cx);
            ToggleOutcome::Opened
        }
    }

    /// 开始退场；减弱动效下立即可清算。
    pub fn begin_close(&mut self, cx: &mut Context<Self>) {
        if !self.open || self.leaving_at.is_some() {
            return;
        }
        self.open = false;
        self.leaving_at = Some(Instant::now());
        self.focus_pending = false;
        cx.notify();
    }

    /// 点外按下：触发器矩形内豁免，外侧开始退场。
    pub fn dismiss_on_outside(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> DismissOutcome {
        if !self.open {
            return DismissOutcome::Ignored;
        }
        if self
            .trigger_bounds
            .is_some_and(|bounds| bounds.contains(&position))
        {
            return DismissOutcome::TriggerExempt;
        }
        self.begin_close(cx);
        DismissOutcome::Dismissed
    }

    /// 读取本帧可见阶段；`reduced` 为真时跳过全部中间帧。
    pub fn phase(&self, now: Instant, reduced: bool) -> PopupPhase {
        if let Some(started) = self.leaving_at {
            if reduced {
                return PopupPhase::Closed;
            }
            let progress = elapsed(started, now, POPUP_EXIT_MS);
            return if progress >= 1.0 {
                PopupPhase::Closed
            } else {
                PopupPhase::Leaving(progress)
            };
        }
        if !self.open {
            return PopupPhase::Closed;
        }
        if reduced {
            return PopupPhase::Open;
        }
        match self.opened_at {
            Some(started) => {
                let progress = elapsed(started, now, POPUP_ENTER_MS);
                if progress >= 1.0 {
                    PopupPhase::Open
                } else {
                    PopupPhase::Entering(progress)
                }
            }
            None => PopupPhase::Open,
        }
    }

    /// 退场结束后清算：清理计时并还焦触发源。
    pub fn finish_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.leaving_at.take().is_none() {
            return false;
        }
        self.trigger_bounds = None;
        self.escape_stage = 0;
        restore_focus(self.restore.as_ref(), window, cx);
        cx.notify();
        true
    }

    /// 是否仍有待处理的取焦请求（真正的取焦由渲染层在已渲染帧消费）。
    pub fn wants_focus(&self) -> bool {
        self.focus_pending
    }

    /// 是否需要在下一帧请求两帧后取焦。
    pub fn take_focus_request(&mut self) -> Option<FocusHandle> {
        self.focus_pending.then(|| {
            self.focus_pending = false;
            self.focus.clone()
        })
    }

    /// 键盘处置：IME 组合态与退场期一律不消费。
    pub fn handle_key(&mut self, key: PopupKey, cx: &mut Context<Self>) -> KeyOutcome {
        if self.ime_marked {
            return KeyOutcome::Ignored;
        }
        if self.leaving_at.is_some() {
            return KeyOutcome::Ignored;
        }
        if !self.open {
            return KeyOutcome::Ignored;
        }
        match key {
            PopupKey::Escape => {
                if self.has_search && self.escape_stage == 0 {
                    self.escape_stage = 1;
                    cx.notify();
                    KeyOutcome::Handled
                } else {
                    self.begin_close(cx);
                    KeyOutcome::Dismissed
                }
            }
            PopupKey::Enter
            | PopupKey::Space
            | PopupKey::Up
            | PopupKey::Down
            | PopupKey::Home
            | PopupKey::End
            | PopupKey::Left
            | PopupKey::Right => KeyOutcome::Handled,
        }
    }
}

fn elapsed(started: Instant, now: Instant, total_ms: u64) -> f32 {
    if total_ms == 0 {
        return 1.0;
    }
    (now.saturating_duration_since(started).as_secs_f32() * 1000.0 / total_ms as f32)
        .clamp(0.0, 1.0)
}

/// 进程级单活互斥槽：记录当前活跃的非模态浮层。
#[derive(Clone, Default)]
pub struct ActivePopover {
    current: Option<WeakEntity<PopupState>>,
}

impl gpui::Global for ActivePopover {}

/// 登记新的活跃浮层，并关闭上一个非父子关系的浮层。
pub fn activate_popover(cx: &mut App, state: &Entity<PopupState>) {
    let current = cx
        .try_global::<ActivePopover>()
        .cloned()
        .unwrap_or_default();
    let new_id = state.entity_id();
    let new_parent = state.read(cx).parent();
    if let Some(previous) = current.current.as_ref() {
        let previous_id = previous.entity_id();
        if previous_id != new_id {
            let related = new_parent == Some(previous_id)
                || previous
                    .read_with(cx, |previous, _| previous.parent())
                    .is_ok_and(|parent| parent == Some(new_id));
            if !related {
                let _ = previous.update(cx, |previous, cx| previous.begin_close(cx));
            }
        }
    }
    cx.set_global(ActivePopover {
        current: Some(state.downgrade()),
    });
}

/// 浮层圆角档位：菜单 `8px`、输入舱提及面板 `12px`、模态级浮层 `18px`。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PopupRadius {
    /// 菜单 / 下拉 / 上下文菜单（`RADIUS_SM_PX = 8px`）。
    #[default]
    Sm,
    /// 输入舱 `@` 提及与斜杠面板（`RADIUS_MD_PX = 12px`）。
    Md,
    /// 模态级浮层（`RADIUS_LG_PX = 18px`）。
    Lg,
}

impl PopupRadius {
    /// 对应圆角像素值。
    pub fn px(self) -> Pixels {
        match self {
            Self::Sm => px(tokens::radius::RADIUS_SM_PX),
            Self::Md => px(tokens::radius::RADIUS_MD_PX),
            Self::Lg => px(tokens::radius::RADIUS_LG_PX),
        }
    }
}

/// 浮层渲染壳：`deferred(anchored(..))` + 四边翻转 + 穿透阻断 + 入退场动画。
#[derive(gpui::IntoElement)]
pub struct PopupSurface {
    id: ElementId,
    state: Entity<PopupState>,
    anchor: Point<Pixels>,
    size: Size<Pixels>,
    gap: f32,
    priority: usize,
    radius: PopupRadius,
    panel: PanelRenderer,
    debug: Option<String>,
}

impl PopupSurface {
    /// 以锚点、估测面板尺寸与内容构造器创建浮层壳。
    ///
    /// 内容用闭包延迟到真正渲染帧再构造，避免浮层关闭时仍构建整棵子树。
    pub fn new(
        id: impl Into<ElementId>,
        state: Entity<PopupState>,
        anchor: Point<Pixels>,
        size: Size<Pixels>,
        panel: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            anchor,
            size,
            gap: 6.0,
            priority: 95,
            radius: PopupRadius::default(),
            panel: Rc::new(panel),
            debug: None,
        }
    }

    /// 触发器与浮层之间的间距。
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// 绘制层级；菜单 / 下拉默认 95，高于 `Dialog` 的 70。
    pub fn priority(mut self, priority: usize) -> Self {
        self.priority = priority;
        self
    }

    /// 面板圆角档位（默认 [`PopupRadius::Sm`]）。
    pub fn radius(mut self, radius: PopupRadius) -> Self {
        self.radius = radius;
        self
    }

    /// 为渲染面断言登记调试选择器（只影响测试）。
    pub fn debug_selector(mut self, selector: impl Into<String>) -> Self {
        self.debug = Some(selector.into());
        self
    }
}

impl RenderOnce for PopupSurface {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let reduced = cx.reduce_motion();
        let now = Instant::now();
        let phase = self.state.read(cx).phase(now, reduced);
        if matches!(phase, PopupPhase::Closed) {
            let finished = self.state.read(cx).is_leaving();
            if finished {
                let state = self.state.clone();
                state.update(cx, |state, cx| {
                    state.finish_close(window, cx);
                });
            }
            return div().into_any_element();
        }

        if phase.is_animating() {
            window.request_animation_frame();
        }
        let palette = theme_state::current(cx).palette();
        let ui_family = crate::theme::typography::current(cx).ui_family;
        record_popup_family(&ui_family);
        let work_area = Bounds::new(Point::default(), window.viewport_size());
        let placed = place(self.anchor, self.size, work_area, px(self.gap));
        let leaving = matches!(phase, PopupPhase::Leaving(_));

        let state = self.state.clone();
        let focus = state.read(cx).focus_handle();
        // 首帧布局尚未提交时 `is_rendered` 为假；此时保留请求，下一帧再消费，
        // 否则浮层永远不会取得焦点、Esc / 方向键也就无处可去。
        if state.read(cx).wants_focus() && focus.is_rendered(window) {
            let taken = state.update(cx, |state, _| state.take_focus_request());
            if let Some(pending) = taken {
                focus_after_layout(pending, window);
            }
        }
        let weak_dismiss = state.downgrade();
        let weak_keys = state.downgrade();
        // 视口高度决定菜单可用高度：扣除上下 8px 边距，超出后由内部滚动条承接。
        let max_height = (work_area.size.height - px(2.0 * self.gap)).max(px(POPUP_MIN_HEIGHT_PX));
        let debug = self.debug.clone();
        let scroll_id = SharedString::from(format!("popup-scroll-{:?}", self.id));
        let body = div()
            .id(scroll_id.clone())
            .flex()
            .flex_col()
            .min_w_0()
            .w_full()
            .debug_selector(|| "popup-scroll".into())
            .child((self.panel.as_ref())(window, cx));
        let mut surface = div()
            .id(self.id)
            .occlude()
            .flex()
            .flex_col()
            .min_w_0()
            .bg(palette.surface_floating)
            .border_1()
            .border_color(palette.border_strong)
            .rounded(self.radius.px())
            .text_color(palette.text_primary)
            .text_size(px(tokens::typography::TEXT_BODY_PX))
            .font_family(ui_family)
            .opacity(phase.opacity())
            .track_focus(&focus)
            .key_context("SoxuMenu")
            .when_some(debug, |surface, selector| {
                surface.debug_selector(move || selector.clone())
            })
            .on_mouse_down_out(move |event: &MouseDownEvent, _, cx| {
                let _ = weak_dismiss.update(cx, |state, cx| {
                    state.dismiss_on_outside(event.position, cx);
                });
            })
            .on_key_down(move |event: &KeyDownEvent, _, cx| {
                let key = match event.keystroke.key.as_ref() {
                    "escape" => Some(PopupKey::Escape),
                    "enter" => Some(PopupKey::Enter),
                    "up" => Some(PopupKey::Up),
                    "down" => Some(PopupKey::Down),
                    "home" => Some(PopupKey::Home),
                    "end" => Some(PopupKey::End),
                    "left" => Some(PopupKey::Left),
                    "right" => Some(PopupKey::Right),
                    _ => None,
                };
                let Some(key) = key else {
                    return;
                };
                let outcome = weak_keys.update(cx, |state, cx| state.handle_key(key, cx));
                if matches!(outcome, Ok(KeyOutcome::Dismissed) | Ok(KeyOutcome::Handled)) {
                    // 浮层用掉的 Esc / 方向键不再传给底层（例如时间线的 StopTurn）。
                    cx.stop_propagation();
                }
            })
            .child(
                crate::scrollbar::ScrollArea::new(
                    SharedString::from(format!("popup-scroll-area-{:?}", scroll_id)),
                    body,
                )
                .max_height(max_height),
            );
        if leaving {
            surface = surface.child(inert());
        }
        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .position(placed)
                .snap_to_window_with_margin(px(8.0))
                .child(surface),
        )
        .with_priority(self.priority)
        .into_any_element()
    }
}

#[rustfmt::skip]
fn record_popup_family(family: &SharedString) { #[cfg(test)] tests::record_rendered_family(family); #[cfg(not(test))] let _ = family; }

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{AppContext as _, size};
    use std::time::Duration;
    fn bounds() -> Bounds<Pixels> {
        Bounds::new(gpui::point(px(10.0), px(10.0)), size(px(40.0), px(24.0)))
    }
    fn state(cx: &mut gpui::TestAppContext) -> Entity<PopupState> {
        cx.new(PopupState::new)
    }
    #[gpui::test]
    fn trigger_click_toggles_once_and_never_reopens_while_leaving(cx: &mut gpui::TestAppContext) {
        let state = state(cx);
        assert_eq!(
            cx.update(|app| state.update(app, |state, cx| state.on_trigger_click(
                Some(bounds()),
                None,
                cx
            ))),
            ToggleOutcome::Opened
        );
        assert!(cx.update(|app| state.read(app).is_open()));
        assert_eq!(
            cx.update(|app| state.update(app, |state, cx| state.on_trigger_click(
                Some(bounds()),
                None,
                cx
            ))),
            ToggleOutcome::Closing
        );
        assert_eq!(
            cx.update(|app| state.update(app, |state, cx| state.on_trigger_click(
                Some(bounds()),
                None,
                cx
            ))),
            ToggleOutcome::AlreadyClosing,
            "退场中再次点击不得重新打开（消灭关了又闪开）"
        );
        assert!(!cx.update(|app| state.read(app).is_open()));
    }
    #[gpui::test]
    fn outside_click_is_exempt_inside_the_trigger_rect(cx: &mut gpui::TestAppContext) {
        let state = state(cx);
        cx.update(|app| state.update(app, |state, cx| state.open_at(Some(bounds()), None, cx)));
        assert_eq!(
            cx.update(|app| state.update(app, |state, cx| state
                .dismiss_on_outside(gpui::point(px(20.0), px(20.0)), cx))),
            DismissOutcome::TriggerExempt
        );
        assert!(cx.update(|app| state.read(app).is_open()));
        assert_eq!(
            cx.update(|app| state.update(app, |state, cx| state
                .dismiss_on_outside(gpui::point(px(200.0), px(200.0)), cx))),
            DismissOutcome::Dismissed
        );
    }
    #[gpui::test]
    fn ime_composition_swallows_enter_and_escape(cx: &mut gpui::TestAppContext) {
        let state = state(cx);
        cx.update(|app| {
            state.update(app, |state, cx| {
                state.open_at(None, None, cx);
                state.set_ime_marked(true);
            })
        });
        assert_eq!(
            cx.update(|app| state.update(app, |state, cx| state.handle_key(PopupKey::Enter, cx))),
            KeyOutcome::Ignored
        );
        assert_eq!(
            cx.update(|app| state.update(app, |state, cx| state.handle_key(PopupKey::Escape, cx))),
            KeyOutcome::Ignored
        );
        assert!(cx.update(|app| state.read(app).is_open()));
    }
    #[gpui::test]
    fn escape_is_two_stage_when_a_search_field_is_present(cx: &mut gpui::TestAppContext) {
        let state = state(cx);
        cx.update(|app| {
            state.update(app, |state, cx| {
                state.open_at(None, None, cx);
                state.set_has_search(true);
            })
        });
        assert_eq!(
            cx.update(|app| state.update(app, |state, cx| state.handle_key(PopupKey::Escape, cx))),
            KeyOutcome::Handled
        );
        assert_eq!(
            cx.update(|app| state.update(app, |state, cx| state.handle_key(PopupKey::Escape, cx))),
            KeyOutcome::Dismissed
        );
    }
    #[gpui::test]
    fn reduced_motion_unmounts_on_the_first_frame(cx: &mut gpui::TestAppContext) {
        let state = state(cx);
        cx.update(|app| {
            state.update(app, |state, cx| {
                state.open_at(None, None, cx);
                state.begin_close(cx);
            })
        });
        let now = Instant::now();
        assert_eq!(
            cx.update(|app| state.read(app).phase(now, true)),
            PopupPhase::Closed
        );
    }
    #[gpui::test]
    fn leaving_frames_ignore_keys_until_settled(cx: &mut gpui::TestAppContext) {
        let state = state(cx);
        cx.update(|app| {
            state.update(app, |state, cx| {
                state.open_at(None, None, cx);
                state.begin_close(cx);
            })
        });
        let now = Instant::now();
        assert!(matches!(
            cx.update(|app| state.read(app).phase(now, false)),
            PopupPhase::Leaving(_)
        ));
        assert_eq!(
            cx.update(|app| state.update(app, |state, cx| state.handle_key(PopupKey::Enter, cx))),
            KeyOutcome::Ignored,
            "退场帧不得二次触发"
        );
        let settled = now + Duration::from_millis(POPUP_EXIT_MS + 1);
        assert_eq!(
            cx.update(|app| state.read(app).phase(settled, false)),
            PopupPhase::Closed
        );
    }
    #[gpui::test]
    fn active_popover_slot_closes_the_previous_panel_but_keeps_submenus(
        cx: &mut gpui::TestAppContext,
    ) {
        let first = state(cx);
        let second = state(cx);
        let submenu = state(cx);
        cx.update(|app| {
            first.update(app, |state, cx| state.open_at(None, None, cx));
            activate_popover(app, &first);
            second.update(app, |state, cx| state.open_at(None, None, cx));
            activate_popover(app, &second);
        });
        assert!(
            !cx.update(|app| first.read(app).is_open()),
            "打开新浮层必须关闭上一个非模态浮层"
        );
        let second_id = cx.update(|app| second.read(app).parent());
        assert_eq!(second_id, None);
        let parent_id = second.entity_id();
        cx.update(|app| {
            submenu.update(app, |state, cx| {
                state.open_at(None, None, cx);
                state.set_parent(Some(parent_id));
            });
            activate_popover(app, &submenu);
        });
        assert!(
            cx.update(|app| second.read(app).is_open()),
            "合法父子 Submenu 不得被单活互斥关掉"
        );
    }
    #[rustfmt::skip]
    thread_local! { static RENDERED_POPUP_FAMILY: std::cell::RefCell<Option<SharedString>> = const { std::cell::RefCell::new(None) }; }

    #[test]
    fn popup_radius_tiers_follow_design_tokens() {
        assert_eq!(PopupRadius::default(), PopupRadius::Sm);
        assert_eq!(PopupRadius::Sm.px(), px(tokens::radius::RADIUS_SM_PX));
        assert_eq!(PopupRadius::Md.px(), px(tokens::radius::RADIUS_MD_PX));
        assert_eq!(PopupRadius::Lg.px(), px(tokens::radius::RADIUS_LG_PX));
        assert_eq!(PopupRadius::Sm.px(), px(8.0));
        assert_eq!(PopupRadius::Md.px(), px(12.0));
        assert_eq!(PopupRadius::Lg.px(), px(18.0));
    }
    #[rustfmt::skip]
    pub(super) fn record_rendered_family(family: &SharedString) { RENDERED_POPUP_FAMILY.with_borrow_mut(|slot| *slot = Some(family.clone())); }

    #[rustfmt::skip]
    impl PopupSurface { pub(crate) fn last_rendered_family() -> Option<String> { RENDERED_POPUP_FAMILY.with_borrow(|slot| slot.as_ref().map(ToString::to_string)) } }
}

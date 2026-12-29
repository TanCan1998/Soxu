//! 浮层状态机与渲染壳：触发器豁免、单活互斥、退场 `inert()` 与 IME 守卫。

use std::{rc::Rc, time::Instant};

use gpui::{
    AnyElement, App, Bounds, Context, Entity, EntityId, FocusHandle, Pixels, Point, SharedString,
    WeakEntity, Window, px,
};

use super::focus::restore_focus;
use crate::theme::tokens;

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

fn record_popup_family(family: &SharedString) {
    #[cfg(test)]
    tests::record_rendered_family(family);
    #[cfg(not(test))]
    let _ = family;
}

/// 浮层渲染壳子模块（从状态机拆分，控制单文件体量）。
#[path = "popover_surface.rs"]
mod surface;
pub use self::surface::PopupSurface;

#[cfg(test)]
#[path = "popover_tests.rs"]
mod tests;

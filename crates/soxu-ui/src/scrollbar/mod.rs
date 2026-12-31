//! 叠加式滚动条与嵌套滚轮边界传递。
//!
//! 滚动条不参与布局，只按几何绘制一个滑块；滑块在滚动后短暂停留再淡出，指针悬停或拖拽时
//! 常亮。几何与透明度都是纯函数，可直接单测。嵌套滚轮到达末端时把事件交回外层容器，
//! 内容不足一屏时同样放行，避免短区块把页面滚轮吃掉。
//!
//! 模块边界：`geometry` 只做纯几何换算，`surface` 抽象可滚动表面，`overlay` 绘制叠加
//! 滚动条，`chain` 处理嵌套滚轮的边界传递，`tests` 覆盖全部纯函数与交互回归。

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{App, IntoElement, Pixels, ScrollHandle, Styled, Window, px};

mod chain;
mod geometry;
mod overlay;
mod surface;
#[cfg(test)]
mod tests;

pub use chain::{chain_vertical, contain_horizontal_scroll};
pub use geometry::Geometry;
pub use overlay::{horizontal, vertical};
pub use surface::{HorizontalScrollable, Scrollable};

/// 亚像素阈值：低于该偏移量的滚动视为噪声，不触发滚动条反馈。
pub(crate) const EPSILON_PX: f32 = 0.5;

const TRACK_WIDTH: f32 = 11.0;
const THUMB_WIDTH: f32 = 5.0;
const THUMB_WIDTH_ACTIVE: f32 = 8.0;
const THUMB_MIN: f32 = 28.0;
const TRACK_INSET: f32 = 2.0;

/// 滚动后保持常亮的时间，以及随后淡出的时长。
pub const HOLD: Duration = Duration::from_millis(900);
pub const FADE: Duration = Duration::from_millis(350);

/// 独立于滚动内容的滚动条叠加层，随宿主 id 保留滚动条与原生滚动句柄。
#[derive(gpui::IntoElement)]
pub struct ScrollArea {
    id: gpui::ElementId,
    content: gpui::Stateful<gpui::Div>,
    handle: Option<ScrollHandle>,
    state: Option<Rc<ScrollbarState>>,
    max_height: Option<Pixels>,
    measure: Option<gpui::AnyElement>,
    pin_scrollbar: bool,
}

impl ScrollArea {
    /// 填满父容器剩余高度；可用 `max_height` 改为按内容增高。
    pub fn new(id: impl Into<gpui::ElementId>, content: gpui::Stateful<gpui::Div>) -> Self {
        Self {
            id: id.into(),
            content,
            handle: None,
            state: None,
            max_height: None,
            measure: None,
            pin_scrollbar: false,
        }
    }

    /// 复用宿主持有的句柄，例如终端自动滚到底。
    pub fn track(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    /// 绑定宿主持久持有的滚动条状态，跨卸载保留滚动反馈。
    pub fn scrollbar_state(mut self, state: &Rc<ScrollbarState>) -> Self {
        self.state = Some(state.clone());
        self
    }

    /// 高度随内容增长，达到上限后开启内部滚动。
    pub fn max_height(mut self, max_height: Pixels) -> Self {
        self.max_height = Some(max_height);
        self
    }

    /// 内容溢出时让滚动条常亮，明确提示还有可滚动内容（首屏静态也可见）。
    pub fn always_show_scrollbar(mut self) -> Self {
        self.pin_scrollbar = true;
        self
    }

    /// 在与滚动内容隔离的外层测量可视区。
    pub fn measure(mut self, measure: impl IntoElement) -> Self {
        self.measure = Some(measure.into_any_element());
        self
    }
}

impl gpui::RenderOnce for ScrollArea {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui::{ParentElement as _, StatefulInteractiveElement as _};
        let saved = window.use_keyed_state(self.id.clone(), cx, |_, _| {
            (ScrollHandle::new(), ScrollbarState::new())
        });
        let (saved_handle, state) = saved.read(cx);
        let handle = self.handle.unwrap_or_else(|| saved_handle.clone());
        let state = self.state.as_ref().unwrap_or(state);
        if self.pin_scrollbar {
            state.pin_visible();
        }
        let mut content = self.content.overflow_y_scroll().track_scroll(&handle);
        let mut viewport = gpui::div().relative().w_full().min_w_0();
        if let Some(height) = self.max_height {
            content = content.max_h(height);
        } else {
            viewport = viewport.flex_1().min_h_0().flex().flex_col();
            content = content.flex_1().min_h_0();
        }
        viewport
            .child(chain_vertical(content, &handle))
            .children(self.measure)
            .child(vertical(&handle, state))
    }
}

/// 每个可滚动区域持有一个，跨帧保存拖拽、悬停与揭示计时。
#[derive(Debug, Default)]
pub struct ScrollbarState {
    grab_offset: Cell<Option<f32>>,
    hovered: Cell<bool>,
    last_scroll: Cell<Option<Instant>>,
    last_offset: Cell<Option<Pixels>>,
    fade_armed: Cell<bool>,
    /// 常亮：内容溢出时滚动条不随停留计时淡出，作为明确的滚动可见性提示。
    pinned: Cell<bool>,
}

impl ScrollbarState {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    /// 让滚动条在内容溢出时常亮（不参与淡出计时）。
    pub fn pin_visible(&self) {
        self.pinned.set(true);
    }

    /// 是否被要求常亮。
    pub fn is_pinned(&self) -> bool {
        self.pinned.get()
    }

    pub fn is_grabbed(&self) -> bool {
        self.grab_offset.get().is_some()
    }

    /// 拖拽或悬停期间，下层滚轮监听必须忽略这些事件。
    pub fn engaged(&self) -> bool {
        self.hovered.get() || self.is_grabbed()
    }

    fn observe(&self, offset: Pixels, now: Instant) {
        if let Some(previous) = self.last_offset.replace(Some(offset))
            && (offset - previous).abs() > px(0.5)
        {
            self.last_scroll.set(Some(now));
        }
    }
}

/// 常亮、停留或淡出中的透明度。
pub fn opacity(since_scroll: Option<Duration>, hovered: bool, grabbed: bool) -> f32 {
    bar_opacity(since_scroll, hovered, grabbed, false)
}

/// 叠加常亮开关后的滚动条透明度：常亮时内容溢出即恒为 1。
pub fn bar_opacity(
    since_scroll: Option<Duration>,
    hovered: bool,
    grabbed: bool,
    pinned: bool,
) -> f32 {
    if pinned {
        return 1.0;
    }
    if hovered || grabbed {
        return 1.0;
    }
    let Some(elapsed) = since_scroll else {
        return 0.0;
    };
    if elapsed < HOLD {
        return 1.0;
    }
    (1.0 - (elapsed - HOLD).as_secs_f32() / FADE.as_secs_f32()).clamp(0.0, 1.0)
}

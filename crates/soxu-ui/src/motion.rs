//! 帧时钟：原生高刷、闲置停表与压力下的温和步进。
//!
//! `FrameClock` 跟随 `request_animation_frame` 的原生节奏；无有效租约、窗口不可见、非活动或
//! 减弱动效时立即停表，不会产生隐藏的持续重绘。CPU 超预算只对循环指示器生效并保底 60Hz。
//! 失败模式：租约覆盖整段动画时，停止绘制后必须在同一次更新内 `release`；否则下一次真实
//! 输入会重新唤醒循环。

use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};

use gpui::{App, Window};

pub use crate::press::{is_double_click, release_pressed, within_double_click_window};

pub const LEASE: Duration = Duration::from_millis(300);
/// 压力下允许的最长间隔（60Hz）；没有更低的前台帧率上限。
pub const MAX_INTERVAL: Duration = Duration::from_millis(16);
const WINDOW: usize = 8;

thread_local! {
    static LEASE_UNTIL: Cell<Option<Instant>> = const { Cell::new(None) };
    static STRIDE: Cell<u32> = const { Cell::new(1) };
    static FRAME_INDEX: Cell<u32> = const { Cell::new(0) };
    static CPU: RefCell<[f32; WINDOW]> = const { RefCell::new([0.0; WINDOW]) };
    static CPU_FILLED: Cell<usize> = const { Cell::new(0) };
}

/// 申请租约；`Duration::ZERO` 表示只唤醒一帧。
pub fn lease(window: &Window, for_duration: Duration) {
    let now = Instant::now();
    let deadline = if for_duration.is_zero() {
        now
    } else {
        now + for_duration.max(Duration::from_millis(1))
    };
    LEASE_UNTIL.with(|cell| cell.set(Some(deadline)));
    window.request_animation_frame();
}

pub fn stride(stride: u32) {
    STRIDE.with(|cell| cell.set(stride.max(1)));
}

/// 是否已经停表：无租约、过期、减弱动效或窗口不可见/非活动。
pub fn idle(window: &Window, cx: &App) -> bool {
    if cx.reduce_motion() || !window.is_window_active() || !window.is_visible() {
        return true;
    }
    LEASE_UNTIL.with(|cell| cell.get().is_none_or(|deadline| Instant::now() > deadline))
}

/// 一次帧推进：返回本帧是否应该绘制；绘制后按需继续请求下一帧。
pub fn tick(window: &Window, cx: &App, cpu: Duration) -> bool {
    if idle(window, cx) {
        return false;
    }
    record_cpu(cpu.as_secs_f32() * 1000.0);
    let n = FRAME_INDEX.with(|cell| cell.get() + 1);
    FRAME_INDEX.with(|cell| cell.set(n));
    if !n.is_multiple_of(STRIDE.with(Cell::get)) {
        window.request_animation_frame();
        return false;
    }
    window.request_animation_frame();
    true
}

fn record_cpu(ms: f32) {
    CPU.with_borrow_mut(|samples| {
        let filled = CPU_FILLED.with(Cell::get);
        samples[filled % WINDOW] = ms;
        CPU_FILLED.with(|cell| cell.set((filled + 1).min(WINDOW)));
    });
}

pub fn cpu_average_ms() -> f32 {
    let filled = CPU_FILLED.with(Cell::get);
    if filled == 0 {
        return 0.0;
    }
    CPU.with_borrow(|samples| samples[..filled].iter().sum::<f32>() / filled as f32)
}

/// 循环指示器已逼近帧预算时降低步进频率；间隔永不超过 60Hz 对应的 16ms。
pub fn indicator_interval() -> Duration {
    if cpu_average_ms() >= 12.0 {
        Duration::from_millis(33)
    } else {
        MAX_INTERVAL
    }
}

pub fn release() {
    LEASE_UNTIL.with(|cell| cell.set(None));
}

/// 单测用：清空进程内全部时钟状态。
pub fn reset_for_test() {
    release();
    STRIDE.with(|cell| cell.set(1));
    FRAME_INDEX.with(|cell| cell.set(0));
    CPU.with_borrow_mut(|samples| *samples = [0.0; WINDOW]);
    CPU_FILLED.with(|cell| cell.set(0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_average_only_smooths_recent_samples() {
        reset_for_test();
        for ms in [4.0, 8.0, 12.0, 16.0] {
            record_cpu(ms);
        }
        assert_eq!(cpu_average_ms(), 10.0);
        reset_for_test();
        for _ in 0..WINDOW {
            record_cpu(2.0);
        }
        assert_eq!(cpu_average_ms(), 2.0, "滑动窗口只保留最近 WINDOW 帧");
    }

    #[test]
    fn indicator_never_drops_below_sixty_hertz() {
        reset_for_test();
        assert_eq!(indicator_interval(), MAX_INTERVAL);
        for _ in 0..WINDOW {
            record_cpu(15.0);
        }
        assert!(indicator_interval() <= Duration::from_millis(34));
        assert!(indicator_interval() >= MAX_INTERVAL);
    }
}

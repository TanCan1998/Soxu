//! 原生帧节奏、有限租约和可反向的宽度过渡。

use std::time::{Duration, Instant};

use gpui::{App, Context, Hsla, IntoElement, Render, Window, div, px};
use gpui::{InteractiveElement as _, Styled as _};

pub use gpui::{AnimationExt, SpringAnimation, SpringConfig};

/// 续租间隔。宿主停止续租后，动画最多在当前租期内继续运行。
pub const LEASE: Duration = Duration::from_millis(300);
const SIXTY_HZ: Duration = Duration::from_nanos(16_666_667);

/// 一个动画来源的租约。所有来源使用窗口原生 VSync，由 GPUI 合并帧请求。
#[derive(Default)]
pub struct FrameClock {
    deadline: Option<Instant>,
}

impl FrameClock {
    /// 将当前租约延长到 300ms 后。
    pub fn lease(&mut self, now: Instant) {
        self.deadline = Some(now + LEASE);
    }

    /// 结束当前租约。
    pub fn release(&mut self) {
        self.deadline = None;
    }

    /// 停表条件，包括尚未租用、租期结束、窗口停用和减弱动效。
    pub fn idle(&self, now: Instant, window: &Window, cx: &App) -> bool {
        !should_run(
            self.deadline,
            now,
            cx.reduce_motion(),
            window.is_window_active(),
            window.is_visible(),
        )
    }

    /// 请求本视图的下一帧。返回是否仍处于活跃租期。
    pub fn tick(&self, now: Instant, window: &Window, cx: &App) -> bool {
        if self.idle(now, window, cx) {
            return false;
        }
        window.request_animation_frame();
        true
    }
}

fn should_run(
    deadline: Option<Instant>,
    now: Instant,
    reduce_motion: bool,
    active: bool,
    visible: bool,
) -> bool {
    !reduce_motion && active && visible && deadline.is_some_and(|deadline| now <= deadline)
}

/// 非关键指示器允许的采样步长。仅当跳过一帧后仍至少有 60Hz 时才使用两帧步长。
pub fn stride(refresh: Option<Duration>, average_cpu: Option<Duration>) -> u32 {
    match (refresh, average_cpu) {
        (Some(period), Some(cpu))
            if period.saturating_mul(2) <= SIXTY_HZ && cpu >= period.mul_f32(0.85) =>
        {
            2
        }
        _ => 1,
    }
}

/// 透明覆盖层，拦截退场期间传到底层的指针事件。
pub fn inert() -> impl IntoElement {
    div().absolute().inset_0().occlude()
}

/// 实际显示值可在动画中途重新定向。宿主以此设置裁剪外层宽度，内层保持恒宽。
pub struct WidthTween {
    from: f32,
    target: f32,
    started: Instant,
    duration: Duration,
}

impl WidthTween {
    /// 创建一个静止的宽度过渡。
    pub fn new(width: f32, duration: Duration, now: Instant) -> Self {
        Self {
            from: width,
            target: width,
            started: now,
            duration,
        }
    }

    /// 从当前可见宽度开始过渡，反向时保持位置连续。
    pub fn retarget(&mut self, width: f32, now: Instant) {
        if width != self.target {
            self.from = self.width(now, false);
            self.target = width;
            self.started = now;
        }
    }

    /// 读取本帧宽度；减弱动效直接返回目标宽度。
    pub fn width(&self, now: Instant, reduced: bool) -> f32 {
        if reduced || self.duration.is_zero() {
            return self.target;
        }
        let t = (now.saturating_duration_since(self.started).as_secs_f32()
            / self.duration.as_secs_f32())
        .min(1.0);
        self.from + (self.target - self.from) * (1.0 - (1.0 - t).powi(3))
    }
}

/// 有到期时间的短暂视觉线索。
pub struct Cue(Instant);

impl Cue {
    /// 以当前时刻起算的持续时间创建线索。
    pub fn new(now: Instant, duration: Duration) -> Self {
        Self(now + duration)
    }

    /// 当前是否仍应显示。
    pub fn active(&self, now: Instant) -> bool {
        now < self.0
    }
}

/// 退场期间保留的展示内容，与阻止穿透的遮罩搭配使用。
pub struct Leaving<T> {
    pub content: T,
    pub cue: Cue,
}

/// 通用显隐阶段：入场 / 稳定 / 退场，`t` 为 `0..=1` 归一化进度。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Presence {
    /// 完全隐藏，不渲染任何节点。
    Hidden,
    /// 入场中。
    Entering(f32),
    /// 稳定显示。
    Visible,
    /// 退场中。
    Leaving(f32),
}

impl Presence {
    /// 内容不透明度：入场渐显、退场渐隐。
    pub fn opacity(self) -> f32 {
        match self {
            Self::Hidden => 0.0,
            Self::Entering(t) => ease_out_expo(t),
            Self::Visible => 1.0,
            Self::Leaving(t) => 1.0 - t.clamp(0.0, 1.0),
        }
    }

    /// 是否处于退场中间帧（需要挂载 `inert()` 并请求下一帧）。
    pub fn is_leaving(self) -> bool {
        matches!(self, Self::Leaving(_))
    }

    /// 可见进度：入场按 `ease_out_expo` 归一到 `0..=1`，退场按线性进度返回剩余可见度。
    pub fn amount(self) -> f32 {
        self.opacity()
    }
}

/// 入场 / 退场计时器：宿主传入目标开关，渲染层只读阶段。
///
/// 与 [`Cue`] / [`Leaving`] 同一语义：退场从关闭瞬间起算固定时长，期间由
/// [`inert`] 阻断穿透；减弱动效下首帧即卸载，不做中间帧。
#[derive(Clone, Copy, Debug)]
pub struct PresenceClock {
    open: bool,
    since: Instant,
    enter: Duration,
    exit: Duration,
}

impl PresenceClock {
    /// 以目标开关与入 / 退场时长（毫秒）创建计时器。
    ///
    /// 以「关闭」创建时把计时起点前移一个退场时长，使首帧直接是 [`Presence::Hidden`]，
    /// 不会在挂载瞬间闪出一帧退场遮罩。
    pub fn new(open: bool, enter_ms: u64, exit_ms: u64) -> Self {
        Self::new_at(open, enter_ms, exit_ms, Instant::now())
    }

    /// 以显式时刻作为计时起点创建计时器（宿主可注入冻结 / 虚拟时钟）。
    pub fn new_at(open: bool, enter_ms: u64, exit_ms: u64, now: Instant) -> Self {
        let enter = Duration::from_millis(enter_ms);
        let exit = Duration::from_millis(exit_ms);
        Self {
            open,
            since: if open {
                now
            } else {
                now.checked_sub(exit).unwrap_or(now)
            },
            enter,
            exit,
        }
    }

    /// 同步宿主开关；开关真正翻转时重置计时起点。返回是否发生变化。
    pub fn sync(&mut self, open: bool, now: Instant) -> bool {
        if self.open == open {
            return false;
        }
        self.open = open;
        self.since = now;
        true
    }

    /// 当前是否以「展开」为目标。
    pub fn open(&self) -> bool {
        self.open
    }

    /// 读取本帧阶段；减弱动效下直接给出终态（首帧即卸载）。
    pub fn phase(&self, now: Instant, reduced: bool) -> Presence {
        if reduced {
            return if self.open {
                Presence::Visible
            } else {
                Presence::Hidden
            };
        }
        let (total, open) = (if self.open { self.enter } else { self.exit }, self.open);
        let progress = if total.is_zero() {
            1.0
        } else {
            (now.saturating_duration_since(self.since).as_secs_f32() / total.as_secs_f32())
                .clamp(0.0, 1.0)
        };
        if open {
            if progress >= 1.0 {
                Presence::Visible
            } else {
                Presence::Entering(progress)
            }
        } else if progress >= 1.0 {
            Presence::Hidden
        } else {
            Presence::Leaving(progress)
        }
    }
}

/// `ease_out_expo`：对应设计令牌 `cubic-bezier(0.16, 1.0, 0.3, 1.0)`。
pub fn ease_out_expo(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if t >= 1.0 {
        1.0
    } else {
        1.0 - 2.0_f32.powf(-10.0 * t)
    }
}

/// 运行中的状态圆点。由原生场景更新透明度，不逐帧重渲染控件树。
pub struct Pulse {
    color: Hsla,
    running: bool,
    reduced: bool,
    _window: [gpui::Subscription; 2],
}

impl Pulse {
    /// 创建静态圆点，窗口关闭、隐藏或失活时不保留循环动效。
    pub fn new(color: Hsla, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            color,
            running: false,
            reduced: false,
            _window: [
                cx.observe_window_activation(window, |_, _, cx| cx.notify()),
                cx.observe_window_visibility(window, |_, _, _, cx| cx.notify()),
            ],
        }
    }

    /// 更新运行、减弱动效和主题色；减弱动效时移除场景中的循环动画。
    pub fn set(&mut self, running: bool, reduced: bool, color: Hsla, cx: &mut Context<Self>) {
        if (self.running, self.reduced, self.color) != (running, reduced, color) {
            self.running = running;
            self.reduced = reduced;
            self.color = color;
            cx.notify();
        }
    }
}

impl Render for Pulse {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use gpui::{Easing, TimedTransformation, Transformation, svg};
        const DOT: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 6 6"><circle cx="3" cy="3" r="3" /></svg>"#;
        let dot = svg().data(DOT).size(px(6.0)).text_color(self.color);
        if self.running
            && !self.reduced
            && !cx.reduce_motion()
            && window.is_visible()
            && window.is_window_active()
        {
            let mut pulse = TimedTransformation::new(Duration::from_secs(1))
                .from(Transformation::alpha(1.0))
                .to(Transformation::alpha(0.4))
                .with_easing(Easing::EaseInOut)
                .alternate();
            if let Some(refresh) = window.refresh_interval(cx)
                && stride(Some(refresh), crate::frame_probe::cpu_average()) > 1
            {
                pulse =
                    pulse.with_max_fps((1.0 / refresh.saturating_mul(2).as_secs_f32()).max(60.0));
            }
            dot.with_timed_transformation(pulse)
                .debug_selector(|| "pulse-animated".into())
        } else {
            dot
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_stops_without_live_lease_motion_or_visibility() {
        let now = Instant::now();
        let mut clock = FrameClock::default();
        assert!(!should_run(clock.deadline, now, false, true, true));
        clock.lease(now);
        assert!(should_run(clock.deadline, now, false, true, true));
        assert!(!should_run(
            clock.deadline,
            now + LEASE + Duration::from_millis(1),
            false,
            true,
            true
        ));
        assert!(!should_run(clock.deadline, now, true, true, true));
        assert!(!should_run(clock.deadline, now, false, false, true));
        assert!(!should_run(clock.deadline, now, false, true, false));
        clock.release();
        assert!(!should_run(clock.deadline, now, false, true, true));
    }

    #[test]
    fn step_retains_at_least_sixty_hertz_on_high_refresh_displays() {
        for hz in [60.0, 90.0, 120.0, 144.0] {
            let period = Duration::from_secs_f64(1.0 / hz);
            assert_eq!(stride(Some(period), None), 1);
            let step = stride(Some(period), Some(period));
            assert!(hz / f64::from(step) >= 60.0);
            assert_eq!(step, if hz >= 120.0 { 2 } else { 1 });
        }
    }

    #[test]
    fn width_reversal_has_no_position_jump() {
        let now = Instant::now();
        let duration = Duration::from_millis(200);
        let mut tween = WidthTween::new(0.0, duration, now);
        tween.retarget(100.0, now);
        let midway = now + duration / 2;
        let visible = tween.width(midway, false);
        tween.retarget(0.0, midway);
        assert_eq!(tween.width(midway, false), visible);
        assert_eq!(tween.width(midway + duration, false), 0.0);
    }

    #[test]
    fn presence_clock_enters_holds_and_leaves_on_synthetic_time() {
        let mut clock = PresenceClock::new(false, 220, 150);
        let start = Instant::now() + Duration::from_millis(300);
        assert_eq!(clock.phase(start, false), Presence::Hidden);
        assert!(clock.sync(true, start));
        assert_eq!(
            clock.phase(start + Duration::from_millis(110), false),
            Presence::Entering(0.5)
        );
        assert_eq!(
            clock.phase(start + Duration::from_millis(220), false),
            Presence::Visible
        );
        assert!(!clock.sync(true, start));
        assert!(clock.sync(false, start + Duration::from_millis(300)));
        let leaving = clock.phase(start + Duration::from_millis(375), false);
        assert!(leaving.is_leaving(), "退场窗口必须处于 Leaving 阶段");
        assert!((leaving.opacity() - 0.5).abs() < 0.01);
        assert_eq!(
            clock.phase(start + Duration::from_millis(450), false),
            Presence::Hidden
        );
    }

    #[test]
    fn reduced_motion_unmounts_on_the_first_frame_in_both_directions() {
        let now = Instant::now();
        let mut clock = PresenceClock::new(true, 220, 150);
        assert_eq!(clock.phase(now, true), Presence::Visible);
        clock.sync(false, now);
        assert_eq!(clock.phase(now, true), Presence::Hidden);
    }
}

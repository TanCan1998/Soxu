//! 壳层纯数学缓动：与 `tokens.json -> motion` 曲线一一对应，无任何 UI 原语。
//!
//! 组件、图标、按钮一律来自 `soxu_ui`；本文件只保留运行时曲线求值。

use crate::tokens::motion;

/// 主题过渡时长（`motion.themeTransitionDuration`）。
pub const THEME_MS: u64 = motion::THEME_TRANSITION_DURATION_MS;

/// `ease_out_expo`：对应 `cubic-bezier(0.16, 1.0, 0.3, 1.0)`（`pages/07` §7.1）。
pub fn ease_out_expo(t: f32) -> f32 {
    if t >= 1.0 {
        1.0
    } else {
        1.0 - 2.0f32.powf(-10.0 * t)
    }
}

/// `ease_fast_out`：对应 `cubic-bezier(0.2, 0.0, 0.0, 1.0)`（`pages/07` §7.1）。
pub fn ease_fast_out(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

/// 减弱动效时的插值：直接落到终点（跳过中间帧）。
pub fn tween(reduce_motion: bool, t: f32) -> f32 {
    if reduce_motion { 1.0 } else { ease_out_expo(t) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curves_hit_both_endpoints_and_stay_monotonic() {
        for curve in [ease_out_expo, ease_fast_out] {
            assert!((curve(0.0)).abs() < f32::EPSILON);
            assert!((curve(1.0) - 1.0).abs() < f32::EPSILON);
            let mut previous = 0.0;
            for step in 0..=100 {
                let value = curve(step as f32 / 100.0);
                assert!(value >= previous - f32::EPSILON, "缓动必须单调不减");
                previous = value;
            }
        }
        assert_eq!(tween(true, 0.3), 1.0);
        assert_eq!(tween(false, 1.0), 1.0);
        assert_eq!(THEME_MS, 340);
    }
}

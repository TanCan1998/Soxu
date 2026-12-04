//! 按压与双击的纯判定，供自绘控件的双路径清理复用。

use std::time::Duration;

/// 清一次按压态；再次调用必须是无害的，这样 `on_mouse_up` 与 `on_mouse_up_out` 双路径都安全。
pub fn release_pressed(pressed: &mut bool) -> bool {
    std::mem::replace(pressed, false)
}

/// 平台按 1、2、3、4 计数双击；只有偶数次才是双击的第二次按下。
pub fn is_double_click(click_count: usize) -> bool {
    click_count >= 2 && click_count.is_multiple_of(2)
}

/// 两次按下之间的间隔是否仍在双击窗口内（沿用按压令牌时长）。
pub fn within_double_click_window(gap: Duration) -> bool {
    let ms = gap.as_millis();
    ms > 0 && ms <= u128::from(crate::theme::tokens::motion::PRESS_DURATION_MS * 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressed_clears_once_and_stays_clear() {
        let mut pressed = true;
        assert!(release_pressed(&mut pressed));
        assert!(!release_pressed(&mut pressed));
    }

    #[test]
    fn double_click_pairing_matches_platform_counts() {
        assert!(!is_double_click(0));
        assert!(!is_double_click(1));
        assert!(is_double_click(2));
        assert!(!is_double_click(3));
        assert!(is_double_click(4));
    }

    #[test]
    fn double_click_window_rejects_zero_and_slow_presses() {
        assert!(!within_double_click_window(Duration::ZERO));
        assert!(within_double_click_window(Duration::from_millis(120)));
        assert!(!within_double_click_window(Duration::from_secs(2)));
    }
}

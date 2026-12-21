//! 终端按键序列与像素→行列换算（纯函数，可单测）。

use soxu_protocol::PtySize;

/// 回车。
pub const ENTER: &str = "\r";
/// Tab。
pub const TAB: &str = "\t";
/// 退格（DEL）。
pub const BACKSPACE: &str = "\u{7f}";
/// Esc。
pub const ESCAPE: &str = "\u{1b}";
/// `Ctrl+C` = ETX / SIGINT。
pub const INTERRUPT: &str = "\u{3}";
/// 上。
pub const UP: &str = "\u{1b}[A";
/// 下。
pub const DOWN: &str = "\u{1b}[B";
/// 右。
pub const RIGHT: &str = "\u{1b}[C";
/// 左。
pub const LEFT: &str = "\u{1b}[D";
/// Home。
pub const HOME: &str = "\u{1b}[H";
/// End。
pub const END: &str = "\u{1b}[F";
/// Delete。
pub const DELETE: &str = "\u{1b}[3~";

/// 供渲染使用的尺寸（列 × 行）。
pub fn size_of(columns: u16, rows: u16) -> Option<PtySize> {
    PtySize::new(columns, rows).ok()
}

/// 等宽字形宽度与代码字号的比例（几何近似，仅用于把像素换算成列数）。
pub const CHAR_WIDTH_RATIO: f32 = 0.6;

/// 终端行最小高度（基准 `13px` 代码字号的单行盒）。
pub const TERMINAL_LINE_MIN_HEIGHT_PX: f32 = 16.0;

/// 行高与代码字号的比例：与渲染侧行最小高度共用同一常量，消除测量/渲染偏差。
pub const LINE_HEIGHT_RATIO: f32 =
    TERMINAL_LINE_MIN_HEIGHT_PX / crate::tokens::typography::TEXT_CODE_PX;

/// 按终端渲染区的像素尺寸换算「列 × 行」，并夹紧到协议上限。
///
/// 372px 宽的抽屉内终端不会被算成 80×24：列数严格由实际宽度推导
/// （例如 372px / (12.5×0.6) ≈ 49 列），避免服务端按错误的换行宽度渲染。
pub fn size_for_area(width_px: f32, height_px: f32) -> (u16, u16) {
    size_for_area_with_font(width_px, height_px, crate::tokens::typography::TEXT_CODE_PX)
}

/// 按当前代码字号换算终端「列 × 行」；行高比例与渲染侧 `LINE_HEIGHT_RATIO` 统一。
pub fn size_for_area_with_font(width_px: f32, height_px: f32, font_px: f32) -> (u16, u16) {
    let font = font_px.max(1.0);
    let columns = (width_px.max(0.0) / (font * CHAR_WIDTH_RATIO)).floor();
    let rows = (height_px.max(0.0) / (font * LINE_HEIGHT_RATIO)).floor();
    let clamp = |value: f32, max: u16| -> u16 {
        let bounded = value.clamp(1.0, f32::from(max));
        u16::try_from(bounded.round() as i64)
            .unwrap_or(1)
            .clamp(1, max)
    };
    (
        clamp(columns, soxu_protocol::pty::PTY_MAX_COLUMNS),
        clamp(rows, soxu_protocol::pty::PTY_MAX_ROWS),
    )
}

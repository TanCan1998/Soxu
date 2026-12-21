//! `Terminal` 页签（Soxu #308）：**单窗格**受控 PTY 的最小闭环。
//!
//! 设计边界：
//! - **单窗格**：不做分屏；分屏留给后续 Issue（见 `docs/dev/desktop-inspector-2026-12-02.md`）；
//! - **追加而非重建**：输出按序号追加到本地缓冲，渲染只读缓冲，不在每帧重建历史；
//! - **不凭空补历史**：重连只按会话快照恢复「状态/尺寸/退出信息」；
//! - **会话隔离**：每个会话各持一份 `PtySessionView`（含缓冲），切走保留、切回复原；
//! - **诚实**：序号缺口、缓冲截断、进程退出、主动关闭、权限不足都可见，绝不静默。
//!
//! 模块拆分（Wave E1）：VT 解析（[`vt`]）、本地缓冲（[`buffer`]）、会话状态（[`state`]）
//! 与渲染（[`view`]）各自成文件，全部 ≤ 500 行。

pub mod buffer;
pub mod keys;
pub mod state;
pub mod view;
pub mod vt;

pub use buffer::{
    AppendOutcome, TERMINAL_BUFFER_MAX_BYTES, TERMINAL_RENDER_MAX_LINES, TerminalBuffer,
};
pub use keys::{
    CHAR_WIDTH_RATIO, LINE_HEIGHT_RATIO, TERMINAL_LINE_MIN_HEIGHT_PX, size_for_area,
    size_for_area_with_font, size_of,
};
pub use state::{PtySessionView, PtyState, TerminalState, close_reason_label};
pub(crate) use view::TerminalGate;
pub use vt::{TermCell, TermColor, TermLine, TermSpan, parse_document, render_lines};

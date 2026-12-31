//! VT 解析（`pages/01` §4 `Terminal`）：SGR 16/256/真彩色与文字属性、
//! DECSTBM 滚动区、备用屏幕缓冲区及基础全屏 TUI 光标定位/清屏。
//!
//! 保留有界线性行模型与列/行上限；未知或非法序列安全消费，不吞同批普通文本。

mod screen;
mod sgr;

use crate::right_panel::terminal::buffer::TERMINAL_RENDER_MAX_LINES;

/// ANSI 16 色（前景 SGR 30–37 / 90–97，背景 SGR 40–47 / 100–107）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TermColor {
    /// 默认前景。
    #[default]
    Default,
    /// 黑。
    Black,
    /// 红。
    Red,
    /// 绿。
    Green,
    /// 黄。
    Yellow,
    /// 蓝。
    Blue,
    /// 品红。
    Magenta,
    /// 青。
    Cyan,
    /// 白。
    White,
    /// 亮黑（灰）。
    BrightBlack,
    /// 亮红。
    BrightRed,
    /// 亮绿。
    BrightGreen,
    /// 亮黄。
    BrightYellow,
    /// 亮蓝。
    BrightBlue,
    /// 亮品红。
    BrightMagenta,
    /// 亮青。
    BrightCyan,
    /// 亮白。
    BrightWhite,
    /// 256 色索引（0–15 映射主题 ANSI，16–255 按 xterm 调色板）。
    Indexed(u8),
    /// 24-bit 真彩色。
    Rgb24(u8, u8, u8),
}

/// 一段带样式的可见文本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermSpan {
    /// 可见文本（已剥离控制序列）。
    pub text: String,
    /// 前景色。
    pub color: TermColor,
    /// 显式背景色；`None` 透出终端表面。
    pub bg: Option<TermColor>,
    /// 是否加粗（SGR 1）。
    pub bold: bool,
    /// 是否淡色（SGR 2）。
    pub dim: bool,
    /// 是否斜体（SGR 3）。
    pub italic: bool,
    /// 是否带下划线（SGR 4）。
    pub underline: bool,
    /// 是否反显（SGR 7）。
    pub inverse: bool,
    /// 是否删除线（SGR 9）。
    pub strikethrough: bool,
}

/// 一个终端单元：字符 + 样式（行模型的最小单位）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermCell {
    /// 字符（不含控制符）。
    pub ch: char,
    /// 前景色。
    pub color: TermColor,
    /// 显式背景色；`None` 透出终端表面。
    pub bg: Option<TermColor>,
    /// 是否加粗。
    pub bold: bool,
    /// 是否淡色。
    pub dim: bool,
    /// 是否斜体。
    pub italic: bool,
    /// 是否带下划线。
    pub underline: bool,
    /// 是否反显。
    pub inverse: bool,
    /// 是否删除线。
    pub strikethrough: bool,
}

/// 一行终端输出（按列存放单元，覆写而不是追加）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TermLine {
    /// 该行的单元，按列存放。
    pub cells: Vec<TermCell>,
}

impl TermLine {
    /// 行文本（右侧空白会被去掉，符合终端显示习惯）。
    pub fn text(&self) -> String {
        self.cells
            .iter()
            .map(|cell| cell.ch)
            .collect::<String>()
            .trim_end()
            .to_owned()
    }
}

/// 单行最大列数：防止异常序列把内存撑爆（超出部分丢弃）。
pub(super) const VT_MAX_COLUMNS: usize = 4096;
/// 屏幕最大行数：普通/备用屏与滚动定位都不得突破。
pub(super) const VT_MAX_ROWS: usize = 4096;

/// 把输出文本解析成「行 → 单元」结构。
///
/// **支持范围**：
/// - 行模型：按列覆写 + 光标推进（`\r`、`\n`、`\b`/DEL、`\t`）；
/// - SGR 16 色、256 色（`38;5;n` / `48;5;n`）、24-bit 真彩色（`38;2;r;g;b` /
///   `48;2;r;g;b`，兼容冒号子参数），加粗/淡色/斜体/下划线/反显/删除线；
/// - 行擦除 `K`、清屏 `J`、光标定位 `G`/`H`/`f`/`A`/`B`/`C`/`D`/`d`；
/// - DECSTBM 滚动区 `ESC[top;bottom r` / `ESC[r`，以及 `ESC D` / `ESC M` 上下滚行；
/// - 备用屏 `?1049h/l`、`?47h/l`、`?1047h/l`：进入时保存主屏与光标，退出无损恢复。
///
/// 未知 CSI 与非法 SGR 只被消费，不破坏同批普通文本。
pub fn parse_document(input: &str) -> Vec<TermLine> {
    screen::parse_rows(input.chars().map(|ch| (true, ch)))
}

/// 缓冲区若出现备用屏切换，完整解析主屏与备用屏以保留主屏旧内容；
/// 否则沿用仅推进最近窗口外前缀样式状态的轻量路径。
fn uses_alternate_screen(buffer: &str) -> bool {
    let bytes = buffer.as_bytes();
    let mut index = 0;
    while index + 2 < bytes.len() {
        if bytes[index] == 0x1b && bytes[index + 1] == b'[' && bytes[index + 2] == b'?' {
            let mut end = index + 3;
            while end < bytes.len() && !(0x40..=0x7e).contains(&bytes[end]) {
                end += 1;
            }
            if end < bytes.len()
                && matches!(bytes[end], b'h' | b'l')
                && buffer[index + 3..end].split(';').any(|part| {
                    let mode = part.parse::<u32>().ok();
                    matches!(mode, Some(47 | 1047 | 1049))
                })
            {
                return true;
            }
        }
        index += 1;
    }
    false
}

/// 渲染窗口：只输出最后 [`TERMINAL_RENDER_MAX_LINES`] 行对应样式段。
pub fn render_lines(buffer: &str) -> Vec<Vec<TermSpan>> {
    let lines = buffer.lines().collect::<Vec<_>>();
    let rows = if uses_alternate_screen(buffer) {
        screen::parse_rows(lines.into_iter().enumerate().flat_map(|(row, line)| {
            (row > 0)
                .then_some((true, '\n'))
                .into_iter()
                .chain(line.chars().map(|ch| (true, ch)))
        }))
    } else {
        let start = lines.len().saturating_sub(TERMINAL_RENDER_MAX_LINES);
        screen::parse_rows(lines.into_iter().enumerate().flat_map(move |(row, line)| {
            (row > 0)
                .then_some((row > start, '\n'))
                .into_iter()
                .chain(line.chars().map(move |ch| (row >= start, ch)))
        }))
    };
    render_spans(rows)
}

fn render_spans(rows: Vec<TermLine>) -> Vec<Vec<TermSpan>> {
    let start = rows.len().saturating_sub(TERMINAL_RENDER_MAX_LINES);
    rows[start..]
        .iter()
        .map(|line| {
            let visible_end = line
                .cells
                .iter()
                .rposition(|cell| {
                    !cell.ch.is_whitespace() || cell.bg.is_some() || cell.underline || cell.inverse
                })
                .map_or(0, |index| index + 1);
            let mut spans: Vec<TermSpan> = Vec::new();
            for cell in &line.cells[..visible_end] {
                match spans.last_mut() {
                    Some(last)
                        if last.color == cell.color
                            && last.bg == cell.bg
                            && last.bold == cell.bold
                            && last.dim == cell.dim
                            && last.italic == cell.italic
                            && last.underline == cell.underline
                            && last.inverse == cell.inverse
                            && last.strikethrough == cell.strikethrough =>
                    {
                        last.text.push(cell.ch);
                    }
                    _ => spans.push(TermSpan {
                        text: cell.ch.to_string(),
                        color: cell.color,
                        bg: cell.bg,
                        bold: cell.bold,
                        dim: cell.dim,
                        italic: cell.italic,
                        underline: cell.underline,
                        inverse: cell.inverse,
                        strikethrough: cell.strikethrough,
                    }),
                }
            }
            spans
        })
        .collect()
}

#[cfg(test)]
#[path = "vt_tests.rs"]
mod tests;

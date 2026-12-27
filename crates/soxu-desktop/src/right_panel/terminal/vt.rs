//! 极简 VT 解析（`pages/01` §4 `Terminal`）：SGR 前景、背景（40–47 / 100–107 / 49）、
//! 加粗与下划线（4 / 24），以及回车覆写、清屏和 8 列制表位（`\t`）。
//!
//! 只服务「线性输出 + 行内重绘」，不是完整终端模拟器：未知或非法 CSI 只被消费，
//! 绝不吞掉同批普通文本。仍未支持滚动区 `ESC[r]`、全屏 TUI、256 色和真彩色。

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
}

const ANSI_BASIC: [TermColor; 8] = [
    TermColor::Black,
    TermColor::Red,
    TermColor::Green,
    TermColor::Yellow,
    TermColor::Blue,
    TermColor::Magenta,
    TermColor::Cyan,
    TermColor::White,
];
const ANSI_BRIGHT: [TermColor; 8] = [
    TermColor::BrightBlack,
    TermColor::BrightRed,
    TermColor::BrightGreen,
    TermColor::BrightYellow,
    TermColor::BrightBlue,
    TermColor::BrightMagenta,
    TermColor::BrightCyan,
    TermColor::BrightWhite,
];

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
    /// 是否带下划线（SGR 4）。
    pub underline: bool,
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
    /// 是否带下划线。
    pub underline: bool,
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

/// 极简 VT 状态机：**只服务「线性输出 + 行内重绘」**，不是完整终端模拟器。
///
/// 支持范围（与 [`parse_document`] 注释一致）：SGR 16 色前景/背景、加粗和下划线，
/// 以及 `\r`、`\b`/DEL、`\t`、
/// `ESC[K`/`1K`/`2K`、`ESC[J`/`0J`/`1J`/`2J`/`3J`、`ESC[<n>G`、
/// `ESC[<n>;<m>H`/`f`、`ESC[<n>A`/`B`/`C`/`D`/`d`。
/// 未知 CSI（含私有 `?` 序列、滚动区等）只被消费，**不吞同批普通文本**。
#[derive(Clone, Debug, Default)]
struct VtState {
    lines: Vec<TermLine>,
    row: usize,
    col: usize,
    color: TermColor,
    bg: Option<TermColor>,
    bold: bool,
    underline: bool,
}

/// 单行最大列数：防止异常序列把内存撑爆（超出部分丢弃）。
const VT_MAX_COLUMNS: usize = 4096;

impl VtState {
    /// 应用 SGR 样式；扩展色参数组不支持，也不能把色值误当作独立样式。
    fn apply_sgr(&mut self, mut codes: &[u32]) {
        while let Some((&code, remaining)) = codes.split_first() {
            codes = remaining;
            match code {
                0 => {
                    self.color = TermColor::Default;
                    self.bg = None;
                    self.bold = false;
                    self.underline = false;
                }
                1 => self.bold = true,
                4 => self.underline = true,
                22 => self.bold = false,
                24 => self.underline = false,
                30..=37 => self.color = ANSI_BASIC[(code - 30) as usize],
                38 | 48 | 58 => {
                    let count = match codes.first() {
                        Some(2) => 4,
                        Some(5) => 2,
                        _ => 0,
                    };
                    codes = &codes[count.min(codes.len())..];
                }
                39 => self.color = TermColor::Default,
                40..=47 => self.bg = Some(ANSI_BASIC[(code - 40) as usize]),
                49 => self.bg = None,
                90..=97 => self.color = ANSI_BRIGHT[(code - 90) as usize],
                100..=107 => self.bg = Some(ANSI_BRIGHT[(code - 100) as usize]),
                _ => {}
            }
        }
    }

    fn ensure_line(&mut self, row: usize) {
        while self.lines.len() <= row {
            self.lines.push(TermLine::default());
        }
    }

    fn styled_cell(&self, ch: char) -> TermCell {
        TermCell {
            ch,
            color: self.color,
            bg: self.bg,
            bold: self.bold,
            underline: self.underline,
        }
    }

    fn write_char(&mut self, ch: char) {
        self.ensure_line(self.row);
        if self.col >= VT_MAX_COLUMNS {
            return;
        }
        let cell = self.styled_cell(ch);
        let line = &mut self.lines[self.row];
        if self.col < line.cells.len() {
            line.cells[self.col] = cell;
        } else {
            line.cells.resize(self.col, TermCell { ch: ' ', ..cell });
            line.cells.push(cell);
        }
        self.col += 1;
    }

    fn carriage_return(&mut self) {
        self.col = 0;
    }

    fn new_line(&mut self) {
        self.row += 1;
        self.col = 0;
        self.ensure_line(self.row);
    }

    fn backspace(&mut self) {
        self.col = self.col.saturating_sub(1);
    }

    fn tab(&mut self) {
        self.ensure_line(self.row);
        self.col = ((self.col / 8 + 1) * 8).min(VT_MAX_COLUMNS);
    }

    fn erase_in_line(&mut self, mode: u32) {
        let row = self.row;
        self.ensure_line(row);
        match mode {
            0 => self.lines[row].cells.truncate(self.col),
            1 => self.erase_to_line_start(true),
            2 => self.lines[row].cells.clear(),
            _ => {}
        }
    }

    fn erase_to_line_start(&mut self, fill_empty_columns: bool) {
        let blank = self.styled_cell(' ');
        let cells = &mut self.lines[self.row].cells;
        let end = self.col.min(VT_MAX_COLUMNS - 1) + 1;
        if fill_empty_columns && end > cells.len() {
            cells.resize(end, blank);
        }
        let existing_end = end.min(cells.len());
        cells[..existing_end].fill(blank);
    }

    fn erase_in_display(&mut self, mode: u32) {
        self.ensure_line(self.row);
        match mode {
            0 => {
                self.erase_in_line(0);
                self.lines.truncate(self.row + 1);
            }
            1 => {
                for line in &mut self.lines[..self.row] {
                    line.cells.clear();
                }
                self.erase_to_line_start(false);
            }
            // 线性行模型没有独立滚动缓冲，2J 与 3J 等效；只重建到当前光标行。
            2 | 3 => {
                self.lines.clear();
                self.ensure_line(self.row);
            }
            _ => {}
        }
    }

    fn csi(&mut self, params: &str, final_byte: char, visible: bool) {
        if !visible && final_byte != 'm' {
            return;
        }
        let Some(numbers) = params
            .split(';')
            .filter(|part| final_byte == 'm' || !part.is_empty())
            .map(|part| {
                if part.is_empty() {
                    Some(0)
                } else if part.bytes().all(|byte| byte.is_ascii_digit()) {
                    part.parse::<u32>().ok()
                } else {
                    None
                }
            })
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        let get = |index: usize, default: u32| -> u32 {
            numbers
                .get(index)
                .copied()
                .filter(|value| *value > 0)
                .unwrap_or(default)
        };
        let row = self.row;
        if visible {
            self.ensure_line(row);
        }
        match final_byte {
            'm' => self.apply_sgr(&numbers),
            'K' => self.erase_in_line(numbers.first().copied().unwrap_or(0)),
            'J' if !params.contains(';') => {
                self.erase_in_display(numbers.first().copied().unwrap_or(0));
            }
            'G' => {
                let target = get(0, 1);
                self.col = usize::try_from(target.saturating_sub(1))
                    .unwrap_or(usize::MAX)
                    .min(VT_MAX_COLUMNS);
            }
            'H' | 'f' => {
                let target_row = usize::try_from(get(0, 1).saturating_sub(1)).unwrap_or(0);
                let target_col = usize::try_from(get(1, 1).saturating_sub(1)).unwrap_or(0);
                self.row = target_row.min(VT_MAX_COLUMNS);
                self.ensure_line(self.row);
                self.col = target_col.min(VT_MAX_COLUMNS);
            }
            'A' => {
                let count = usize::try_from(get(0, 1)).unwrap_or(1);
                self.row = self.row.saturating_sub(count);
                self.ensure_line(self.row);
            }
            'B' => {
                let count = usize::try_from(get(0, 1)).unwrap_or(1);
                self.row = (self.row + count).min(VT_MAX_COLUMNS);
                self.ensure_line(self.row);
            }
            'C' => {
                let count = usize::try_from(get(0, 1)).unwrap_or(1);
                self.col = (self.col + count).min(VT_MAX_COLUMNS);
            }
            'D' => {
                let count = usize::try_from(get(0, 1)).unwrap_or(1);
                self.col = self.col.saturating_sub(count);
            }
            'd' => {
                let target_row = usize::try_from(get(0, 1).saturating_sub(1)).unwrap_or(0);
                self.row = target_row.min(VT_MAX_COLUMNS);
                self.ensure_line(self.row);
            }
            // 滚动区（`r`）等未知 CSI：只消费序列，不破坏行内容。
            _ => {}
        }
    }
}

/// 把输出文本解析成「行 → 单元」结构。
///
/// **VT 子集范围**（够用即止，不做完整模拟器）：
/// - 行模型：按列覆写 + 光标推进（这是 PSReadLine 逐键重绘能正确显示的关键）；
/// - `\r` 回列首、`\n` 换行、`\b`/DEL 回退一列、`\t` 跳到下一 8 列制表位（不覆写单元）；
/// - `ESC[K` / `0K` 截断行尾，`1K` 按当前样式填到光标列，`2K` 清空整行；
///   `ESC[<n>G`（定列）、`ESC[<n>;<m>H`/`f`（定位）、
///   `ESC[<n>A`/`B`/`C`/`D`（上下左右移）、`ESC[<n>d`（定行）；
/// - `ESC[J` / `0J` / `1J` / `2J` / `3J`（清屏，不移动光标；线性行模型没有独立滚动缓冲，
///   因此 `2J` 与 `3J` 等效，清除所有现有行内容并重建到光标行）；
/// - SGR 前景（30–37 / 90–97 / 39）、背景（40–47 / 100–107 / 49）、
///   加粗（1 / 22）、下划线（4 / 24）与全重置（0，含省略的参数槽）。
/// - CSI 非空参数段只接受 ASCII 数字，非法或数值溢出的序列整体忽略。
///
/// **仍未支持**（诚实声明）：滚动区 `ESC[r]`、
/// 全屏程序的绝对重绘（`vim`/`top` 画面不能正确复现）、256 色和真彩色。
pub fn parse_document(input: &str) -> Vec<TermLine> {
    parse_chars(input.chars().map(|ch| (true, ch)))
}

/// 共用转义扫描，窗口之前只推进 SGR，不创建行或移动窗口内的光标。
fn parse_chars(input: impl Iterator<Item = (bool, char)>) -> Vec<TermLine> {
    let mut state = VtState::default();
    let mut chars = input.peekable();
    while let Some((visible, ch)) = chars.next() {
        match ch {
            '\u{1b}' => match chars.peek() {
                Some((_, '[')) => {
                    chars.next();
                    let mut body = String::new();
                    let mut final_byte = None;
                    for (_, next) in chars.by_ref() {
                        let code = u32::from(next);
                        if (0x40..=0x7e).contains(&code) {
                            final_byte = Some(next);
                            break;
                        }
                        body.push(next);
                    }
                    if let Some(final_byte) = final_byte {
                        state.csi(&body, final_byte, visible);
                    }
                }
                Some((_, ']')) => {
                    chars.next();
                    let mut previous_was_escape = false;
                    for (_, next) in chars.by_ref() {
                        if next == '\u{7}' || (previous_was_escape && next == '\\') {
                            break;
                        }
                        previous_was_escape = next == '\u{1b}';
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            },
            _ if !visible => {}
            '\r' => state.carriage_return(),
            '\n' => state.new_line(),
            '\u{8}' | '\u{7f}' => state.backspace(),
            '\t' => state.tab(),
            other if other.is_control() => {}
            other => state.write_char(other),
        }
    }
    state.lines
}

/// 渲染窗口：只为最后 [`TERMINAL_RENDER_MAX_LINES`] 个输入行构建单元。
///
/// 先前行只回放 SGR；同一个扫描器消费跨裁切边界的转义序列。
/// 裁掉行尾没有背景和下划线的空白；带背景或下划线的空格仍占列并绘制。
pub fn render_lines(buffer: &str) -> Vec<Vec<TermSpan>> {
    let start = buffer
        .lines()
        .count()
        .saturating_sub(TERMINAL_RENDER_MAX_LINES);
    let chars = buffer.lines().enumerate().flat_map(|(row, line)| {
        (row > 0)
            .then_some((row > start, '\n'))
            .into_iter()
            .chain(line.chars().map(move |ch| (row >= start, ch)))
    });
    let document = parse_chars(chars);
    document
        .iter()
        .map(|line| {
            let visible_end = line
                .cells
                .iter()
                .rposition(|cell| !cell.ch.is_whitespace() || cell.bg.is_some() || cell.underline)
                .map_or(0, |index| index + 1);
            let mut spans: Vec<TermSpan> = Vec::new();
            for cell in &line.cells[..visible_end] {
                match spans.last_mut() {
                    Some(last)
                        if last.color == cell.color
                            && last.bg == cell.bg
                            && last.bold == cell.bold
                            && last.underline == cell.underline =>
                    {
                        last.text.push(cell.ch);
                    }
                    _ => spans.push(TermSpan {
                        text: cell.ch.to_string(),
                        color: cell.color,
                        bg: cell.bg,
                        bold: cell.bold,
                        underline: cell.underline,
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

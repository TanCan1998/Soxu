//! 极简 VT 解析（`pages/01` §4 `Terminal`）：SGR 颜色、回车覆写、清屏 `ESC[J`、
//! `ESC[0J`/`1J`/`2J`/`3J` 与 8 列制表位（`\t`）。
//!
//! 只服务「线性输出 + 行内重绘」，不是完整终端模拟器：未知 CSI 只被消费，
//! 绝不吞掉同批普通文本。仍未支持滚动区 `ESC[r]`、全屏 TUI、背景色与下划线。

use crate::right_panel::terminal::buffer::TERMINAL_RENDER_MAX_LINES;

/// ANSI 基础色（SGR 30–37 / 90–97）。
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

/// 一段带样式的可见文本。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TermSpan {
    /// 可见文本（已剥离控制序列）。
    pub text: String,
    /// 前景色。
    pub color: TermColor,
    /// 是否加粗（SGR 1）。
    pub bold: bool,
}

/// 把一个 SGR 参数列表应用到样式。
fn apply_sgr(color: &mut TermColor, bold: &mut bool, params: &str) {
    let mut codes: Vec<u32> = params
        .split(';')
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u32>().ok())
        .collect();
    if codes.is_empty() {
        codes.push(0);
    }
    for code in codes {
        match code {
            0 => {
                *color = TermColor::Default;
                *bold = false;
            }
            1 => *bold = true,
            22 => *bold = false,
            30 => *color = TermColor::Black,
            31 => *color = TermColor::Red,
            32 => *color = TermColor::Green,
            33 => *color = TermColor::Yellow,
            34 => *color = TermColor::Blue,
            35 => *color = TermColor::Magenta,
            36 => *color = TermColor::Cyan,
            37 => *color = TermColor::White,
            39 => *color = TermColor::Default,
            90 => *color = TermColor::BrightBlack,
            91 => *color = TermColor::BrightRed,
            92 => *color = TermColor::BrightGreen,
            93 => *color = TermColor::BrightYellow,
            94 => *color = TermColor::BrightBlue,
            95 => *color = TermColor::BrightMagenta,
            96 => *color = TermColor::BrightCyan,
            97 => *color = TermColor::BrightWhite,
            // 背景色、下划线等本阶段不作为可见差异，忽略而不是伪造样式。
            _ => {}
        }
    }
}

/// 一个终端单元：字符 + 样式（行模型的最小单位）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermCell {
    /// 字符（不含控制符）。
    pub ch: char,
    /// 前景色。
    pub color: TermColor,
    /// 是否加粗。
    pub bold: bool,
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
/// 支持范围（与 [`parse_document`] 注释一致）：SGR 颜色、`\r`、`\b`/DEL、`\t`、
/// `ESC[K`/`1K`/`2K`、`ESC[J`/`0J`/`1J`/`2J`/`3J`、`ESC[<n>G`、
/// `ESC[<n>;<m>H`/`f`、`ESC[<n>A`/`B`/`C`/`D`/`d`。
/// 未知 CSI（含私有 `?` 序列、滚动区等）只被消费，**不吞同批普通文本**。
#[derive(Clone, Debug, Default)]
struct VtState {
    lines: Vec<TermLine>,
    row: usize,
    col: usize,
    color: TermColor,
    bold: bool,
}

/// 单行最大列数：防止异常序列把内存撑爆（超出部分丢弃）。
const VT_MAX_COLUMNS: usize = 4096;

impl VtState {
    fn ensure_line(&mut self, row: usize) {
        while self.lines.len() <= row {
            self.lines.push(TermLine::default());
        }
    }

    fn write_char(&mut self, ch: char) {
        self.ensure_line(self.row);
        let line = &mut self.lines[self.row];
        if self.col >= VT_MAX_COLUMNS {
            return;
        }
        let cell = TermCell {
            ch,
            color: self.color,
            bold: self.bold,
        };
        if self.col < line.cells.len() {
            line.cells[self.col] = cell;
        } else {
            while line.cells.len() < self.col {
                line.cells.push(TermCell {
                    ch: ' ',
                    color: self.color,
                    bold: self.bold,
                });
            }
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
        let line = &mut self.lines[row];
        match mode {
            0 => line.cells.truncate(self.col),
            1 => {
                let upper = self.col.min(line.cells.len().saturating_sub(1));
                for cell in line.cells.iter_mut().take(upper + 1) {
                    *cell = TermCell {
                        ch: ' ',
                        color: self.color,
                        bold: self.bold,
                    };
                }
            }
            _ => line.cells.clear(),
        }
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
                self.erase_in_line(1);
            }
            // 线性行模型没有独立滚动缓冲，2J 与 3J 等效；只重建到当前光标行。
            2 | 3 => {
                self.lines.clear();
                self.ensure_line(self.row);
            }
            _ => {}
        }
    }

    fn csi(&mut self, params: &str, final_byte: char) {
        // 私有序列（`?25l`、`?9001h` 等）一律消费掉，不影响同批普通文本。
        if params.starts_with('?') || params.starts_with('>') || params.starts_with('<') {
            return;
        }
        let numbers: Vec<u32> = params
            .split(';')
            .map(|part| part.trim_start_matches(|c: char| !c.is_ascii_digit()))
            .filter_map(|part| part.parse::<u32>().ok())
            .collect();
        let get = |index: usize, default: u32| -> u32 {
            numbers
                .get(index)
                .copied()
                .filter(|value| *value > 0)
                .unwrap_or(default)
        };
        let row = self.row;
        self.ensure_line(row);
        match final_byte {
            'm' => {
                let Self { color, bold, .. } = self;
                apply_sgr(color, bold, params);
            }
            'K' => self.erase_in_line(numbers.first().copied().unwrap_or(0)),
            'J' => {
                if params.is_empty() {
                    self.erase_in_display(0);
                } else if let Ok(mode) = params.parse() {
                    self.erase_in_display(mode);
                }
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
/// - `ESC[K` / `1K` / `2K`（擦行）、`ESC[<n>G`（定列）、`ESC[<n>;<m>H`/`f`（定位）、
///   `ESC[<n>A`/`B`/`C`/`D`（上下左右移）、`ESC[<n>d`（定行）；
/// - `ESC[J` / `0J` / `1J` / `2J` / `3J`（清屏，不移动光标；线性行模型没有独立滚动缓冲，
///   因此 `2J` 与 `3J` 等效，清除所有现有行内容并重建到光标行）；
/// - SGR 颜色/加粗（30–37 / 90–97 / 1 / 22 / 0 / 39）。
///
/// **仍未支持**（诚实声明）：滚动区 `ESC[r]`、
/// 全屏程序的绝对重绘（`vim`/`top` 画面不能正确复现）、背景色与下划线样式。
pub fn parse_document(input: &str) -> Vec<TermLine> {
    let mut state = VtState::default();
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\u{1b}' => match chars.peek() {
                Some('[') => {
                    chars.next();
                    let mut body = String::new();
                    let mut final_byte = None;
                    for next in chars.by_ref() {
                        let code = u32::from(next);
                        if (0x40..=0x7e).contains(&code) {
                            final_byte = Some(next);
                            break;
                        }
                        body.push(next);
                    }
                    if let Some(final_byte) = final_byte {
                        state.csi(&body, final_byte);
                    }
                }
                Some(']') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if next == '\u{7}' {
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            },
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

/// 渲染窗口：只取最后 [`TERMINAL_RENDER_MAX_LINES`] 行再解析（避免每帧全量解析）。
pub fn render_lines(buffer: &str) -> Vec<Vec<TermSpan>> {
    let lines: Vec<&str> = buffer.lines().collect();
    let start = lines.len().saturating_sub(TERMINAL_RENDER_MAX_LINES);
    let slice = lines[start..].join("\n");
    let document = parse_document(&slice);
    document
        .iter()
        .map(|line| {
            let mut spans: Vec<TermSpan> = Vec::new();
            for cell in &line.cells {
                match spans.last_mut() {
                    Some(last) if last.color == cell.color && last.bold == cell.bold => {
                        last.text.push(cell.ch);
                    }
                    _ => spans.push(TermSpan {
                        text: cell.ch.to_string(),
                        color: cell.color,
                        bold: cell.bold,
                    }),
                }
            }
            if let Some(last) = spans.last_mut() {
                last.text = last.text.trim_end().to_owned();
                if last.text.is_empty() {
                    spans.pop();
                }
            }
            spans
        })
        .collect()
}

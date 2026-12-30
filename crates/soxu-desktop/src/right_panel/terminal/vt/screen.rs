//! 有界屏幕状态机：普通/备用屏、DECSTBM 滚动区与光标编辑。

use super::sgr::{self, Style};
use super::{TermCell, TermLine, VT_MAX_COLUMNS, VT_MAX_ROWS};

/// 整屏单元总预算：即使恶意输入反复 `1K` 填充，也不得把内存撑爆。
const VT_MAX_TOTAL_CELLS: usize = 1_000_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ScreenState {
    lines: Vec<TermLine>,
    cells: usize,
    row: usize,
    col: usize,
    style: Style,
    scroll: Option<(usize, usize)>,
}

impl ScreenState {
    fn styled_cell(&self, ch: char) -> TermCell {
        TermCell {
            ch,
            color: self.style.color,
            bg: self.style.bg,
            bold: self.style.bold,
            dim: self.style.dim,
            italic: self.style.italic,
            underline: self.style.underline,
            inverse: self.style.inverse,
            strikethrough: self.style.strikethrough,
        }
    }

    fn ensure_line(&mut self, row: usize) {
        let target = row.min(VT_MAX_ROWS.saturating_sub(1));
        while self.lines.len() <= target && self.lines.len() < VT_MAX_ROWS {
            self.lines.push(TermLine::default());
        }
    }

    fn add_cells(&mut self, extra: usize) -> bool {
        if self.cells.saturating_add(extra) > VT_MAX_TOTAL_CELLS {
            return false;
        }
        self.cells = self.cells.saturating_add(extra);
        true
    }

    fn remove_line_cells(&mut self, index: usize) {
        if let Some(line) = self.lines.get(index) {
            self.cells = self.cells.saturating_sub(line.cells.len());
        }
    }

    fn write_char(&mut self, ch: char) {
        if self.col >= VT_MAX_COLUMNS {
            return;
        }
        let row = self.row.min(VT_MAX_ROWS.saturating_sub(1));
        self.ensure_line(row);
        if row >= self.lines.len() {
            return;
        }
        let cell = self.styled_cell(ch);
        if self.col < self.lines[row].cells.len() {
            self.lines[row].cells[self.col] = cell;
        } else {
            let gap = self.col.saturating_sub(self.lines[row].cells.len());
            let extra = gap.saturating_add(1);
            if !self.add_cells(extra) {
                return;
            }
            let line = &mut self.lines[row];
            line.cells.resize(self.col, TermCell { ch: ' ', ..cell });
            line.cells.push(cell);
        }
        self.col += 1;
    }

    fn carriage_return(&mut self) {
        self.col = 0;
    }

    fn line_feed(&mut self) {
        self.col = 0;
        self.index();
    }

    fn index(&mut self) {
        if let Some((top, bottom)) = self.scroll
            && self.row == bottom
            && self.row >= top
        {
            self.scroll_up_in_region(top, bottom, 1);
            return;
        }
        let last = VT_MAX_ROWS.saturating_sub(1);
        if self.row < last {
            self.row += 1;
            self.ensure_line(self.row);
        } else if self.lines.len() >= VT_MAX_ROWS {
            self.remove_line_cells(0);
            self.lines.remove(0);
            self.lines.push(TermLine::default());
            self.row = last;
        }
    }

    fn reverse_index(&mut self) {
        if let Some((top, bottom)) = self.scroll
            && self.row == top
        {
            self.ensure_line(bottom);
            if bottom < self.lines.len() {
                self.remove_line_cells(bottom);
                self.lines.remove(bottom);
                self.lines.insert(top, TermLine::default());
            }
            return;
        }
        self.row = self.row.saturating_sub(1);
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
        self.ensure_line(self.row);
        match mode {
            0 => {
                if let Some(line) = self.lines.get_mut(self.row) {
                    let removed = line.cells.len().saturating_sub(self.col);
                    line.cells.truncate(self.col);
                    self.cells = self.cells.saturating_sub(removed);
                }
            }
            1 => self.erase_to_line_start(true),
            2 => {
                self.remove_line_cells(self.row);
                if let Some(line) = self.lines.get_mut(self.row) {
                    line.cells.clear();
                }
            }
            _ => {}
        }
    }

    fn erase_to_line_start(&mut self, fill_empty_columns: bool) {
        let blank = self.styled_cell(' ');
        let end = self.col.min(VT_MAX_COLUMNS.saturating_sub(1)) + 1;
        if fill_empty_columns && end > self.lines[self.row].cells.len() {
            let extra = end.saturating_sub(self.lines[self.row].cells.len());
            if self.add_cells(extra) {
                self.lines[self.row].cells.resize(end, blank);
            }
        }
        let existing_end = end.min(self.lines[self.row].cells.len());
        self.lines[self.row].cells[..existing_end].fill(blank);
    }

    fn clear_all(&mut self) {
        self.lines.clear();
        self.cells = 0;
        self.ensure_line(self.row);
    }

    fn erase_in_display(&mut self, mode: u32) {
        self.ensure_line(self.row);
        match mode {
            0 => {
                self.erase_in_line(0);
                let dropped: usize = self
                    .lines
                    .drain(self.row + 1..)
                    .map(|line| line.cells.len())
                    .sum();
                self.cells = self.cells.saturating_sub(dropped);
            }
            1 => {
                for index in 0..self.row.min(self.lines.len()) {
                    self.remove_line_cells(index);
                    self.lines[index].cells.clear();
                }
                self.erase_to_line_start(false);
            }
            2 | 3 => self.clear_all(),
            _ => {}
        }
    }

    fn scroll_up_in_region(&mut self, top: usize, bottom: usize, count: usize) {
        self.ensure_line(bottom);
        if bottom >= self.lines.len() || top > bottom {
            return;
        }
        for _ in 0..count.max(1) {
            self.remove_line_cells(top);
            self.lines.remove(top);
            self.lines.insert(bottom, TermLine::default());
        }
    }

    fn set_scroll_region(&mut self, params: &str) {
        if params.is_empty() {
            self.scroll = None;
            return;
        }
        let mut values = Vec::new();
        for part in params.split(';') {
            if part.is_empty() {
                values.push(None);
                continue;
            }
            if !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return;
            }
            let Ok(value) = part.parse::<usize>() else {
                return;
            };
            values.push(Some(value));
        }
        if values.len() > 2 {
            return;
        }
        let top = values.first().copied().flatten().unwrap_or(1);
        let Some(bottom) = values.get(1).copied().flatten() else {
            // `ESC[r` 与只省略底边的形式回到全屏滚动。
            self.scroll = None;
            return;
        };
        if top >= 1 && bottom > top {
            let top = (top - 1).min(VT_MAX_ROWS.saturating_sub(1));
            let bottom = (bottom - 1).min(VT_MAX_ROWS.saturating_sub(1));
            if top < bottom {
                self.scroll = Some((top, bottom));
            }
        }
    }
}

/// 终端解析状态：主屏与备用屏各自独立保存，切换时主屏内容与光标无损保留。
#[derive(Default)]
pub(super) struct VtState {
    main: ScreenState,
    alt: ScreenState,
    in_alt: bool,
}

impl VtState {
    fn screen(&self) -> &ScreenState {
        if self.in_alt { &self.alt } else { &self.main }
    }

    fn screen_mut(&mut self) -> &mut ScreenState {
        if self.in_alt {
            &mut self.alt
        } else {
            &mut self.main
        }
    }

    fn set_private_mode(&mut self, mode: u32, enabled: bool) {
        match mode {
            47 | 1047 | 1049 => {
                if enabled {
                    if !self.in_alt {
                        if mode == 1047 || mode == 1049 {
                            self.alt = ScreenState::default();
                        }
                        self.in_alt = true;
                    }
                } else if self.in_alt {
                    self.in_alt = false;
                    if mode == 1047 || mode == 1049 {
                        self.alt = ScreenState::default();
                    }
                }
            }
            _ => {}
        }
    }

    fn csi(&mut self, body: &str, final_byte: char, visible: bool) {
        if let Some(private) = body.strip_prefix('?') {
            if matches!(final_byte, 'h' | 'l') {
                let enabled = final_byte == 'h';
                for part in private.split(';') {
                    if part.is_empty() {
                        continue;
                    }
                    if let Ok(mode) = part.parse::<u32>() {
                        self.set_private_mode(mode, enabled);
                    }
                }
            }
            return;
        }
        if final_byte == 'm' {
            let valid = sgr::apply(body, &mut self.screen_mut().style);
            if valid && visible {
                let row = self.screen().row;
                self.screen_mut().ensure_line(row);
            }
            return;
        }
        if !visible {
            return;
        }
        if final_byte == 'r' {
            let row = self.screen().row;
            self.screen_mut().ensure_line(row);
            self.screen_mut().set_scroll_region(body);
            return;
        }
        let Some(numbers) = parse_csi_numbers(body) else {
            return;
        };
        let get = |index: usize, default: u32| -> u32 {
            numbers
                .get(index)
                .copied()
                .filter(|value| *value > 0)
                .unwrap_or(default)
        };
        let screen = self.screen_mut();
        screen.ensure_line(screen.row);
        let max_row = VT_MAX_ROWS.saturating_sub(1);
        match final_byte {
            'K' => screen.erase_in_line(numbers.first().copied().unwrap_or(0)),
            'J' if !body.contains(';') => {
                screen.erase_in_display(numbers.first().copied().unwrap_or(0));
            }
            'G' => {
                let target = get(0, 1);
                screen.col = usize::try_from(target.saturating_sub(1))
                    .unwrap_or(usize::MAX)
                    .min(VT_MAX_COLUMNS);
            }
            'H' | 'f' => {
                let target_row = usize::try_from(get(0, 1).saturating_sub(1))
                    .unwrap_or(0)
                    .min(max_row);
                let target_col = usize::try_from(get(1, 1).saturating_sub(1))
                    .unwrap_or(0)
                    .min(VT_MAX_COLUMNS);
                screen.row = target_row;
                screen.ensure_line(target_row);
                screen.col = target_col;
            }
            'A' => {
                let count = usize::try_from(get(0, 1)).unwrap_or(1);
                screen.row = screen.row.saturating_sub(count);
                screen.ensure_line(screen.row);
            }
            'B' => {
                let count = usize::try_from(get(0, 1)).unwrap_or(1);
                screen.row = screen.row.saturating_add(count).min(max_row);
                screen.ensure_line(screen.row);
            }
            'C' => {
                let count = usize::try_from(get(0, 1)).unwrap_or(1);
                screen.col = screen.col.saturating_add(count).min(VT_MAX_COLUMNS);
            }
            'D' => {
                let count = usize::try_from(get(0, 1)).unwrap_or(1);
                screen.col = screen.col.saturating_sub(count);
            }
            'd' => {
                let target = usize::try_from(get(0, 1).saturating_sub(1))
                    .unwrap_or(0)
                    .min(max_row);
                screen.row = target;
                screen.ensure_line(target);
            }
            _ => {}
        }
    }
}

fn parse_csi_numbers(params: &str) -> Option<Vec<u32>> {
    if params.is_empty() {
        return Some(Vec::new());
    }
    let mut numbers = Vec::new();
    for part in params.split(';') {
        if part.is_empty() {
            continue;
        }
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        numbers.push(part.parse::<u32>().ok()?);
    }
    Some(numbers)
}

fn parse_csi(
    state: &mut VtState,
    chars: &mut std::iter::Peekable<impl Iterator<Item = (bool, char)>>,
    pending: &mut Option<(bool, char)>,
    visible: bool,
) {
    const MAX_CSI_FIELDS: usize = 256;
    let mut body: Vec<char> = Vec::new();
    let mut overflowed = false;
    let mut final_byte = None;
    while let Some((_, next)) = chars.next() {
        if next == '\u{1b}' {
            // 中止当前畸形 CSI，把新 ESC 留给主循环重新同步（可开始新 CSI/OSC）。
            *pending = Some((visible, next));
            return;
        }
        let code = u32::from(next);
        if (0x40..=0x7e).contains(&code) {
            final_byte = Some(next);
            break;
        }
        if body.len() >= MAX_CSI_FIELDS {
            overflowed = true;
            continue;
        }
        if !next.is_ascii_digit()
            && code != u32::from(';')
            && code != u32::from(':')
            && code != u32::from('?')
        {
            overflowed = true;
            continue;
        }
        body.push(next);
    }
    if overflowed {
        return;
    }
    if let Some(final_byte) = final_byte {
        let body: String = body.into_iter().collect();
        state.csi(&body, final_byte, visible);
    }
}

/// 解析整段流并返回当前活动屏幕的最近渲染窗口。
/// `visible == false` 的历史前缀只推进 SGR/OSC 状态，不物化文本与光标控制。
pub(super) fn parse_rows(input: impl Iterator<Item = (bool, char)>) -> Vec<TermLine> {
    let mut state = VtState::default();
    let mut chars = input.peekable();
    let mut pending: Option<(bool, char)> = None;
    loop {
        let (visible, ch) = match pending.take() {
            Some(item) => item,
            None => match chars.next() {
                Some(item) => item,
                None => break,
            },
        };
        if ch == '\u{1b}' {
            match chars.peek().map(|(_, next)| *next) {
                Some('[') => {
                    chars.next();
                    parse_csi(&mut state, &mut chars, &mut pending, visible);
                }
                Some(']') => {
                    chars.next();
                    let mut previous_was_escape = false;
                    for (_, next) in chars.by_ref() {
                        if next == '\u{7}' || (previous_was_escape && next == '\\') {
                            break;
                        }
                        previous_was_escape = next == '\u{1b}';
                    }
                }
                Some('D') if visible => {
                    chars.next();
                    state.screen_mut().index();
                }
                Some('M') if visible => {
                    chars.next();
                    state.screen_mut().reverse_index();
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
        } else if !visible {
            continue;
        } else if ch == '\r' {
            state.screen_mut().carriage_return();
        } else if ch == '\n' {
            state.screen_mut().line_feed();
        } else if ch == '\u{8}' || ch == '\u{7f}' {
            state.screen_mut().backspace();
        } else if ch == '\t' {
            state.screen_mut().tab();
        } else if !ch.is_control() {
            state.screen_mut().write_char(ch);
        }
    }
    let active = if state.in_alt {
        &state.alt
    } else {
        &state.main
    };
    window_rows(active)
}

fn window_rows(screen: &ScreenState) -> Vec<TermLine> {
    let start = screen
        .lines
        .len()
        .saturating_sub(super::TERMINAL_RENDER_MAX_LINES);
    screen.lines[start..].to_vec()
}

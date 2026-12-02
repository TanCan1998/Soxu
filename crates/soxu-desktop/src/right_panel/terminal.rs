//! `Terminal` 页签（Soxu #308）：**单窗格**受控 PTY 的最小闭环。
//!
//! 设计边界：
//! - **单窗格**：不做分屏、不画死按钮；分屏留给后续 Issue（见 `docs/dev/desktop-inspector-2026-12-02.md`）；
//! - **追加而非重建**：输出按序号追加到本地缓冲，渲染只读缓冲，不在每帧重建历史；
//! - **不凭空补历史**：重连只按会话快照恢复「状态/尺寸/退出信息」，
//!   协议没有输出回放通道，因此本地缓冲与重连后的新输出之间插一条明确分界线；
//! - **会话隔离**：每个会话各持一份 `PtySessionView`（含缓冲），切走保留、切回复原；
//! - **诚实**：序号缺口、缓冲截断、进程退出、主动关闭、权限不足都可见，绝不静默。

use std::collections::BTreeMap;

use soxu_protocol::{
    PtyCloseReason, PtyEvent, PtyExitStatus, PtyOutputChunk, PtySessionSnapshot, PtySize,
};

/// 单会话本地缓冲上限（超出后从头部丢弃，并标记「已截断」）。
pub const TERMINAL_BUFFER_MAX_BYTES: usize = 256 * 1024;

/// 单帧最多渲染的历史行数（防止超长缓冲拖垮渲染帧）。
pub const TERMINAL_RENDER_MAX_LINES: usize = 2_000;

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
/// 支持范围（与 [`parse_document`] 注释一致）：SGR 颜色、`\r`、`\b`/DEL、
/// `ESC[K`/`1K`/`2K`、`ESC[<n>G`、`ESC[<n>;<m>H`/`f`、`ESC[<n>A`/`B`/`C`/`D`。
/// 未知 CSI（含私有 `?` 序列、滚动区、清屏等）只被消费，**不吞同批普通文本**。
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
            // 清屏（`J`）、滚动区（`r`）、制表等：只消费序列，不破坏行内容。
            _ => {}
        }
    }
}

/// 把输出文本解析成「行 → 单元」结构。
///
/// **VT 子集范围**（够用即止，不做完整模拟器）：
/// - 行模型：按列覆写 + 光标推进（这是 PSReadLine 逐键重绘能正确显示的关键）；
/// - `\r` 回列首、`\n` 换行、`\b`/DEL 回退一列；
/// - `ESC[K` / `1K` / `2K`（擦行）、`ESC[<n>G`（定列）、`ESC[<n>;<m>H`/`f`（定位）、
///   `ESC[<n>A`/`B`/`C`/`D`（上下左右移）、`ESC[<n>d`（定行）；
/// - SGR 颜色/加粗（30–37 / 90–97 / 1 / 22 / 0 / 39）。
///
/// **仍未支持**（诚实声明）：清屏 `ESC[J` 只消费不清屏、滚动区 `ESC[r`、制表位、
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

/// 追加结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppendOutcome {
    /// 正常追加。
    Appended,
    /// 重复序号（已收到过），忽略。
    Duplicate,
    /// 序号跳变：已插入缺口标记。
    Gap,
}

/// 单会话本地缓冲：追加、去重、缺口标记与截断。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalBuffer {
    text: String,
    /// 因超限从头部丢弃的字节数。
    pub dropped_bytes: u64,
    /// 已接收的最大序号。
    pub last_sequence: Option<u64>,
    /// 是否发生过序号缺口。
    pub gap: bool,
    /// 是否发生过截断。
    pub truncated: bool,
}

impl TerminalBuffer {
    /// 当前缓冲文本（只读，渲染用）。
    pub fn text(&self) -> &str {
        &self.text
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// 字节数。
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// 追加一片输出。
    pub fn append(&mut self, sequence: u64, data: &str) -> AppendOutcome {
        let outcome = match self.last_sequence {
            Some(previous) if sequence <= previous => return AppendOutcome::Duplicate,
            Some(previous) if sequence != previous + 1 => {
                let missing = sequence.saturating_sub(previous + 1);
                self.gap = true;
                self.text.push_str(&format!(
                    "\n[输出缺口：缺少 {missing} 片输出，已无法补齐]\n"
                ));
                AppendOutcome::Gap
            }
            _ => AppendOutcome::Appended,
        };
        self.last_sequence = Some(sequence);
        self.text.push_str(data);
        self.trim_to_budget();
        outcome
    }

    /// 超出预算时从头部丢弃，保持字符边界。
    fn trim_to_budget(&mut self) {
        if self.text.len() <= TERMINAL_BUFFER_MAX_BYTES {
            return;
        }
        let overflow = self.text.len() - TERMINAL_BUFFER_MAX_BYTES;
        let mut split = overflow;
        while split < self.text.len() && !self.text.is_char_boundary(split) {
            split += 1;
        }
        self.text.drain(..split);
        self.dropped_bytes = self
            .dropped_bytes
            .saturating_add(u64::try_from(split).unwrap_or(u64::MAX));
        self.truncated = true;
    }

    /// 本地清屏（不动服务端会话）。
    pub fn clear(&mut self) {
        self.text.clear();
    }
}

/// PTY 会话状态（单窗格）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PtyState {
    /// 尚未打开。
    #[default]
    Idle,
    /// 正在打开。
    Opening,
    /// 运行中。
    Running,
    /// 进程已退出（会话可能仍在，缓冲保留）。
    Exited {
        /// 退出码（正常退出）。
        exit_code: Option<i32>,
        /// 终止信号（被信号杀死）。
        exit_signal: Option<i32>,
    },
    /// 已关闭（主动或服务端原因）。
    Closed {
        /// 关闭原因文案。
        reason: String,
    },
    /// 打开/写入失败。
    Failed {
        /// 脱敏错误摘要。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// 能力位未协商。
    Unavailable {
        /// 降级原因。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// 权限不足。
    Denied {
        /// 拒绝原因。
        summary: String,
        /// 需要的权限。
        remediation: String,
    },
}

impl PtyState {
    /// 是否可写入。
    pub fn accepts_input(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// 是否需要重新连接（终态/失败）。
    pub fn needs_reconnect(&self) -> bool {
        matches!(
            self,
            Self::Idle | Self::Exited { .. } | Self::Closed { .. } | Self::Failed { .. }
        )
    }

    /// 状态中文标签。
    pub fn label(&self) -> &'static str {
        match self {
            Self::Idle => "未连接",
            Self::Opening => "正在打开",
            Self::Running => "运行中",
            Self::Exited { .. } => "进程已退出",
            Self::Closed { .. } => "会话已关闭",
            Self::Failed { .. } => "连接失败",
            Self::Unavailable { .. } => "能力未开启",
            Self::Denied { .. } => "权限不足",
        }
    }

    /// 错误体（失败/降级/拒绝/关闭）。
    pub fn message(&self) -> Option<(&str, Option<&str>)> {
        match self {
            Self::Failed {
                summary,
                remediation,
            }
            | Self::Unavailable {
                summary,
                remediation,
            }
            | Self::Denied {
                summary,
                remediation,
            } => Some((summary.as_str(), Some(remediation.as_str()))),
            Self::Closed { reason } => {
                Some((reason.as_str(), Some("点「重连」可重新打开一个终端会话")))
            }
            Self::Exited { .. } => Some((
                "进程已退出，会话不再接受输入",
                Some("点「重连」打开新的终端会话；退出前的输出仍保留在本地缓冲"),
            )),
            Self::Idle | Self::Opening | Self::Running => None,
        }
    }
}

/// 单个会话的终端视图（缓冲 + 状态 + 尺寸）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PtySessionView {
    /// 服务端签发的 PTY 会话 ID（打开成功后才有）。
    pub pty_id: Option<String>,
    /// 会话状态。
    pub state: PtyState,
    /// 本地输出缓冲。
    pub buffer: TerminalBuffer,
    /// 列数。
    pub columns: u16,
    /// 行数。
    pub rows: u16,
    /// 需要贴在缓冲上方的说明（重连分界、清屏提示等）。
    pub notice: Option<String>,
    /// 最近一次已下发（或已在途）的栅格尺寸：同尺寸不重复发 `ResizePty`。
    pub last_sent_size: Option<(u16, u16)>,
    /// 在途 `ResizePty` 的 `request_id`（陈旧响应丢弃）。
    pub resize_token: Option<String>,
    /// 尺寸调整的软错误：只提示，不改变会话可用性。
    pub resize_notice: Option<String>,
}

impl Default for PtySessionView {
    fn default() -> Self {
        Self {
            pty_id: None,
            state: PtyState::Idle,
            buffer: TerminalBuffer::default(),
            columns: 80,
            rows: 24,
            notice: None,
            last_sent_size: None,
            resize_token: None,
            resize_notice: None,
        }
    }
}

impl PtySessionView {
    /// 是否处于可交互态。
    pub fn is_running(&self) -> bool {
        self.state == PtyState::Running
    }

    /// 「重连」前的说明：不声称能回放服务端历史。
    pub const RECONNECT_NOTICE: &'static str =
        "已重新打开终端会话；断开前的输出只存在于本地缓冲，服务端不提供历史回放。";
}

/// 终端页签：按会话隔离的多个单窗格视图。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalState {
    sessions: BTreeMap<String, PtySessionView>,
    active: Option<String>,
}

impl TerminalState {
    /// 切换到某个会话的终端视图（不存在则创建）。
    pub fn activate(&mut self, session_id: &str) -> bool {
        let created = !self.sessions.contains_key(session_id);
        if created {
            self.sessions
                .insert(session_id.to_owned(), PtySessionView::default());
        }
        self.active = Some(session_id.to_owned());
        created
    }

    /// 当前活动会话键。
    pub fn active_key(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// 当前活动视图。
    pub fn active(&self) -> Option<&PtySessionView> {
        self.active.as_ref().and_then(|key| self.sessions.get(key))
    }

    /// 当前活动视图（可变）。
    pub fn active_mut(&mut self) -> Option<&mut PtySessionView> {
        let key = self.active.clone()?;
        self.sessions.get_mut(&key)
    }

    /// 指定会话视图。
    pub fn view(&self, session_id: &str) -> Option<&PtySessionView> {
        self.sessions.get(session_id)
    }

    /// 指定会话视图（可变）。
    pub fn view_mut(&mut self, session_id: &str) -> Option<&mut PtySessionView> {
        self.sessions.get_mut(session_id)
    }

    /// 当前会话是否可写。
    pub fn accepts_input(&self) -> bool {
        self.active().is_some_and(|view| view.state.accepts_input())
    }

    /// 当前 PTY ID。
    pub fn active_pty_id(&self) -> Option<String> {
        self.active().and_then(|view| view.pty_id.clone())
    }

    /// 登记一次打开请求。
    pub fn begin_open(&mut self, session_id: &str) {
        self.activate(session_id);
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.state = PtyState::Opening;
            view.notice = None;
        }
    }

    /// 打开成功：绑定 PTY ID 与尺寸。
    pub fn apply_opened(&mut self, session_id: &str, snapshot: &PtySessionSnapshot) -> bool {
        let Some(view) = self.sessions.get_mut(session_id) else {
            return false;
        };
        view.pty_id = Some(snapshot.pty_id.as_str().to_owned());
        view.state = match snapshot.state {
            soxu_protocol::PtySessionState::Starting => PtyState::Opening,
            soxu_protocol::PtySessionState::Running => PtyState::Running,
            soxu_protocol::PtySessionState::Exited => exit_state(snapshot.exit),
            soxu_protocol::PtySessionState::Closed => PtyState::Closed {
                reason: "服务端已关闭该会话".to_owned(),
            },
            soxu_protocol::PtySessionState::Failed => PtyState::Failed {
                summary: "服务端报告终端会话失败".to_owned(),
                remediation: "点「重连」重新打开；若持续失败请查看守护进程日志".to_owned(),
            },
        };
        view.columns = snapshot.size.columns;
        view.rows = snapshot.size.rows;
        true
    }

    /// 应用一片输出（按 `pty_id` 定位会话，绝不串台）。
    pub fn apply_output(&mut self, chunk: &PtyOutputChunk) -> Option<AppendOutcome> {
        let target = self
            .sessions
            .values_mut()
            .find(|view| view.pty_id.as_deref() == Some(chunk.pty_id.as_str()))?;
        Some(target.buffer.append(chunk.sequence, chunk.data.as_str()))
    }

    /// 应用一次 PTY 事件。
    pub fn apply_event(&mut self, event: &PtyEvent) {
        match event {
            PtyEvent::Output(chunk) => {
                self.apply_output(chunk);
            }
            PtyEvent::Resized(snapshot) => {
                if let Some(view) = self
                    .sessions
                    .values_mut()
                    .find(|view| view.pty_id.as_deref() == Some(snapshot.pty_id.as_str()))
                {
                    view.columns = snapshot.size.columns;
                    view.rows = snapshot.size.rows;
                }
            }
            PtyEvent::Exited {
                pty_id,
                exit,
                last_sequence,
            } => {
                if let Some(view) = self
                    .sessions
                    .values_mut()
                    .find(|view| view.pty_id.as_deref() == Some(pty_id.as_str()))
                {
                    view.state = exit_state(Some(*exit));
                    view.notice = Some(match view.buffer.last_sequence {
                        Some(seen) if *last_sequence > seen => format!(
                            "进程退出前最后一片序号为 {last_sequence}，本地只收到 {seen}：中间输出已缺失"
                        ),
                        _ => "进程已退出；本地缓冲保留退出前的输出".to_owned(),
                    });
                }
            }
            PtyEvent::Closed(snapshot) => {
                if let Some(view) = self
                    .sessions
                    .values_mut()
                    .find(|view| view.pty_id.as_deref() == Some(snapshot.pty_id.as_str()))
                {
                    view.state = PtyState::Closed {
                        reason: "会话已关闭".to_owned(),
                    };
                    view.notice = Some("会话已关闭；缓冲内容仅为本地的历史输出".to_owned());
                }
            }
        }
    }

    /// 打开/写入失败（按会话键定位）。
    pub fn fail(&mut self, session_id: &str, state: PtyState) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.state = state;
        }
    }

    /// 重置尺寸去抖（重连后新会话需要重新下发一次尺寸）。
    pub fn reset_size_debounce(&mut self, session_id: &str) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.last_sent_size = None;
        }
    }

    /// 重连：保留本地缓冲，插入分界线，回到 `Opening`。
    pub fn begin_reconnect(&mut self, session_id: &str) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.state = PtyState::Opening;
            view.pty_id = None;
            view.notice = Some(PtySessionView::RECONNECT_NOTICE.to_owned());
            // 序号从头开始：新会话的序号与旧会话无关。
            view.buffer.last_sequence = None;
            view.last_sent_size = None;
            view.resize_token = None;
            view.resize_notice = None;
        }
    }

    /// 主动关闭登记。
    pub fn begin_close(&mut self, session_id: &str) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.state = PtyState::Closed {
                reason: "已按你的请求关闭".to_owned(),
            };
        }
    }

    /// 登记一次尺寸变化：同尺寸去抖，返回需要下发的新尺寸。
    pub fn begin_resize(
        &mut self,
        session_id: &str,
        columns: u16,
        rows: u16,
    ) -> Option<(u16, u16)> {
        let view = self.sessions.get_mut(session_id)?;
        // 死区：滚动条出现/消失会让测量宽度抖动 1 列左右，反复 resize 会让
        // ConPTY 重绘当前输入行（看起来像「重复输入」），因此小幅变化直接忽略。
        if let Some((last_columns, last_rows)) = view.last_sent_size {
            let column_delta = i32::from(columns).abs_diff(i32::from(last_columns));
            let row_delta = i32::from(rows).abs_diff(i32::from(last_rows));
            if column_delta <= 1 && row_delta <= 1 {
                return None;
            }
        }
        view.last_sent_size = Some((columns, rows));
        view.columns = columns;
        view.rows = rows;
        Some((columns, rows))
    }

    /// 登记在途 `ResizePty` 的 `request_id`（与 Diff 的三元组范式一致）。
    pub fn set_resize_token(&mut self, session_id: &str, request_id: String) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.resize_token = Some(request_id);
        }
    }

    /// 应用服务端返回的尺寸快照；`request_id` 不是当前在途请求时丢弃（返回 `false`）。
    pub fn apply_resized(
        &mut self,
        session_id: &str,
        request_id: &str,
        snapshot: &PtySessionSnapshot,
    ) -> bool {
        let Some(view) = self.sessions.get_mut(session_id) else {
            return false;
        };
        if view.resize_token.as_deref() != Some(request_id) {
            return false;
        }
        view.resize_token = None;
        view.resize_notice = None;
        view.columns = snapshot.size.columns;
        view.rows = snapshot.size.rows;
        true
    }

    /// 尺寸调整失败：**保持 Running 与可输入**，只记软错误并回滚去抖，
    /// 让下一次同尺寸测量仍能重试。
    pub fn fail_resize(&mut self, session_id: &str, request_id: Option<&str>) -> bool {
        let Some(view) = self.sessions.get_mut(session_id) else {
            return false;
        };
        if let Some(id) = request_id
            && view.resize_token.as_deref() != Some(id)
        {
            return false;
        }
        view.resize_token = None;
        view.last_sent_size = None;
        let message = "终端尺寸同步失败；输入仍可用，下一次布局变化会重试".to_owned();
        view.resize_notice = Some(message);
        true
    }

    /// 本地清屏（只清显示缓冲，不动服务端进程）。
    pub fn clear(&mut self, session_id: &str) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.buffer.clear();
            view.notice = Some("已清屏（仅清空本地显示缓冲，进程仍在运行）".to_owned());
        }
    }

    /// 复制用文本（当前会话完整本地缓冲）。
    pub fn copy_text(&self, session_id: &str) -> Option<String> {
        self.sessions
            .get(session_id)
            .map(|view| view.buffer.text().to_owned())
    }

    /// 会话键列表（诊断与测试）。
    pub fn session_keys(&self) -> Vec<&str> {
        self.sessions.keys().map(String::as_str).collect()
    }
}

fn exit_state(exit: Option<PtyExitStatus>) -> PtyState {
    match exit {
        Some(status) => PtyState::Exited {
            exit_code: status.exit_code,
            exit_signal: status.exit_signal,
        },
        None => PtyState::Exited {
            exit_code: None,
            exit_signal: None,
        },
    }
}

/// 关闭原因文案。
pub fn close_reason_label(reason: PtyCloseReason) -> &'static str {
    match reason {
        PtyCloseReason::ClientRequest => "客户端请求关闭",
        PtyCloseReason::IdleTimeout => "空闲超时关闭",
        PtyCloseReason::ServerShutdown => "守护进程关闭",
        PtyCloseReason::Error => "错误导致关闭",
    }
}

/// 终端输入按键序列（Windows `Ctrl+C` = SIGINT）。
pub mod keys {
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
}

/// 供渲染使用的尺寸（列 × 行）。
pub fn size_of(columns: u16, rows: u16) -> Option<PtySize> {
    PtySize::new(columns, rows).ok()
}

/// 等宽字形宽度与代码字号的比例（几何近似，仅用于把像素换算成列数）。
pub const CHAR_WIDTH_RATIO: f32 = 0.6;

/// 行高与代码字号的比例。
pub const LINE_HEIGHT_RATIO: f32 = 1.35;

/// 按终端渲染区的像素尺寸换算「列 × 行」，并夹紧到协议上限。
///
/// 372px 宽的抽屉内终端不会被算成 80×24：列数严格由实际宽度推导
/// （例如 372px / (12.5×0.6) ≈ 49 列），避免服务端按错误的换行宽度渲染。
pub fn size_for_area(width_px: f32, height_px: f32) -> (u16, u16) {
    let font = crate::tokens::typography::TEXT_CODE_PX.max(1.0);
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

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use soxu_protocol::{PtyInputData, PtyOutputData, PtySessionId, PtySessionState};

    fn pty(id: &str) -> PtySessionId {
        PtySessionId::try_from(id.to_owned()).expect("合法 PTY ID")
    }

    fn chunk(id: &str, sequence: u64, data: &str) -> PtyOutputChunk {
        PtyOutputChunk {
            pty_id: pty(id),
            sequence,
            data: PtyOutputData::try_from(data.to_owned()).expect("合法输出"),
            end_of_stream: false,
        }
    }

    fn snapshot(id: &str, state: PtySessionState) -> PtySessionSnapshot {
        PtySessionSnapshot {
            pty_id: pty(id),
            workspace_id: "w1".to_owned(),
            size: PtySize::new(120, 40).expect("合法尺寸"),
            state,
            exit: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    /// SGR 颜色被保留；OSC 标题与清屏序列只消费，不影响同批普通文本。
    #[test]
    fn parse_keeps_sgr_and_drops_other_escapes() {
        let document =
            parse_document("\u{1b}[32mgreen\u{1b}[0m plain\r\n\u{1b}[2J\u{1b}]0;title\u{7}tail");
        // 文本是 `green plain` + CRLF + 清屏序列 + tail：
        // 首行保留 "green plain"；`ESC[2J` 只消费不清屏，tail 落在第二行。
        assert_eq!(document.len(), 2, "换行必须产生两行：{document:?}");
        assert_eq!(document[0].text(), "green plain");
        assert_eq!(document[1].text(), "tail");
        assert_eq!(document[0].cells[0].color, TermColor::Green);
    }

    /// 亮色与加粗都能映射；背景色不制造假样式。
    #[test]
    fn parse_maps_bright_and_bold() {
        let document = parse_document("\u{1b}[1;91mX\u{1b}[44mY\u{1b}[22mZ");
        let cells = &document[0].cells;
        assert_eq!(cells[0].color, TermColor::BrightRed);
        assert!(cells[0].bold);
        assert_eq!(cells[1].ch, 'Y');
        assert!(!cells[2].bold, "22 必须关掉加粗");
    }

    /// 核心回归：PSReadLine 的逐键重绘（`\r` + `ESC[K` + 重写整行）不得累积重复。
    #[test]
    fn type_does_not_duplicate_on_repaint() {
        let typed = "dir";
        let mut stream = String::new();
        for index in 1..=typed.len() {
            stream.push_str("\r\u{1b}[K");
            stream.push_str(&typed[..index]);
        }
        let document = parse_document(&stream);
        assert_eq!(document.len(), 1, "同一行的重绘不得产生多行");
        assert_eq!(document[0].text(), "dir", "必须是一份 dir，而不是 ddidir");
    }

    /// `\r` 回到行首后覆写，而不是追加。
    #[test]
    fn carriage_return_overwrites_line() {
        let document = parse_document("abc\rx");
        assert_eq!(document[0].text(), "xbc");
    }

    /// 退格把光标左移一列，后续字符覆写该列。
    #[test]
    fn backspace_moves_cursor() {
        let document = parse_document("ab\u{8}c");
        assert_eq!(document[0].text(), "ac");
        let document = parse_document("ab\u{7f}c");
        assert_eq!(document[0].text(), "ac");
    }

    /// `ESC[K` 擦光标到行尾；`ESC[2K` 清整行。
    #[test]
    fn erase_to_end_of_line() {
        let document = parse_document("abcdef\u{1b}[3G\u{1b}[K");
        assert_eq!(document[0].text(), "ab", "定位到第 3 列后擦到行尾");
        let document = parse_document("abcdef\u{1b}[2K");
        assert_eq!(document[0].text(), "", "2K 清整行");
    }

    /// 光标定位越界必须夹紧，不 panic、不撑爆内存。
    #[test]
    fn cursor_goto_clamps() {
        let document = parse_document("\u{1b}[99;99Hx");
        // `ESC[99;99H` 的行号是 99（1-based）→ 下标 98，共 99 行。
        assert_eq!(document.len(), 99, "行号按 1-based 换算补齐");
        assert_eq!(document[98].text().trim(), "x");
        let document = parse_document("\u{1b}[99Gx");
        assert_eq!(document[0].text().trim(), "x");
    }

    #[test]
    fn buffer_dedupes_and_marks_gaps() {
        let mut buffer = TerminalBuffer::default();
        assert_eq!(buffer.append(0, "a"), AppendOutcome::Appended);
        assert_eq!(buffer.append(0, "a"), AppendOutcome::Duplicate);
        assert_eq!(buffer.append(2, "c"), AppendOutcome::Gap);
        assert!(buffer.gap);
        assert!(buffer.text().contains("输出缺口"));
        assert_eq!(buffer.last_sequence, Some(2));
        assert!(buffer.text().ends_with('c'));
    }

    /// 超限从头部丢弃并标记截断，且不切断多字节字符。
    #[test]
    fn buffer_truncates_from_head_on_char_boundary() {
        let mut buffer = TerminalBuffer::default();
        let payload = "终".repeat(TERMINAL_BUFFER_MAX_BYTES);
        buffer.append(0, &payload);
        assert!(buffer.truncated);
        assert!(buffer.len() <= TERMINAL_BUFFER_MAX_BYTES);
        assert!(buffer.dropped_bytes > 0);
        assert!(
            buffer.text().chars().all(|ch| ch == '终'),
            "截断必须落在字符边界"
        );
    }

    /// 会话隔离：两个会话的缓冲互不影响，切换只换视图。
    #[test]
    fn sessions_keep_their_own_buffers() {
        let mut terminal = TerminalState::default();
        terminal.activate("s1");
        terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
        terminal.apply_output(&chunk("p1", 0, "first"));

        terminal.activate("s2");
        terminal.apply_opened("s2", &snapshot("p2", PtySessionState::Running));
        terminal.apply_output(&chunk("p2", 0, "second"));

        assert_eq!(
            terminal.view("s1").map(|view| view.buffer.text()),
            Some("first")
        );
        assert_eq!(
            terminal.view("s2").map(|view| view.buffer.text()),
            Some("second")
        );

        terminal.activate("s1");
        assert_eq!(
            terminal.active().map(|view| view.buffer.text()),
            Some("first"),
            "切回必须恢复原会话缓冲"
        );
        assert_eq!(terminal.session_keys(), vec!["s1", "s2"]);
    }

    /// 退出事件落到终态，并带上缺口说明；之后不再接受输入。
    #[test]
    fn exit_event_is_visible_and_blocks_input() {
        let mut terminal = TerminalState::default();
        terminal.activate("s1");
        terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
        terminal.apply_output(&chunk("p1", 0, "out"));
        terminal.apply_event(&PtyEvent::Exited {
            pty_id: pty("p1"),
            exit: PtyExitStatus {
                exit_code: Some(0),
                exit_signal: None,
            },
            last_sequence: 3,
        });
        let view = terminal.active().expect("应有活动视图");
        assert_eq!(
            view.state,
            PtyState::Exited {
                exit_code: Some(0),
                exit_signal: None
            }
        );
        assert!(!terminal.accepts_input());
        assert!(
            view.notice
                .as_deref()
                .is_some_and(|text| text.contains("缺失")),
            "丢帧必须显式提示"
        );
        let (summary, remediation) = view.state.message().expect("终态必须给说明");
        assert!(!summary.is_empty());
        assert!(remediation.is_some_and(|text| text.contains("重连")));
    }

    /// 重连保留本地缓冲但不假装能回放服务端历史。
    #[test]
    fn reconnect_keeps_local_buffer_and_declares_boundary() {
        let mut terminal = TerminalState::default();
        terminal.activate("s1");
        terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
        terminal.apply_output(&chunk("p1", 0, "before"));

        terminal.begin_reconnect("s1");
        let view = terminal.active().expect("活动视图");
        assert_eq!(view.state, PtyState::Opening);
        assert_eq!(view.buffer.text(), "before", "本地缓冲必须保留");
        assert!(view.buffer.last_sequence.is_none(), "新会话序号从头开始");
        assert!(
            view.notice
                .as_deref()
                .is_some_and(|text| text.contains("不提供历史回放")),
            "必须声明无法回放"
        );
    }

    /// 清屏只清本地显示，并给出说明。
    #[test]
    fn clear_keeps_session_but_empties_display() {
        let mut terminal = TerminalState::default();
        terminal.activate("s1");
        terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
        terminal.apply_output(&chunk("p1", 0, "noise"));
        terminal.clear("s1");
        let view = terminal.active().expect("活动视图");
        assert!(view.buffer.is_empty());
        assert_eq!(view.state, PtyState::Running, "清屏不得关闭会话");
        assert!(
            view.notice
                .as_deref()
                .is_some_and(|text| text.contains("仅清空本地"))
        );
    }

    /// 像素 → 列×行：372px 抽屉宽度不会被算成 80 列，且夹紧在协议上限内。
    #[test]
    fn size_for_area_derives_columns_from_width() {
        let (columns, rows) = size_for_area(372.0, 480.0);
        assert!(columns < 80, "372px 不应被算成 80 列，实际 {columns}");
        assert!(columns >= 40, "也不应过度收缩，实际 {columns}");
        assert!(rows > 10 && rows <= soxu_protocol::pty::PTY_MAX_ROWS);

        let (wide, _) = size_for_area(20_000.0, 480.0);
        assert_eq!(wide, soxu_protocol::pty::PTY_MAX_COLUMNS, "超宽夹紧到上限");
        let (narrow, _) = size_for_area(0.0, 0.0);
        assert_eq!(narrow, 1, "零宽度必须夹紧到 1 列");
    }

    /// 陈旧 resize 响应被 `request_id` 丢弃；只有当前在途请求能改尺寸。
    #[test]
    fn stale_resize_response_is_dropped_by_request_token() {
        let mut terminal = TerminalState::default();
        terminal.activate("s1");
        terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));

        terminal.begin_resize("s1", 49, 30);
        terminal.set_resize_token("s1", "desktop-rpc-1".to_owned());
        let mut resized = snapshot("p1", PtySessionState::Running);
        resized.size = PtySize::new(60, 32).expect("合法尺寸");

        assert!(
            !terminal.apply_resized("s1", "desktop-rpc-0", &resized),
            "旧请求 ID 的响应必须丢弃"
        );
        assert_eq!(
            terminal.active().map(|view| (view.columns, view.rows)),
            Some((49, 30)),
            "陈旧响应不得覆盖当前尺寸"
        );
        assert!(terminal.apply_resized("s1", "desktop-rpc-1", &resized));
        assert_eq!(
            terminal.active().map(|view| (view.columns, view.rows)),
            Some((60, 32))
        );
    }

    /// resize 失败：保持 Running 与可输入，清掉去抖以便同尺寸重试。
    #[test]
    fn resize_failure_keeps_terminal_running_and_retryable() {
        let mut terminal = TerminalState::default();
        terminal.activate("s1");
        terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
        terminal.begin_resize("s1", 49, 30);
        terminal.set_resize_token("s1", "desktop-rpc-2".to_owned());

        assert!(terminal.fail_resize("s1", Some("desktop-rpc-2")));
        let view = terminal.active().expect("活动视图");
        assert_eq!(view.state, PtyState::Running, "软失败不得改会话状态");
        assert!(terminal.accepts_input(), "输入必须仍可用");
        assert!(
            view.resize_notice
                .as_deref()
                .is_some_and(|text| text.contains("重试")),
            "必须给出可见的软提示"
        );
        assert_eq!(view.last_sent_size, None, "去抖必须回滚");
        // 同尺寸可再次下发。
        assert_eq!(terminal.begin_resize("s1", 49, 30), Some((49, 30)));
        // 陈旧失败不得改动新状态。
        terminal.set_resize_token("s1", "desktop-rpc-3".to_owned());
        assert!(!terminal.fail_resize("s1", Some("desktop-rpc-2")));
        assert_eq!(
            terminal.active().and_then(|view| view.resize_token.clone()),
            Some("desktop-rpc-3".to_owned())
        );
    }

    /// 同一尺寸不重复下发；1 列/行的抖动落在死区内也不下发。
    #[test]
    fn begin_resize_debounces_identical_sizes() {
        let mut terminal = TerminalState::default();
        terminal.activate("s1");
        terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
        assert_eq!(terminal.begin_resize("s1", 49, 30), Some((49, 30)));
        assert_eq!(
            terminal.begin_resize("s1", 49, 30),
            None,
            "同一尺寸不得重复下发"
        );
        assert_eq!(
            terminal.begin_resize("s1", 50, 30),
            None,
            "1 列抖动必须落在死区内（否则滚动条会让 ConPTY 反复重绘）"
        );
        assert_eq!(terminal.begin_resize("s1", 60, 30), Some((60, 30)));
        let view = terminal.active().expect("活动视图");
        assert_eq!((view.columns, view.rows), (60, 30));
    }

    /// 传入任意文本都能构造合法输入；空输入必须被协议拒绝（不静默发送空帧）。
    #[test]
    fn empty_input_is_rejected_by_protocol() {
        assert!(PtyInputData::try_from(String::new()).is_err());
        assert!(PtyInputData::try_from(keys::INTERRUPT.to_owned()).is_ok());
    }
}

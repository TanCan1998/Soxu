//! 单会话本地输出缓冲：序号去重、缺口标记与头部截断。

/// 单会话本地缓冲上限（超出后从头部丢弃，并标记「已截断」）。
pub const TERMINAL_BUFFER_MAX_BYTES: usize = 256 * 1024;

/// 单帧最多渲染的历史行数（防止超长缓冲拖垮渲染帧）。
pub const TERMINAL_RENDER_MAX_LINES: usize = 2_000;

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
                let marker = crate::i18n::right_panel_text::term_output_gap(missing);
                self.text.push('\n');
                self.text.push_str(&marker);
                self.text.push('\n');
                AppendOutcome::Gap
            }
            _ => AppendOutcome::Appended,
        };
        self.last_sequence = Some(sequence);
        self.text.push_str(data);
        self.trim_to_budget();
        outcome
    }

    /// 超出预算时从头部丢弃，优先落在行边界，避免把头部的 ANSI 序列切成半截。
    fn trim_to_budget(&mut self) {
        if self.text.len() <= TERMINAL_BUFFER_MAX_BYTES {
            return;
        }
        let overflow = self.text.len() - TERMINAL_BUFFER_MAX_BYTES;
        let mut start = overflow;
        while start < self.text.len() && !self.text.is_char_boundary(start) {
            start += 1;
        }
        let split = self.text[start..]
            .find('\n')
            .map_or(start, |offset| start + offset + 1);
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

//! 终端命令执行卡（`Bash` / `PowerShell`）。

use crate::timeline::cards::TERMINAL_FAILURE_TAIL_LINES;
use crate::timeline::model::{RowId, RowTone, TimelineRow, TimelineRowKind, ToolKind};
use crate::timeline::text;

/// 终端命令卡。
#[derive(Clone, Debug)]
pub struct TerminalCard {
    /// 伪命令行（结构化 `pseudoLines`）。
    pub command: String,
    /// 退出码；`None` 表示仍在运行。
    pub exit_code: Option<i32>,
    /// 耗时（毫秒）。
    pub duration_ms: u64,
    /// 输出行。
    pub output: Vec<String>,
    /// 是否展开。
    pub expanded: bool,
}

impl TerminalCard {
    /// 构造终端卡；失败（退出码非 0）时**默认展开**并以绯红徽章标记（03 §2 第 3 行）。
    pub fn new(command: impl Into<String>, exit_code: Option<i32>, duration_ms: u64) -> Self {
        let expanded = matches!(exit_code, Some(code) if code != 0);
        Self {
            command: command.into(),
            exit_code,
            duration_ms,
            output: Vec::new(),
            expanded,
        }
    }

    /// 追加一行输出。
    pub fn push_output(&mut self, line: impl Into<String>) {
        self.output.push(line.into());
    }

    /// 是否运行中。
    pub fn is_running(&self) -> bool {
        self.exit_code.is_none()
    }

    /// 是否失败（退出码非 0）。
    pub fn is_failure(&self) -> bool {
        matches!(self.exit_code, Some(code) if code != 0)
    }

    /// 折叠态摘要。
    pub fn summary(&self) -> String {
        text::terminal_summary(&self.command, self.exit_code, self.duration_ms)
    }

    /// 失败时默认展示的末尾错误输出（最多 25 行）。
    pub fn failure_tail(&self) -> &[String] {
        if !self.is_failure() {
            return &[];
        }
        let start = self
            .output
            .len()
            .saturating_sub(TERMINAL_FAILURE_TAIL_LINES);
        self.output.get(start..).unwrap_or(&[])
    }

    /// 折叠/展开切换；失败态可以收起，但重新渲染时必须再次提示失败。
    pub fn toggle(&mut self) {
        self.expanded = !self.expanded;
    }

    /// 转为对话流行：失败 → 绯红，运行中 → 电光蓝，其余中性。
    pub fn row(&self, id: RowId) -> TimelineRow {
        let tone = if self.is_failure() {
            RowTone::Danger
        } else if self.is_running() {
            RowTone::Running
        } else {
            RowTone::Neutral
        };
        TimelineRow::new(
            id,
            TimelineRowKind::ToolCard,
            self.summary(),
            self.output.len(),
        )
        .expanded(self.expanded)
        .with_tone(tone)
    }

    /// Oryn 工具卡类别。
    pub fn kind() -> ToolKind {
        ToolKind::Terminal
    }
}

//! 统一 Diff 解析与行号槽（`pages/01` §4 `Diff` 页签）。
//!
//! 规范要点：
//! - **行号槽右对齐**：新旧双侧行号以等宽数字右对齐，空号位保留等宽空格，
//!   避免增删行让代码列左右跳动（§4「实时工作树差异审阅」+ §6 组件解剖表）；
//! - **分级虚拟化 + 极端兜底**：视图按可视窗口增量渲染（支持 10,000+ 行），
//!   仅在超过防 OOM 极端上限 [`MAX_DIFF_LINES`]（50,000 行）时截断并标注；
//! - 只接受**归一化 unified diff** 文本：文件头（`diff --git` / `index` / `---` / `+++` /
//!   `\ No newline`）不进入行列表，由所属文件行承担路径语义。
//!
//! 结构借鉴 Padu `apps/mobile/src/lib/diff-presentation.ts`（文件头剔除、尾随空上下文行回收）
//! 与 `apps/desktop/src/review_diff.rs`
//! （`old_line`/`new_line` 双侧行号模型），按本仓设计令牌与纯内存边界重写。

use std::rc::Rc;

use crate::i18n::LocalizedStr;
use crate::i18n::right_panel_text as copy;
use crate::tokens::sizing;

/// 单文件 Diff 解析极端上限（防 OOM 兜底；常规 10,000+ 行补丁靠虚拟化完整呈现）。
pub const MAX_DIFF_LINES: usize = 50_000;

/// 行号槽单侧数字位宽（右对齐基准，支持至 9999 行）。
pub const GUTTER_DIGITS: usize = 4;

/// Diff 单行语义类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    /// 区段头 `@@ -a,b +c,d @@`。
    Hunk,
    /// 新增行（`+` 前缀）。
    Addition,
    /// 删除行（`-` 前缀）。
    Removal,
    /// 上下文行（空格或无前缀）。
    Context,
}

impl DiffLineKind {
    /// 行首标记字形（纯 ASCII，非 Emoji；对齐 `pages/01` §4 单栏视图）。
    pub const fn marker(self) -> &'static str {
        match self {
            Self::Hunk => "@@",
            Self::Addition => "+",
            Self::Removal => "-",
            Self::Context => " ",
        }
    }

    /// 该类别是否计入变更统计。
    pub const fn is_change(self) -> bool {
        matches!(self, Self::Addition | Self::Removal)
    }
}

/// 补丁行所属的文件侧。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffSide {
    /// 旧文件。
    Old,
    /// 新文件。
    New,
}

/// 一行 Diff：类别、双侧行号（缺失侧为 `None`）与行文本（不含前缀标记）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    /// 行类别。
    pub kind: DiffLineKind,
    /// 旧文件行号；新增行与区段头为 `None`。
    pub old_line: Option<u32>,
    /// 新文件行号；删除行与区段头为 `None`。
    pub new_line: Option<u32>,
    /// 去前缀后的行文本。
    pub text: String,
}

impl DiffLine {
    /// 旧侧行号槽文案（右对齐，缺失时等宽空格）。
    pub fn old_gutter(&self) -> String {
        format_gutter(self.old_line)
    }

    /// 新侧行号槽文案（右对齐，缺失时等宽空格）。
    pub fn new_gutter(&self) -> String {
        format_gutter(self.new_line)
    }

    /// 返回指定侧的实际行号。区段头和另一侧的增删行没有行号。
    pub fn line_on(&self, side: DiffSide) -> Option<u32> {
        match side {
            DiffSide::Old => self.old_line,
            DiffSide::New => self.new_line,
        }
    }
}

/// 解析结果：行列表 + 是否因极端上限被截断。
///
/// 行列表以 `Rc` 共享，虚拟列表每帧只复制指针，避免万行补丁重复克隆拖慢滚动帧。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedDiff {
    /// 待渲染行（已剔除文件头）。
    pub lines: Rc<Vec<DiffLine>>,
    /// 是否触发极端行数上限截断。
    pub truncated: bool,
}

impl ParsedDiff {
    /// 是否没有任何可渲染行（对应空态）。
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// 新增行数（仅统计已渲染范围）。
    pub fn additions(&self) -> u32 {
        self.count_kind(DiffLineKind::Addition)
    }

    /// 删除行数（仅统计已渲染范围）。
    pub fn deletions(&self) -> u32 {
        self.count_kind(DiffLineKind::Removal)
    }

    /// 行统计摘要：`+28 -4`。
    pub fn stat_label(&self) -> String {
        format!("+{} -{}", self.additions(), self.deletions())
    }

    /// 截断提示文案（未截断时为 `None`）。
    pub fn truncation_notice(&self) -> Option<String> {
        self.truncated.then(|| copy::diff_truncated(MAX_DIFF_LINES))
    }

    fn count_kind(&self, kind: DiffLineKind) -> u32 {
        let count = self.lines.iter().filter(|line| line.kind == kind).count();
        u32::try_from(count).unwrap_or(u32::MAX)
    }
}

/// 行号槽右对齐文案：有行号时右对齐定宽数字，无行号时同宽空格。
pub fn format_gutter(number: Option<u32>) -> String {
    match number {
        Some(value) => format!("{value:>width$}", width = GUTTER_DIGITS),
        None => " ".repeat(GUTTER_DIGITS),
    }
}

/// 把 Diff 行文本中的 Tab 按停靠位展开为空格（单行等高前提下保持对齐）。
///
/// 列号按 Unicode 标量逐列累计，与 `CodeView` 的 Tab 列语义一致。
pub fn expand_diff_tabs(text: &str, tab_width: usize) -> String {
    let width = tab_width.max(1);
    let mut column = 0usize;
    let mut expanded = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch == '\t' {
            let spaces = width - (column % width);
            for _ in 0..spaces {
                expanded.push(' ');
            }
            column += spaces;
        } else {
            expanded.push(ch);
            column = if ch == '\n' {
                0
            } else {
                column.saturating_add(1)
            };
        }
    }
    expanded
}

/// 解析区段头，返回 `(old_start, new_start)`；非法区段头返回 `None`。
pub fn parse_hunk_header(header: &str) -> Option<(u32, u32)> {
    let body = header.strip_prefix("@@")?;
    let body = body.split("@@").next()?;
    let mut old_start = None;
    let mut new_start = None;
    for token in body.split_whitespace() {
        if let Some(rest) = token.strip_prefix('-') {
            old_start = parse_hunk_start(rest);
        } else if let Some(rest) = token.strip_prefix('+') {
            new_start = parse_hunk_start(rest);
        }
    }
    Some((old_start?, new_start?))
}

/// 区段头的起止范围里只取起始行号（`12,7` → `12`）。
fn parse_hunk_start(token: &str) -> Option<u32> {
    token.split(',').next()?.parse::<u32>().ok()
}

/// 文件头/元信息行判定：这些行不进入行列表（路径与统计已由文件行承担）。
fn is_file_header_line(raw: &str) -> bool {
    raw.starts_with("diff --git")
        || raw.starts_with("index ")
        || raw.starts_with("--- ")
        || raw.starts_with("+++ ")
        || raw == "---"
        || raw == "+++"
        || raw.starts_with("\\ No newline")
}

/// 解析归一化 unified diff 文本。
///
/// 语义（与设计 §4 一致）：
/// 1. 文件头行跳过；区段头重置双侧行号游标；
/// 2. `+` 计新增（新侧行号递增），`-` 计删除（旧侧行号递增），其余计上下文（双增）；
/// 3. 累计到极端上限 [`MAX_DIFF_LINES`] 即截断并置 `truncated`，不再消费后续行；
/// 4. 结尾的空上下文行回收（统一 Diff 末尾常见多余空行）。
pub fn parse_unified_diff(text: &str) -> ParsedDiff {
    let mut lines: Vec<DiffLine> = Vec::new();
    let mut truncated = false;
    let mut old_cursor = 1_u32;
    let mut new_cursor = 1_u32;

    for raw in text.split('\n') {
        if lines.len() >= MAX_DIFF_LINES {
            truncated = true;
            break;
        }
        if is_file_header_line(raw) {
            continue;
        }
        if raw.starts_with("@@") {
            if let Some((old_start, new_start)) = parse_hunk_header(raw) {
                old_cursor = old_start;
                new_cursor = new_start;
            }
            lines.push(DiffLine {
                kind: DiffLineKind::Hunk,
                old_line: None,
                new_line: None,
                text: raw.trim().to_string(),
            });
            continue;
        }
        if let Some(rest) = raw.strip_prefix('+') {
            lines.push(DiffLine {
                kind: DiffLineKind::Addition,
                old_line: None,
                new_line: Some(new_cursor),
                text: rest.to_string(),
            });
            new_cursor = new_cursor.saturating_add(1);
            continue;
        }
        if let Some(rest) = raw.strip_prefix('-') {
            lines.push(DiffLine {
                kind: DiffLineKind::Removal,
                old_line: Some(old_cursor),
                new_line: None,
                text: rest.to_string(),
            });
            old_cursor = old_cursor.saturating_add(1);
            continue;
        }
        lines.push(DiffLine {
            kind: DiffLineKind::Context,
            old_line: Some(old_cursor),
            new_line: Some(new_cursor),
            text: raw.strip_prefix(' ').unwrap_or(raw).to_string(),
        });
        old_cursor = old_cursor.saturating_add(1);
        new_cursor = new_cursor.saturating_add(1);
    }

    trim_trailing_blank_context(&mut lines);
    ParsedDiff {
        lines: Rc::new(lines),
        truncated,
    }
}

/// 回收结尾的空上下文行（Diff 文本尾部常带一条换行产生的空行）。
fn trim_trailing_blank_context(lines: &mut Vec<DiffLine>) {
    while lines
        .last()
        .is_some_and(|line| line.kind == DiffLineKind::Context && line.text.is_empty())
    {
        lines.pop();
    }
}

/// 行号槽单侧像素宽度（供渲染取 `sizing::DIFF_GUTTER_WIDTH_PX` 的一半）。
pub const fn gutter_side_width_px() -> f32 {
    sizing::DIFF_GUTTER_WIDTH_PX / 2.0
}

/// 等宽数字字宽与代码字号的比例（与 CodeView / Terminal 保持同一估算基准）。
const MONO_CHAR_WIDTH_RATIO: f32 = 0.6;
/// Diff 行号槽最小位数保底。
const MIN_GUTTER_DIGITS: usize = 3;

/// 补丁内最大行号位数：覆盖固定右对齐槽宽（[`GUTTER_DIGITS`]）与最小保底。
pub fn gutter_digits_for_lines(lines: &[DiffLine]) -> usize {
    let max_line = lines
        .iter()
        .filter_map(|line| line.old_line.max(line.new_line))
        .max()
        .unwrap_or(0);
    max_line
        .to_string()
        .len()
        .max(GUTTER_DIGITS)
        .max(MIN_GUTTER_DIGITS)
}

/// 按字号、最大位数与槽列数计算行号槽宽度（含列间距、左右内边距与描边余量）。
pub fn gutter_width_px(gutter_digits: usize, code_size_px: f32, columns: usize) -> f32 {
    let digits = gutter_digits.max(MIN_GUTTER_DIGITS) as f32;
    let columns = columns.max(1) as f32;
    let char_width = code_size_px.max(1.0) * MONO_CHAR_WIDTH_RATIO;
    columns * digits * char_width + (columns - 1.0) * 4.0 + 12.0
}

/// 一次 Diff 列表请求的代号（#308 陈旧响应防护）。
///
/// 两个字段缺一不可：`request_id` 绑定「这一次请求」，`base` 绑定「请求时的基准」；
/// 任一不匹配（换基准、换会话、重复刷新）都不得把旧结果写回当前视图。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffListToken {
    /// 后台请求 ID（`desktop-rpc-*`）。
    pub request_id: String,
    /// 发起请求时的基准。
    pub base: super::DiffBase,
}

/// 单文件审阅请求的代号：`request_id + 基准 + 路径` 三元组。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffReviewToken {
    /// 后台请求 ID。
    pub request_id: String,
    /// 发起请求时的基准。
    pub base: super::DiffBase,
    /// 仓库相对路径。
    pub path: String,
}

/// 单文件补丁的视图状态（`ReadDiffReview` 的唯一归宿）。
///
/// **不伪造**：`patch == null` 必有原因，原因映射为 [`Self::Skipped`]；
/// 服务端违约（`patch` 与 `skip_reason` 同时缺失）落到 [`Self::Failed`]，
/// 而不是默认成「无变化」。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PatchState {
    /// 尚未选中文件（或列表为空）。
    #[default]
    Idle,
    /// 正在读取该文件补丁。
    Loading,
    /// 已解析出真实行文本。
    Ready,
    /// 服务端显式不返回补丁（预算 / 二进制 / 无变化 / 非 UTF-8）。
    Skipped(soxu_protocol::DiffReviewSkipReason),
    /// 读取失败（含服务端违约）。
    Failed {
        /// 脱敏错误摘要。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// 能力位未协商（可执行降级态）。
    Unavailable {
        /// 降级原因。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// UI 生成的结构化错误/降级态。
    Localized(crate::i18n::LocalizedErrorText),
}

impl PatchState {
    /// 语言切换后就地重渲染带显式来源的 UI 文案。
    pub fn relocalize(&mut self) {
        if let Self::Localized(text) = self {
            text.relocalize();
        }
    }

    /// 是否正在读取（渲染骨架用）。
    pub fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }

    /// 失败（含降级）的错误体；非错误态返回 `None`。
    pub fn error(&self) -> Option<(&str, &str)> {
        match self {
            Self::Failed {
                summary,
                remediation,
            }
            | Self::Unavailable {
                summary,
                remediation,
            } => Some((summary.as_str(), remediation.as_str())),
            Self::Localized(text) => Some((text.summary.as_str(), text.remediation.as_str())),
            _ => None,
        }
    }
}

/// `skip_reason` 四类的用户文案。
///
/// 只有 `ReviewBudget` 与 `UnsupportedEncoding` 代表「服务端持有内容但未返回」；
/// 二者严格等价于协议的 `truncated = true`，其余两类是内容本身不存在/无意义。
pub fn skip_reason_copy(
    reason: soxu_protocol::DiffReviewSkipReason,
) -> (LocalizedStr, LocalizedStr) {
    use soxu_protocol::DiffReviewSkipReason as Reason;
    match reason {
        Reason::ReviewBudget => (copy::SKIP_BUDGET_TITLE, copy::SKIP_BUDGET_DESC),
        Reason::BinaryContent => (copy::SKIP_BINARY_TITLE, copy::SKIP_BINARY_DESC),
        Reason::Unchanged => (copy::SKIP_UNCHANGED_TITLE, copy::SKIP_UNCHANGED_DESC),
        Reason::UnsupportedEncoding => (copy::SKIP_ENCODING_TITLE, copy::SKIP_ENCODING_DESC),
    }
}

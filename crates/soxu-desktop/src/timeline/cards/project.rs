//! 协议 `ToolCardSnapshot` → 视图 [`ToolTarget`] 的生产投影（R1 P1-5 接线点）。
//!
//! 五类卡片的限流策略在此**真实执行**，而非仅存在于单测：
//!
//! | 类别 | 策略 | 权威常量 |
//! | :--- | :--- | :--- |
//! | 只读探索聚合 | 折叠态最多 4 条路径预览，超出计入 `hidden_lines_count` | [`ACTIVITY_PREVIEW_LIMIT`] |
//! | 文件编辑 | 内联 Diff 最多 400 行，超出计入隐藏行 | [`DIFF_PREVIEW_MAX_LINES`] |
//! | 终端命令 | 失败时只保留末尾 25 行错误输出 | [`TERMINAL_FAILURE_TAIL_LINES`] |
//! | MCP 调用 | 不做行截断，保留路由来源徽章 | — |
//! | 子代理委派 | 保留关联子代理标识 | — |
//!
//! 变更文件列表的可见性收敛（折叠 3 / 展开上限 12）由
//! [`ChangedFilesVisibility`] 在渲染侧复用同一策略。

use soxu_protocol::ToolCardSnapshot;

use crate::timeline::cards::{
    ACTIVITY_PREVIEW_LIMIT, DIFF_PREVIEW_MAX_LINES, TERMINAL_FAILURE_TAIL_LINES,
};
use crate::timeline::model::{ToolKind, ToolTarget};

/// 按类别执行限流，把协议快照投影为渲染目标。
pub fn project_tool_target(snapshot: &ToolCardSnapshot) -> ToolTarget {
    let kind = ToolKind::from_category(snapshot.category);
    let (preview_lines, clamped_out) = clamp_preview(kind, snapshot);
    let (additions, deletions) = parse_diff_tally(&snapshot.summary);
    ToolTarget {
        kind,
        intent: first_sentence(&snapshot.summary),
        summary: snapshot.summary.clone(),
        preview_lines,
        hidden_lines_count: snapshot
            .hidden_lines_count
            .saturating_add(clamped_out as u32),
        status: snapshot.status,
        exit_code: snapshot.exit_code,
        duration_ms: snapshot.duration_ms,
        mcp_route: snapshot.mcp_route,
        linked_subagent_id: snapshot.linked_subagent_id.clone(),
        additions: if kind.shows_diff_tally() {
            additions
        } else {
            0
        },
        deletions: if kind.shows_diff_tally() {
            deletions
        } else {
            0
        },
        pseudo_lines: Vec::new(),
        artifact_id: None,
        artifact_title: None,
    }
}

/// 按类别裁剪预览行，返回 `(保留行, 被裁掉的行数)`。
fn clamp_preview(kind: ToolKind, snapshot: &ToolCardSnapshot) -> (Vec<String>, usize) {
    let lines = &snapshot.preview_lines;
    let limit = match kind {
        ToolKind::ReadGroup => ACTIVITY_PREVIEW_LIMIT,
        ToolKind::Terminal if matches!(snapshot.exit_code, Some(code) if code != 0) => {
            TERMINAL_FAILURE_TAIL_LINES
        }
        ToolKind::FileEdit => DIFF_PREVIEW_MAX_LINES,
        ToolKind::Mcp | ToolKind::Subagent | ToolKind::Terminal => DIFF_PREVIEW_MAX_LINES,
    };
    if lines.len() <= limit {
        return (lines.clone(), 0);
    }
    let dropped = lines.len() - limit;
    let kept = match kind {
        // 失败终端保留末尾错误尾部；其余保留头部。
        ToolKind::Terminal if matches!(snapshot.exit_code, Some(code) if code != 0) => {
            lines[dropped..].to_vec()
        }
        _ => lines[..limit].to_vec(),
    };
    (kept, dropped)
}

/// 从摘要里提取 `(+24 -5)` 差异着色数字。
fn parse_diff_tally(summary: &str) -> (u32, u32) {
    let mut additions = 0u32;
    let mut deletions = 0u32;
    for token in summary.split_whitespace() {
        if let Some(rest) = token.strip_prefix("(+") {
            additions = rest.trim_end_matches(')').parse().unwrap_or(0);
        } else if let Some(rest) = token.strip_prefix('-') {
            deletions = rest.trim_end_matches(')').parse().unwrap_or(0);
        }
    }
    (additions, deletions)
}

/// 意图：摘要首句（不超过 96 字节边界，UTF-8 安全截断）。
fn first_sentence(summary: &str) -> String {
    let head = summary
        .split(['。', '；', ';'])
        .next()
        .unwrap_or(summary)
        .trim();
    if head.len() <= 96 {
        return head.to_owned();
    }
    let mut end = 96;
    while end > 0 && !head.is_char_boundary(end) {
        end -= 1;
    }
    head[..end].to_owned()
}

impl ToolTarget {
    /// 展示用行数探针：供测试确认限流后的可见行数。
    pub fn visible_line_count(&self) -> usize {
        self.preview_lines.len()
    }
}

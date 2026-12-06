//! Oryn 规范统一工具卡头部装配（纯逻辑）：类别标题、意图、指标读数与折叠态提示。
//!
//! 设计基准：`pages/03-timeline-tools-and-checkpoints.md` §7 第 1 条——
//! 卡片头部左侧为 `22×22px` 按类别着色的圆角图标方块，紧接紧凑类型标题与一句话
//! `intent` 意图说明（**严禁渲染「输入 / 输出」冗余文本标题**），右侧展示精简指标
//! 读数（`6 个文件 · 0.4s`）或 `+diffAdd -diffDel` 差异着色数字。
//!
//! 本模块只产出**可渲染的纯数据**（无 GPUI 句柄、无图标资源引用）；图标矢量由视图层
//! 按 [`ToolKind`] 映射到 `soxu_ui::Icon`，避免逻辑层依赖渲染 crate。

use crate::timeline::model::ToolKind;
use crate::timeline::model::ToolTarget as Target;
use crate::timeline::text;

/// 工具卡折叠态头部。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolHeadline {
    /// 类别（决定图标方块与配色）。
    pub kind: ToolKind,
    /// 紧凑类型标题（`只读探索` / `文件编辑` …）。
    pub title: String,
    /// 一句话意图（协议摘要或标题回退，绝不复述「输入 / 输出」）。
    pub intent: String,
    /// 右侧指标读数（`+24 -5` / `6 行 · 0.4s` / `退出码 0`）。
    pub metric: Option<String>,
    /// 折叠态状态标签（`运行中` / `成功` … 语义色必须配文字）。
    pub status: String,
    /// 是否为失败态（绯红着色）。
    pub failed: bool,
    /// 是否为待审批态（琥珀描边）。
    pub pending_approval: bool,
    /// 是否为运行中（电光蓝描边）。
    pub running: bool,
}

impl ToolHeadline {
    /// 由协议投影的工具目标装配折叠态头部。
    pub fn of(target: &Target) -> Self {
        let failed = matches!(
            target.status,
            soxu_protocol::ToolCallStatus::Failed | soxu_protocol::ToolCallStatus::Cancelled
        );
        let pending_approval = matches!(
            target.status,
            soxu_protocol::ToolCallStatus::PendingApproval
        );
        let running = matches!(target.status, soxu_protocol::ToolCallStatus::Running);
        Self {
            kind: target.kind,
            title: text::tool_kind_title(target.kind),
            intent: target.intent.trim().to_owned(),
            metric: Self::metric(target),
            status: text::tool_status_label(target.status),
            failed,
            pending_approval,
            running,
        }
    }

    /// 右侧指标读数：差异着色数字优先，其次行数 + 耗时，最后退出码。
    fn metric(target: &Target) -> Option<String> {
        if let Some(tally) = target.metric_label() {
            return Some(tally);
        }
        if let Some(code) = target.exit_code {
            return Some(text::tool_exit_code(code));
        }
        target.duration_ms.map(text::duration)
    }

    /// 意图为空时回退到行标题（保证头部永不留空）。
    pub fn intent_or<'a>(&'a self, fallback: &'a str) -> &'a str {
        if self.intent.is_empty() {
            fallback
        } else {
            &self.intent
        }
    }

    /// 折叠态是否需要「运行中秒表」提示。
    pub fn shows_timer(&self) -> bool {
        self.running
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxu_protocol::ToolCallStatus;

    fn target(kind: ToolKind, status: ToolCallStatus) -> Target {
        Target {
            kind,
            status,
            ..Target::default()
        }
    }

    #[test]
    fn headline_uses_kind_title_and_status_label() {
        let headline = ToolHeadline::of(&target(ToolKind::Terminal, ToolCallStatus::Running));
        assert_eq!(headline.kind, ToolKind::Terminal);
        assert!(!headline.title.is_empty());
        assert_eq!(
            headline.status,
            text::tool_status_label(ToolCallStatus::Running)
        );
        assert!(headline.running);
        assert!(headline.shows_timer());
        assert!(!headline.failed);
        assert!(!headline.pending_approval);
        // 意图为空时头部仍可渲染回退文案。
        assert_eq!(headline.intent_or("fallback"), "fallback");
    }

    #[test]
    fn headline_metric_prefers_diff_tally_then_exit_code_then_duration() {
        let mut edit = target(ToolKind::FileEdit, ToolCallStatus::Succeeded);
        edit.additions = 24;
        edit.deletions = 5;
        assert_eq!(ToolHeadline::of(&edit).metric.as_deref(), Some("+24 -5"));

        let mut terminal = target(ToolKind::Terminal, ToolCallStatus::Succeeded);
        terminal.exit_code = Some(0);
        assert_eq!(
            ToolHeadline::of(&terminal).metric.as_deref(),
            Some(text::tool_exit_code(0).as_str())
        );

        let mut mcp = target(ToolKind::Mcp, ToolCallStatus::Succeeded);
        mcp.duration_ms = Some(300);
        assert_eq!(ToolHeadline::of(&mcp).metric.as_deref(), Some("0.3s"));
    }

    #[test]
    fn failure_and_pending_approval_are_flagged() {
        let failed = ToolHeadline::of(&target(ToolKind::Terminal, ToolCallStatus::Failed));
        assert!(failed.failed);
        assert!(!failed.running);
        let pending =
            ToolHeadline::of(&target(ToolKind::Subagent, ToolCallStatus::PendingApproval));
        assert!(pending.pending_approval);
    }
}

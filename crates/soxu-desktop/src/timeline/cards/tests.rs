//! 工具卡纯逻辑测试（独立文件：不进渲染体量统计）。

use std::rc::Rc;

use super::*;
use crate::theme::tokens::color::{dark, light};
use crate::timeline::model::ToolKind;

fn paths(count: usize) -> Vec<String> {
    (0..count)
        .map(|i| format!("crates/soxu-core/src/f{i}.rs"))
        .collect()
}

#[test]
fn five_kinds_fold_to_one_line_height() {
    assert_eq!(ToolKind::ALL.len(), 5);
    for kind in ToolKind::ALL {
        assert_eq!(folded_height_px(kind), 34.0);
        assert!(!crate::timeline::text::tool_kind_title(kind).is_empty());
    }
    assert!(ToolKind::ReadGroup.is_read_only());
    assert!(!ToolKind::FileEdit.is_read_only());
    assert!(!ToolKind::Terminal.is_read_only());
}

#[test]
fn diff_preview_truncates_at_400_lines() {
    // 恰好 400 行：全部渲染，无展开入口。
    let exact = DiffPreview::new(DIFF_PREVIEW_MAX_LINES);
    assert_eq!(exact.visible_lines(), 400);
    assert_eq!(exact.hidden_lines(), 0);
    assert!(!exact.can_expand());
    assert_eq!(exact.toggle_label(), None);
    assert!(!exact.expanded);
    assert_eq!(exact.max_height_px(), 400.0);

    // 528 行：折叠渲染 400 行，隐藏 128 行。
    let mut long = DiffPreview::new(528);
    assert_eq!(long.visible_lines(), 400);
    assert_eq!(long.hidden_lines(), 128);
    assert!(long.can_expand());
    assert_eq!(
        long.toggle_label().as_deref(),
        Some("展开剩余 128 行隐藏差异")
    );
    long.toggle();
    assert!(long.expanded);
    assert_eq!(long.visible_lines(), 528);
    assert_eq!(long.hidden_lines(), 0);
    assert_eq!(long.toggle_label().as_deref(), Some("隐藏剩余 128 行"));
    long.toggle();
    assert!(!long.expanded);
    assert_eq!(long.visible_lines(), 400);

    // 空差异不产生提示，也不进入展开态。
    let mut empty = DiffPreview::new(0);
    empty.toggle();
    assert!(!empty.expanded);
    assert_eq!(empty.toggle_label(), None);
}

#[test]
fn edit_card_prepares_diff_snapshot_exactly_once() {
    let mut card = EditCard::new("crates/soxu-magpie/src/lib.rs", 24, 5);
    assert!(!card.is_prepared());
    assert_eq!(
        card.summary(),
        "修改 crates/soxu-magpie/src/lib.rs (+24 -5)"
    );

    let first = card.diff_preview(0);
    assert!(card.is_prepared());
    // 未显式给出行数时，用 +/- 合计作为差异规模。
    assert_eq!(first.total_lines, 29);

    // 逐帧重复取用必须返回同一快照（禁止重复解析）。
    let second = card.diff_preview(9_999);
    assert!(Rc::ptr_eq(&first, &second));
    assert_eq!(second.total_lines, 29, "已构建的快照不得被后续调用改写");

    // 显式大差异按真实行数构建。
    let mut big = EditCard::new("big.rs", 300, 228);
    assert_eq!(big.diff_preview(528).total_lines, 528);
}

#[test]
fn read_group_previews_four_and_expands() {
    let mut group = ReadGroupCard::new(paths(6), 42, 400);
    assert_eq!(
        group.summary(),
        "已检索并读取 6 个文件 (crates/soxu-core/src/f0.rs, crates/soxu-core/src/f1.rs, crates/soxu-core/src/f2.rs, crates/soxu-core/src/f3.rs) · 0.4s"
    );
    assert_eq!(group.preview_paths().len(), ACTIVITY_PREVIEW_LIMIT);
    assert_eq!(group.visible_rows(), 4);
    assert_eq!(group.hidden_count(), 2);
    assert_eq!(group.more_label().as_deref(), Some("展开其余 2 条探索动作"));

    group.toggle();
    assert_eq!(group.visible_rows(), 6);
    assert_eq!(group.more_label(), None);

    // 少于 4 条时不提示。
    let small = ReadGroupCard::new(paths(2), 3, 12);
    assert_eq!(small.more_label(), None);
    assert_eq!(small.visible_rows(), 2);
}

#[test]
fn terminal_failure_auto_expands_tail() {
    let mut failing = TerminalCard::new("cargo clippy", Some(101), 900);
    assert!(failing.is_failure());
    assert!(failing.expanded, "失败命令必须默认展开（03 §2 第 3 行）");
    for i in 0..40 {
        failing.push_output(format!("error[{i}]"));
    }
    let tail = failing.failure_tail();
    assert_eq!(tail.len(), TERMINAL_FAILURE_TAIL_LINES);
    assert_eq!(tail.first().map(String::as_str), Some("error[15]"));
    assert_eq!(tail.last().map(String::as_str), Some("error[39]"));

    // 成功命令默认折叠，且没有失败尾部。
    let success = TerminalCard::new("cargo test", Some(0), 2100);
    assert!(!success.expanded);
    assert!(!success.is_failure());
    assert!(success.failure_tail().is_empty());
    assert_eq!(success.summary(), "cargo test · ✓ 退出码 0 · 2.1s");

    // 运行中：不展开、无退出码。
    let running = TerminalCard::new("pnpm build", None, 300);
    assert!(running.is_running());
    assert!(!running.expanded);
    assert_eq!(running.summary(), "pnpm build · ⟳ 运行中 · 0.3s");
}

#[test]
fn mcp_and_subagent_cards_fold_to_one_line() {
    let mcp = McpCard::new("aoci", "aoci_maintain", McpRoute::DirectWorkspace, 300);
    assert_eq!(
        mcp.summary(),
        "aoci · aoci_maintain [Direct 工作区] · ✓ 0.3s"
    );
    assert_eq!(McpRoute::MagpieShared.label(), "Magpie Shared");
    assert_eq!(McpRoute::NativeDirect.label(), "Native Direct");

    let mut sub = SubagentCard::new("pi", "deepseek-v4.1-flash", "巡检文档链接");
    assert_eq!(
        sub.summary(),
        "委派 pi (deepseek-v4.1-flash) · 巡检文档链接 · ⟳ 运行中"
    );
    assert_eq!(sub.dark_border_token(), dark::BORDER_SUBTLE);
    // 待审批 → 琥珀呼吸态描边。
    sub.pending_approval = true;
    assert_eq!(sub.dark_border_token(), dark::SEMANTIC_WARNING);
    assert_eq!(sub.light_border_token(), light::SEMANTIC_WARNING);

    // 最近 3 条活动。
    for i in 0..5 {
        sub.recent_activity.push(format!("act{i}"));
    }
    let recent = sub.recent_activity();
    assert_eq!(recent.len(), SUBAGENT_RECENT_ACTIVITY_LIMIT);
    assert_eq!(recent.first().map(String::as_str), Some("act2"));
    assert_eq!(recent.last().map(String::as_str), Some("act4"));
}

#[test]
fn changed_files_visibility_collapses_three_and_caps_twelve() {
    let collapsed = ChangedFilesVisibility::new(20);
    assert_eq!(collapsed.visible(), CHANGED_FILES_PREVIEW_LIMIT);
    assert!(collapsed.needs_footer());
    assert_eq!(
        collapsed.footer_label().as_deref(),
        Some("在右侧 Diff 栏查看全部 20 个文件")
    );

    let mut expanded = ChangedFilesVisibility::new(20);
    expanded.toggle();
    assert_eq!(expanded.visible(), CHANGED_FILES_EXPANDED_LIMIT);
    assert_eq!(expanded.hidden_after_expand(), 8);
    // 3 个以内不需要降级入口。
    let mut few = ChangedFilesVisibility::new(3);
    assert!(!few.needs_footer());
    few.toggle();
    assert_eq!(few.visible(), 3);
}

/// P2-1：五类卡片 → `TimelineRow` 投影（拆分前 `cards_project_into_timeline_rows` 的平移）。
#[test]
fn five_card_kinds_project_into_timeline_rows() {
    use crate::timeline::model::{RowTone, TimelineRowKind};

    // 1. 只读探索聚合：折叠态正文行数收敛到 4 条预览。
    let read = ReadGroupCard::new(paths(6), 42, 400).row(1);
    assert_eq!(read.kind, TimelineRowKind::ToolCard);
    assert!(read.title.contains("已检索并读取 6 个文件"));
    assert_eq!(read.body_lines, ACTIVITY_PREVIEW_LIMIT);
    assert!(!read.expanded);

    // 2. 文件编辑：正文行数 = +/- 合计。
    let edit = EditCard::new("crates/soxu-core/src/lib.rs", 24, 5).row(2);
    assert_eq!(edit.kind, TimelineRowKind::ToolCard);
    assert_eq!(edit.body_lines, 29);
    assert_eq!(edit.tone, RowTone::Neutral);

    // 3. 终端：失败 → 绯红且默认展开；运行中 → 电光蓝。
    let failing = TerminalCard::new("cargo clippy", Some(101), 900).row(3);
    assert_eq!(failing.tone, RowTone::Danger);
    assert!(failing.expanded);
    let running = TerminalCard::new("pnpm build", None, 300).row(4);
    assert_eq!(running.tone, RowTone::Running);
    assert!(!running.expanded);

    // 4. MCP：副标题携带路由来源标签。
    let mcp = McpCard::new("aoci", "aoci_maintain", McpRoute::DirectWorkspace, 300).row(5);
    assert_eq!(
        mcp.subtitle.as_deref(),
        Some(McpRoute::DirectWorkspace.label().text())
    );

    // 5. 子代理：待审批 → 琥珀且展开。
    let mut sub = SubagentCard::new("pi", "coding-high", "巡检文档");
    sub.pending_approval = true;
    let row = sub.row(6);
    assert_eq!(row.kind, TimelineRowKind::ToolCard);
    assert_eq!(row.tone, RowTone::NeedsInput);
    assert!(row.expanded);
}

/// P1-5：协议 `ToolCardSnapshot` → 视图目标的限流接线（生产路径，非仅单测）。
#[test]
fn project_tool_target_enforces_production_limits() {
    use soxu_protocol::{ToolCallCategory, ToolCallStatus, ToolCardSnapshot};

    let base = |category, status, exit_code, lines: Vec<&str>| ToolCardSnapshot {
        tool_call_id: "t".to_owned(),
        category,
        title: String::new(),
        summary: "修改 a.rs (+24 -5)".to_owned(),
        status,
        duration_ms: Some(300),
        mcp_route: None,
        preview_lines: lines.into_iter().map(str::to_owned).collect(),
        hidden_lines_count: 0,
        exit_code,
        linked_subagent_id: None,
    };

    // 只读探索：6 条路径 → 保留 4，隐藏 2。
    let read = project_tool_target(&base(
        ToolCallCategory::ReadGroup,
        ToolCallStatus::Succeeded,
        None,
        vec!["a", "b", "c", "d", "e", "f"],
    ));
    assert_eq!(read.visible_line_count(), ACTIVITY_PREVIEW_LIMIT);
    assert_eq!(read.hidden_lines_count, 2);
    assert_eq!(read.kind, ToolKind::ReadGroup);

    // 终端失败：40 行 → 只保留末尾 25 行。
    let lines: Vec<String> = (0..40).map(|i| format!("error[{i}]")).collect();
    let mut snapshot = base(
        ToolCallCategory::TerminalExec,
        ToolCallStatus::Failed,
        Some(101),
        Vec::new(),
    );
    snapshot.preview_lines = lines.clone();
    let terminal = project_tool_target(&snapshot);
    assert_eq!(terminal.visible_line_count(), TERMINAL_FAILURE_TAIL_LINES);
    assert_eq!(
        terminal.preview_lines.first().map(String::as_str),
        Some("error[15]")
    );
    assert_eq!(
        terminal.preview_lines.last().map(String::as_str),
        Some("error[39]")
    );
    assert_eq!(terminal.hidden_lines_count, 15);

    // 文件编辑：差异着色数字从摘要解析；超过 400 行截断。
    let mut edit = base(
        ToolCallCategory::FileEdit,
        ToolCallStatus::Succeeded,
        Some(0),
        Vec::new(),
    );
    edit.preview_lines = (0..528).map(|i| format!("line{i}")).collect();
    let projected = project_tool_target(&edit);
    assert_eq!(projected.additions, 24);
    assert_eq!(projected.deletions, 5);
    assert_eq!(projected.visible_line_count(), DIFF_PREVIEW_MAX_LINES);
    assert_eq!(projected.hidden_lines_count, 128);

    // MCP：路由徽章与耗时透传，不做行截断。
    let mcp = project_tool_target(&base(
        ToolCallCategory::McpCall,
        ToolCallStatus::Succeeded,
        None,
        vec!["x"],
    ));
    assert_eq!(mcp.kind, ToolKind::Mcp);
    assert_eq!(mcp.duration_ms, Some(300));
    assert_eq!(mcp.visible_line_count(), 1);
}

#[test]
fn activity_groups_merge_only_consecutive_same_kind() {
    let groups = merge_activity_groups(&[
        ToolKind::ReadGroup,
        ToolKind::ReadGroup,
        ToolKind::ReadGroup,
        ToolKind::FileEdit,
        ToolKind::ReadGroup,
    ]);
    assert_eq!(
        groups,
        vec![
            (ToolKind::ReadGroup, 3),
            (ToolKind::FileEdit, 1),
            (ToolKind::ReadGroup, 1),
        ]
    );
    assert!(merge_activity_groups(&[]).is_empty());
}

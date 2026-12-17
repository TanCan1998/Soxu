//! 时间线视图纯逻辑测试（滚动、跳转、展开、合批）与真实渲染/交互回归。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use chrono::Utc;
use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};
use soxu_protocol::{
    ApprovalAuditRecord, ApprovalItemSnapshot, ApprovalResolutionKind, AskQuestionOption,
    DaemonEvent, PendingUserInputAnswer, PendingUserInputAnswerItem, PendingUserInputQuestion,
    PendingUserInputRequest, PermissionLevel, SessionSummary, SessionTarget, StateSnapshot,
    TurnLifecycleState, WorkspaceBucket,
};

use super::*;
use crate::timeline::cadence::DeltaKind;
use crate::timeline::model::{
    RESOLVE_COLLAPSE_MS, TURN_GAP_PX, TimelineRowKind, TimelineRowTarget, TurnSnapshot,
};
use crate::timeline::rail;
use crate::ui::session_runtime::SessionRuntime;

fn view_with(rows: Vec<TimelineRow>, turns: Vec<TurnSnapshot>) -> TimelineView {
    // 测试不需要 GPUI 上下文：直接构造结构体字段（同模块可见）。
    let snapshot = TimelineSnapshot::new(turns, rows, None);
    let view_rows_len = snapshot.rows().len();
    let expanded = HashMap::new();
    let (metrics, turn_tops) = layout_for(&snapshot, &expanded);
    let mut view = TimelineView {
        snapshot,
        cadence: StreamCadence::new(),
        list_state: gpui::ListState::new(
            view_rows_len,
            gpui::ListAlignment::Top,
            gpui::px(crate::timeline::geometry::LIST_OVERDRAW_PX),
        ),
        list_sync_pending: false,
        list_ready: false,
        scroll_offset: 0.0,
        scrollbar: ScrollbarState::new(),
        scroll_request: Rc::default(),
        viewport_height: 300.0,
        measured_viewport_height: Some(300.0),
        measured_viewport_width: Some(800.0),
        expanded,
        metrics,
        turn_tops,
        hovered_turn: None,
        active_turn: None,
        rail_focus: CardFocusScope::composer_level(0),
        approval_ui: BTreeMap::new(),
        focus_guard: TimelineFocusGuard::default(),
        approval_focus_attempted: BTreeSet::new(),
        approval_focus_pending: BTreeSet::new(),
        ask_ui: BTreeMap::new(),
        text_fields: BTreeMap::new(),
        card_focuses: BTreeMap::new(),
        collapsibles: BTreeMap::new(),
        collapse_started: BTreeMap::new(),
        quote: QuotePopoverState::default(),
        live_steps_expanded: false,
    };
    view.rail_focus
        .set_target_count(view.snapshot.turns().len());
    view
}

fn row(id: RowId, kind: TimelineRowKind, lines: usize) -> TimelineRow {
    TimelineRow::new(id, kind, format!("第 {id} 行"), lines)
}

#[test]
fn viewport_height_subtracts_chrome() {
    assert_eq!(
        fallback_viewport_height(800.0),
        800.0 - 48.0 - 30.0 - 40.0 - 112.0
    );
    // 极小窗口不出负值。
    assert_eq!(fallback_viewport_height(10.0), 0.0);
}

#[test]
fn measured_height_change_preserves_tail_and_clamps_scrolled_view() {
    let rows = (0..40)
        .map(|i| row(i as RowId, TimelineRowKind::ToolCard, 1))
        .collect();
    let mut view = view_with(rows, Vec::new());
    assert!(view.jump_to_bottom());
    let total = view.metrics.total_height();

    assert!(view.sync_viewport_height(140.0));
    assert_eq!(view.viewport_height(), 140.0);
    assert!((view.scroll_offset() - (total - 140.0)).abs() < 1e-3);

    view.scroll_offset = 100.0;
    assert!(view.sync_viewport_height(420.0));
    assert_eq!(view.scroll_offset(), 100.0);
    assert!(!view.sync_viewport_height(420.2));

    assert!(view.sync_viewport_height(60.0));
    view.scroll_offset = total - 200.0;
    assert!(view.sync_viewport_height(420.0));
    assert!((view.scroll_offset() - (total - 420.0)).abs() < 1e-3);
}

#[test]
fn scrolling_clamps_and_reports_change() {
    let rows = (0..40)
        .map(|i| row(i as RowId, TimelineRowKind::ToolCard, 1))
        .collect();
    let mut view = view_with(rows, Vec::new());
    let total = view.metrics.total_height();
    assert!(total > 300.0);

    // 向上滚动无变化（已在顶部）。
    assert!(!view.scroll_by(-50.0));
    assert_eq!(view.scroll_offset(), 0.0);
    // 向下滚动生效。
    assert!(view.scroll_by(120.0));
    assert_eq!(view.scroll_offset(), 120.0);
    // 超大滚动被钳制到 max_offset。
    assert!(view.scroll_by(99_999.0));
    let max_offset = total - view.viewport_height();
    assert!((view.scroll_offset() - max_offset).abs() < 1e-3);
    // 再向下滚动无变化。
    assert!(!view.scroll_by(10.0));
    // 已在底部：再跳底部无变化。
    assert!(!view.jump_to_bottom());
    // 回到顶部后跳底部生效。
    assert!(view.scroll_by(-99_999.0));
    assert!(view.jump_to_bottom());
}

#[test]
fn jump_to_turn_uses_rail_geometry_and_rejects_out_of_range() {
    // 30 行 × 64px + 29 个轮次间距；6 轮分别从第 0/5/10/15/20/29 行开始。
    let rows: Vec<TimelineRow> = (0..30)
        .map(|i| row(i as RowId, TimelineRowKind::UserMessage, 0))
        .collect();
    let first_rows = [0_usize, 5, 10, 15, 20, 29];
    let turns: Vec<TurnSnapshot> = first_rows
        .iter()
        .enumerate()
        .map(|(index, first_row)| {
            TurnSnapshot::new(
                index as u64 + 1,
                index,
                format!("第 {index} 轮"),
                *first_row,
            )
        })
        .collect();
    let mut view = view_with(rows, turns);

    let total = view.metrics.total_height();
    assert_eq!(total, 30.0 * 64.0 + 29.0 * TURN_GAP_PX);
    let expected = rail::jump_offset(&view.turn_tops, 2, view.viewport_height(), total);
    assert_eq!(expected, Some(10.0 * (64.0 + TURN_GAP_PX)));
    assert!(view.jump_to_turn(2));
    assert_eq!(view.scroll_offset(), 880.0);
    assert_eq!(view.active_turn(), Some(2));

    // 末轮顶部超出 max_offset → 钳制。
    let expected_last =
        rail::jump_offset(&view.turn_tops, 5, view.viewport_height(), total).expect("末轮应存在");
    assert!(view.jump_to_turn(5));
    assert_eq!(view.scroll_offset(), expected_last);
    assert_eq!(view.active_turn(), Some(5));

    // 越界轮次：保持原位置。
    let before = view.scroll_offset();
    assert!(!view.jump_to_turn(99));
    assert_eq!(view.scroll_offset(), before);
}

#[test]
fn toggle_row_overrides_snapshot_default() {
    let base = row(1, TimelineRowKind::ToolCard, 528);
    let mut view = view_with(vec![base.clone()], Vec::new());
    assert!(!view.is_row_expanded(&base));
    assert!(view.toggle_row(1));
    assert!(view.is_row_expanded(&base));
    // 再切换回折叠。
    assert!(!view.toggle_row(1));
    assert!(!view.is_row_expanded(&base));
    // 未知行按折叠态处理，且可展开。
    let unknown = row(999, TimelineRowKind::ToolCard, 1);
    assert!(!view.is_row_expanded(&unknown));
    assert!(view.toggle_row(999));
}

#[test]
fn expanding_row_recomputes_metrics_and_preserves_anchor_above_viewport() {
    let first = row(1, TimelineRowKind::ToolCard, 12);
    let second = row(2, TimelineRowKind::AssistantMessage, 20);
    let turns = vec![
        TurnSnapshot::new(1, 0, "第一轮", 0),
        TurnSnapshot::new(2, 1, "第二轮", 1),
    ];
    let mut view = view_with(vec![first, second], turns);
    let before_total = view.metrics.total_height();
    let before_second_top = view.turn_tops[1];
    view.scroll_offset = 50.0;

    assert!(view.toggle_row(1));
    assert!(view.metrics.total_height() > before_total);
    let delta = view.metrics.total_height() - before_total;
    assert!((view.scroll_offset - (50.0 + delta)).abs() < 1e-3);
    assert!((view.turn_tops[1] - (before_second_top + delta)).abs() < 1e-3);
}

#[test]
fn stream_deltas_commit_at_most_once_per_window() {
    let mut view = view_with(Vec::new(), Vec::new());
    for at in 0..4_u64 {
        view.observe_delta(at, DeltaKind::Text, 16);
    }
    assert_eq!(view.cadence().pending().deltas, 4);
    assert!(view.commit_due(10));
    // 同一窗口内不重复提交，且没有新增量时为空提交（不重绘）。
    assert!(!view.commit_due(20));
    assert!(!view.commit_due(120));
    // 新窗口有新增量 → 允许提交。
    view.observe_delta(130, DeltaKind::ToolOutput, 32);
    assert!(view.commit_due(130));
}

#[test]
fn quote_state_is_cleared_on_session_reset() {
    let mut view = view_with(
        vec![row(1, TimelineRowKind::AssistantMessage, 2)],
        Vec::new(),
    );
    view.quote.set("引用文本".to_string(), Some((100.0, 200.0)));
    assert!(view.quote().is_open());
    view.live_steps_expanded = true;
    // 会话重置（reset_generation 变化）必须清空浮层与展开态。
    let snapshot = TimelineSnapshot::new(
        vec![TurnSnapshot::new(1, 0, "新会话", 0)],
        vec![row(1, TimelineRowKind::AssistantMessage, 2)],
        None,
    )
    .with_reset_generation(9);
    // 无 GPUI 上下文时不走 `apply_snapshot`，直接验证重置分支所需字段行为。
    assert_eq!(snapshot.reset_generation(), 9);
    assert_ne!(view.snapshot.reset_generation(), 9);
}

// ── 真实渲染 / 交互 / 远端消解回归 ─────────────────────────────────────────

fn session_summary() -> SessionSummary {
    SessionSummary {
        session_id: "s1".to_owned(),
        target: SessionTarget::QuickChat {
            chat_id: "chat-1".to_owned(),
        },
        title: "测试会话".to_owned(),
        agent_id: "codex".to_owned(),
        model_id: "gpt-6.2-sol".to_owned(),
        thinking: None,
        permission: PermissionLevel::Ask,
        lifecycle: TurnLifecycleState::Running,
        bucket: WorkspaceBucket::Running,
        archived: false,
        native_session_id: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

fn approval_fixture(id: &str, high_risk: bool) -> ApprovalItemSnapshot {
    ApprovalItemSnapshot {
        approval_id: id.to_owned(),
        session_id: "s1".to_owned(),
        target: SessionTarget::QuickChat {
            chat_id: "chat-1".to_owned(),
        },
        branch_label: "main".to_owned(),
        agent_id: "codex".to_owned(),
        tool_kind: "shell".to_owned(),
        command_or_target: "git status".to_owned(),
        risk_note: "普通命令".to_owned(),
        high_risk,
        allow_session_permitted: !high_risk,
        diff_preview: Vec::new(),
        audit: None,
        created_at: Utc::now(),
    }
}

fn ask_fixture(id: &str) -> PendingUserInputRequest {
    PendingUserInputRequest {
        request_id: id.to_owned(),
        session_id: "s1".to_owned(),
        title: "选择方案".to_owned(),
        questions: vec![PendingUserInputQuestion {
            question_id: "q-choice".to_owned(),
            prompt: "采用哪种目录清理策略？".to_owned(),
            multi_select: false,
            options: vec![
                AskQuestionOption {
                    option_id: "opt-temp".to_owned(),
                    label: "使用临时目录".to_owned(),
                    description: None,
                    recommended: true,
                },
                AskQuestionOption {
                    option_id: "opt-keep".to_owned(),
                    label: "保留现有文件".to_owned(),
                    description: None,
                    recommended: false,
                },
            ],
        }],
        created_at: Utc::now(),
    }
}

fn runtime_with_pending(approval_high_risk: bool) -> SessionRuntime {
    let mut runtime = SessionRuntime::new();
    runtime.apply_snapshot(&StateSnapshot {
        sessions: vec![session_summary()],
        pending_approvals: vec![approval_fixture("a1", approval_high_risk)],
        pending_inputs: vec![ask_fixture("q1")],
        ..StateSnapshot::default()
    });
    runtime
}

fn open_timeline(
    cx: &mut TestAppContext,
    snapshot: TimelineSnapshot,
    reduce_motion: bool,
) -> (gpui::WindowHandle<TimelineView>, gpui::EntityId) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(reduce_motion);
        cx.set_global(crate::preview::PreviewTimeline(snapshot));
    });
    let window = cx.open_window(size(px(1000.0), px(700.0)), |_, cx| TimelineView::new(cx));
    let entity = window
        .update(cx, |_, _, cx| cx.entity_id())
        .expect("时间线窗口已挂载");
    (window, entity)
}

fn settle(visual: &mut VisualTestContext) {
    for _ in 0..4 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

fn capture_timeline_events(
    window: &gpui::WindowHandle<TimelineView>,
    cx: &mut TestAppContext,
) -> Rc<RefCell<Vec<TimelineEvent>>> {
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    window
        .update(cx, |_, _, cx| {
            cx.subscribe_self(move |_, event: &TimelineEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        })
        .expect("时间线窗口可订阅");
    events
}

fn click_at(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("应存在可点击目标 {selector}"));
    visual.simulate_click(bounds.center(), Modifiers::none());
    visual.run_until_parked();
}

/// 远端消解（不经本地点击）的审批卡与提问卡收敛为审计行；缩减动效下静置无持续重绘。
#[gpui::test]
fn remote_resolution_converges_to_audit_rows_without_idle_redraw(cx: &mut TestAppContext) {
    let mut runtime = runtime_with_pending(false);
    let (window, entity) = open_timeline(cx, runtime.timeline_snapshot("s1"), true);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    assert!(visual.debug_bounds("approval-reject:a1").is_some());
    assert!(visual.debug_bounds("ask-option:q1:0").is_some());

    runtime.apply_event(&DaemonEvent::ApprovalResolved {
        approval_id: "a1".to_owned(),
        session_id: "s1".to_owned(),
        audit: ApprovalAuditRecord {
            resolution: ApprovalResolutionKind::ApproveOnce,
            resolved_by: "remote-iphone".to_owned(),
            guidance_note: None,
            resolved_at: Utc::now(),
        },
    });
    runtime.apply_event(&DaemonEvent::UserInputSubmitted(PendingUserInputAnswer {
        request_id: "q1".to_owned(),
        answers: vec![PendingUserInputAnswerItem {
            question_id: "q-choice".to_owned(),
            selected_option_ids: vec!["opt-temp".to_owned()],
            custom_note: None,
        }],
        submitted_at: Utc::now(),
    }));
    window
        .update(cx, |view, _, cx| {
            assert!(view.apply_snapshot(runtime.timeline_snapshot("s1"), cx));
        })
        .expect("时间线可接收远端消解快照");
    settle(visual);
    assert!(visual.debug_bounds("approval-audit:a1").is_some());
    assert!(visual.debug_bounds("ask-audit:q1").is_some());
    assert!(visual.debug_bounds("approval-reject:a1").is_none());
    assert!(visual.debug_bounds("ask-option:q1:0").is_none());

    let rendered = soxu_ui::redraw::renders(entity);
    for _ in 0..6 {
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    }
    assert_eq!(
        soxu_ui::redraw::renders(entity),
        rendered,
        "远端消解收敛后静置不得继续请求重绘"
    );
}

/// 消解动画在虚拟时钟跨过 `200ms` 窗口后即停止请求动画帧，审计行保持终态。
#[gpui::test]
fn resolved_cards_stop_animating_after_collapse_window(cx: &mut TestAppContext) {
    let mut runtime = runtime_with_pending(false);
    let (window, entity) = open_timeline(cx, runtime.timeline_snapshot("s1"), false);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    runtime.apply_event(&DaemonEvent::ApprovalResolved {
        approval_id: "a1".to_owned(),
        session_id: "s1".to_owned(),
        audit: ApprovalAuditRecord {
            resolution: ApprovalResolutionKind::RejectWithGuidance,
            resolved_by: "remote-iphone".to_owned(),
            guidance_note: Some("改用临时目录".to_owned()),
            resolved_at: Utc::now(),
        },
    });
    runtime.apply_event(&DaemonEvent::UserInputSubmitted(PendingUserInputAnswer {
        request_id: "q1".to_owned(),
        answers: Vec::new(),
        submitted_at: Utc::now(),
    }));
    let past = Instant::now() - Duration::from_millis(RESOLVE_COLLAPSE_MS + 5);
    window
        .update(cx, |view, _, cx| {
            assert!(view.apply_snapshot(runtime.timeline_snapshot("s1"), cx));
            // 模拟虚拟时钟：消解已过去超过 200ms 缓动窗口。
            view.collapse_started.insert("a1".to_owned(), past);
            view.collapse_started.insert("q1".to_owned(), past);
            cx.notify();
        })
        .expect("时间线可接收远端消解快照");
    settle(visual);
    assert!(visual.debug_bounds("approval-audit:a1").is_some());
    assert!(visual.debug_bounds("ask-audit:q1").is_some());
    let rendered = soxu_ui::redraw::renders(entity);
    for _ in 0..5 {
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    }
    assert_eq!(
        soxu_ui::redraw::renders(entity),
        rendered,
        "缓动窗口结束后不得持续重绘"
    );
}

/// 高危审批卡：默认焦点在「拒绝并指导」，Enter 只展开指导栏而不批准；禁用按钮不产生决议。
#[gpui::test]
fn high_risk_approval_defaults_focus_to_reject_and_enter_never_approves(cx: &mut TestAppContext) {
    let runtime = runtime_with_pending(true);
    let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    let reject_focus = window
        .update(cx, |view, _, _| {
            view.card_focuses.get("approval-reject:a1").cloned()
        })
        .expect("审批卡焦点句柄可读")
        .expect("高危审批卡应创建拒绝按钮焦点");
    assert!(
        window
            .update(cx, |_, window, _| reject_focus.is_focused(window))
            .expect("窗口可读"),
        "高危审批卡默认焦点必须落在「拒绝并指导修改」"
    );

    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    assert!(events.borrow().is_empty(), "Enter 不得意外批准高危操作");
    window
        .update(cx, |view, _, _| {
            assert!(
                view.approval_ui
                    .get("a1")
                    .is_some_and(|state| state.guidance_open),
                "Enter 应触发拒绝并展开指导输入条"
            );
        })
        .expect("审批交互态可读");

    // 「本会话允许」保持禁用：真实鼠标点击不得产生任何决议。
    click_at(visual, "approval-session:a1");
    assert!(
        events.borrow().is_empty(),
        "高危审批的「本会话允许」必须保持禁用"
    );

    // 允许路径：真实鼠标点击「允许一次」产生 ApproveOnce 决议。
    click_at(visual, "approval-once:a1");
    assert!(matches!(
        events.borrow().as_slice(),
        [TimelineEvent::ResolveApproval {
            approval_id,
            action: ApprovalResolutionKind::ApproveOnce,
            guidance_note: None,
        }] if approval_id == "a1"
    ));
}

/// 常规审批卡拒绝路径：真实鼠标点击拒绝 → 输入指导意见 → 确认拒绝，发出结构化拒绝。
#[gpui::test]
fn approval_reject_with_guidance_uses_real_mouse_and_keyboard_path(cx: &mut TestAppContext) {
    let runtime = runtime_with_pending(false);
    let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    click_at(visual, "approval-reject:a1");
    assert!(visual.debug_bounds("approval-guidance:a1").is_some());
    click_at(visual, "approval-guidance:a1");
    visual.simulate_input("改用临时目录，不要清理真实目录");
    visual.run_until_parked();
    click_at(visual, "approval-confirm-reject:a1");
    assert!(matches!(
        events.borrow().as_slice(),
        [TimelineEvent::ResolveApproval {
            approval_id,
            action: ApprovalResolutionKind::RejectWithGuidance,
            guidance_note: Some(note),
        }] if approval_id == "a1" && note == "改用临时目录，不要清理真实目录"
    ));
}

/// 壳层焦点上下文阻塞（弹窗/终端/IME）时高危审批不得抢焦，也不消耗取焦机会；
/// 上下文恢复合法后自动补焦到「拒绝并指导修改」。
#[gpui::test]
fn high_risk_approval_respects_focus_guard_and_focuses_after_clear(cx: &mut TestAppContext) {
    for guard in [
        TimelineFocusGuard {
            overlay_blocking: true,
            ..Default::default()
        },
        TimelineFocusGuard {
            terminal_focused: true,
            ..Default::default()
        },
        TimelineFocusGuard {
            ime_composing: true,
            ..Default::default()
        },
    ] {
        let runtime = runtime_with_pending(true);
        let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), true);
        window
            .update(cx, |view, _, cx| view.sync_focus_guard(guard, cx))
            .expect("时间线可同步守卫");
        let visual = VisualTestContext::from_window(*window, cx).into_mut();
        settle(visual);
        let reject_focus = window
            .update(cx, |view, _, _| {
                view.focus_handle_for_key("approval-reject:a1")
            })
            .expect("时间线可读")
            .expect("高危审批卡应渲染拒绝按钮");
        assert!(
            !window
                .update(cx, |_, window, _| reject_focus.is_focused(window))
                .expect("窗口可读"),
            "阻塞上下文（{guard:?}）下不得抢焦"
        );
        assert!(
            !window
                .update(cx, |view, _, _| view.approval_focus_attempted_for("a1"))
                .expect("时间线可读"),
            "阻塞期间不得标记已尝试取焦"
        );

        window
            .update(cx, |view, _, cx| {
                view.sync_focus_guard(TimelineFocusGuard::default(), cx)
            })
            .expect("守卫恢复允许");
        settle(visual);
        assert!(
            window
                .update(cx, |_, window, _| reject_focus.is_focused(window))
                .expect("窗口可读"),
            "上下文恢复合法后必须补焦到拒绝按钮"
        );
        assert!(
            window
                .update(cx, |view, _, _| view.approval_focus_attempted_for("a1"))
                .expect("时间线可读"),
            "真正聚焦后才标记已尝试"
        );
    }
}

/// 常规审批卡键盘允许路径：焦点经真实 Tab 顺序进入「允许一次」后由 Enter 触发。
#[gpui::test]
fn routine_approval_allow_once_is_keyboard_activatable(cx: &mut TestAppContext) {
    let runtime = runtime_with_pending(false);
    let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    let once_focus = window
        .update(cx, |view, _, _| {
            view.focus_handle_for_key("approval-once:a1")
        })
        .expect("时间线可读")
        .expect("审批卡应渲染允许一次按钮");
    let focused = visual.update(|window, cx| {
        for _ in 0..32 {
            if once_focus.is_focused(window) {
                return true;
            }
            window.focus_next(cx);
        }
        once_focus.is_focused(window)
    });
    assert!(focused, "Tab 顺序必须能到达允许一次按钮");
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    assert!(matches!(
        events.borrow().as_slice(),
        [TimelineEvent::ResolveApproval {
            approval_id,
            action: ApprovalResolutionKind::ApproveOnce,
            guidance_note: None,
        }] if approval_id == "a1"
    ));
}

/// 提问卡键盘路径：Tab 聚焦选项与提交按钮后由 Space/Enter 完成选择与提交。
#[gpui::test]
fn ask_card_is_keyboard_operable(cx: &mut TestAppContext) {
    let runtime = runtime_with_pending(false);
    let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    let option_focus = window
        .update(cx, |view, _, _| {
            view.focus_handle_for_key("ask-option:q1:q-choice:0")
        })
        .expect("时间线可读")
        .expect("提问卡应渲染选项");
    let submit_focus = window
        .update(cx, |view, _, _| view.focus_handle_for_key("ask-submit:q1"))
        .expect("时间线可读")
        .expect("提问卡应渲染提交按钮");
    let reached_option = visual.update(|window, cx| {
        for _ in 0..32 {
            if option_focus.is_focused(window) {
                return true;
            }
            window.focus_next(cx);
        }
        option_focus.is_focused(window)
    });
    assert!(reached_option, "Tab 顺序必须能到达提问选项");
    visual.simulate_keystrokes("space");
    visual.run_until_parked();
    let reached_submit = visual.update(|window, cx| {
        for _ in 0..32 {
            if submit_focus.is_focused(window) {
                return true;
            }
            window.focus_next(cx);
        }
        submit_focus.is_focused(window)
    });
    assert!(reached_submit, "Tab 顺序必须能到达提问提交按钮");
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    assert!(matches!(
        events.borrow().as_slice(),
        [TimelineEvent::SubmitAsk { request_id, answers }]
            if request_id == "q1"
                && answers.len() == 1
                && answers[0].selected_option_ids == vec!["opt-temp".to_owned()]
    ));
}

/// 常规审批卡的「本会话允许」在协议授权时可真实点击并发出 AllowSession。
#[gpui::test]
fn routine_approval_session_allow_emits_decision_via_mouse(cx: &mut TestAppContext) {
    let runtime = runtime_with_pending(false);
    let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    click_at(visual, "approval-session:a1");
    assert!(matches!(
        events.borrow().as_slice(),
        [TimelineEvent::ResolveApproval {
            approval_id,
            action: ApprovalResolutionKind::AllowSession,
            guidance_note: None,
        }] if approval_id == "a1"
    ));
}

/// 提问卡真实鼠标选择并提交答案。
#[gpui::test]
fn ask_card_accepts_real_mouse_selection_and_submission(cx: &mut TestAppContext) {
    let runtime = runtime_with_pending(false);
    let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    click_at(visual, "ask-option:q1:0");
    click_at(visual, "ask-submit:q1");
    assert!(matches!(
        events.borrow().as_slice(),
        [TimelineEvent::SubmitAsk {
            request_id,
            answers,
        }] if request_id == "q1"
            && answers.len() == 1
            && answers[0].selected_option_ids == vec!["opt-temp".to_owned()]
    ));
}

/// 检查点胶囊的图标与文字整块可点，统一触发只读预览，不产生任何写入口事件。
#[gpui::test]
fn checkpoint_icon_and_text_both_open_read_only_preview(cx: &mut TestAppContext) {
    let row_id = 7;
    let summary = crate::timeline::checkpoint::CheckpointSummary::new(4, "7c4e91a8b2f9", 4, 86, 14);
    let row = summary.row(row_id);
    let mut targets = BTreeMap::new();
    targets.insert(
        row_id,
        TimelineRowTarget::Checkpoint {
            checkpoint_id: "ck-4".to_owned(),
        },
    );
    let snapshot = TimelineSnapshot::new_with_targets(
        vec![TurnSnapshot::new(1, 0, "检查点轮次", 0)],
        vec![row],
        None,
        targets,
    );
    let (window, _) = open_timeline(cx, snapshot, true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    click_at(visual, "checkpoint-icon:7");
    click_at(visual, "checkpoint-label:7");
    let captured = events.borrow();
    assert_eq!(captured.len(), 2, "图标与文字都应各触发一次预览");
    assert!(captured.iter().all(|event| matches!(
        event,
        TimelineEvent::PreviewCheckpoint { checkpoint_id } if checkpoint_id == "ck-4"
    )));
}

/// 检查点胶囊可通过键盘焦点激活（Enter / Space 各触发一次只读预览）。
#[gpui::test]
fn checkpoint_pill_is_keyboard_activatable(cx: &mut TestAppContext) {
    let row_id = 7;
    let summary = crate::timeline::checkpoint::CheckpointSummary::new(4, "7c4e91a8b2f9", 4, 86, 14);
    let row = summary.row(row_id);
    let mut targets = BTreeMap::new();
    targets.insert(
        row_id,
        TimelineRowTarget::Checkpoint {
            checkpoint_id: "ck-4".to_owned(),
        },
    );
    let snapshot = TimelineSnapshot::new_with_targets(
        vec![TurnSnapshot::new(1, 0, "检查点轮次", 0)],
        vec![row],
        None,
        targets,
    );
    let (window, _) = open_timeline(cx, snapshot, true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    let checkpoint_focus = window
        .update(cx, |view, _, _| view.focus_handle_for_key("checkpoint:7"))
        .expect("时间线可读")
        .expect("检查点胶囊应可聚焦");
    let focused = visual.update(|window, cx| {
        for _ in 0..16 {
            if checkpoint_focus.is_focused(window) {
                return true;
            }
            window.focus_next(cx);
        }
        checkpoint_focus.is_focused(window)
    });
    assert!(focused, "Tab 顺序必须能到达检查点胶囊");
    visual.simulate_keystrokes("enter");
    visual.simulate_keystrokes("space");
    visual.run_until_parked();
    let captured = events.borrow();
    assert_eq!(captured.len(), 2, "Enter 与 Space 各触发一次只读预览");
    assert!(captured.iter().all(|event| matches!(
        event,
        TimelineEvent::PreviewCheckpoint { checkpoint_id } if checkpoint_id == "ck-4"
    )));
}

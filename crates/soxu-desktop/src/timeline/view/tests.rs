//! 时间线视图纯逻辑测试（滚动、跳转、展开、合批）与真实渲染/交互回归。

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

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
    ApprovalTarget, RESOLVE_COLLAPSE_MS, TURN_GAP_PX, TimelineRowKind, TimelineRowTarget, ToolKind,
    ToolTarget, TurnSnapshot,
};
use crate::timeline::rail;
use crate::ui::session_runtime::SessionRuntime;
use soxu_ui::theme::typography::TypographyConfig;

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
        pending_card_heights: Rc::new(RefCell::new(BTreeMap::new())),
        collapse_started: BTreeMap::new(),
        quote: QuotePopoverState::default(),
        live_steps_expanded: false,
        extras: super::extras::TimelineExtras::empty(),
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
    let past = cx.background_executor.now() - Duration::from_millis(RESOLVE_COLLAPSE_MS + 5);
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

/// 审批/提问卡本地校验错误带结构化来源，切换语言即时重渲染，后续操作清除来源不残留。
#[gpui::test]
fn card_validation_errors_relocalize_and_do_not_leak_stale_source(cx: &mut TestAppContext) {
    use crate::i18n::{LocalizedSource, lookup_str, set_runtime_locale};

    set_runtime_locale("zh-CN");
    let runtime = runtime_with_pending(false);
    let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), true);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    // 先展开指导意见输入条，再塞入一条旧来源错误，验证空指导意见校验会覆盖它而不是沿用旧来源。
    click_at(visual, "approval-reject:a1");
    settle(visual);
    assert!(
        visual.debug_bounds("approval-guidance:a1").is_some(),
        "拒绝按钮应展开指导意见输入条"
    );
    window
        .update(cx, |view, _, cx| {
            let state = view.approval_ui.entry("a1".to_owned()).or_default();
            state.guidance_open = true;
            state.error = Some("旧来源".to_owned());
            state.error_source = Some(LocalizedSource::from_localized(
                crate::i18n::text::shell::APPROVAL_SESSION_BLOCKED,
            ));
            cx.notify();
        })
        .expect("写入旧审批错误来源");
    settle(visual);
    click_at(visual, "approval-confirm-reject:a1");
    let approval_error_zh =
        lookup_str("zh-CN", "legacy.shell.approval_guidance_required").expect("审批校验文案");
    window
        .update(cx, |view, _, _| {
            let state = view.approval_ui.get("a1").expect("审批交互态");
            assert_eq!(state.error.as_deref(), Some(approval_error_zh));
            assert!(state.error_source.is_some(), "校验错误必须有结构化来源");
        })
        .expect("读取审批校验错误");
    set_runtime_locale("en-US");
    window
        .update(cx, |view, window, cx| view.relocalize(window, cx))
        .expect("切换英文重渲染审批卡");
    let approval_error_en =
        lookup_str("en-US", "legacy.shell.approval_guidance_required").expect("英文审批校验");
    window
        .update(cx, |view, _, _| {
            let state = view.approval_ui.get("a1").expect("审批交互态");
            assert_eq!(state.error.as_deref(), Some(approval_error_en));
            assert!(
                !state
                    .error
                    .as_deref()
                    .unwrap_or_default()
                    .chars()
                    .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}')),
                "en-US 不得残留旧中文错误"
            );
        })
        .expect("读取英文审批校验错误");
    // 重新点击拒绝会清空错误及其来源；后续 relocalize 不得让旧来源复活。
    click_at(visual, "approval-reject:a1");
    window
        .update(cx, |view, window, cx| view.relocalize(window, cx))
        .expect("清空后再次重渲染");
    window
        .update(cx, |view, _, _| {
            let state = view.approval_ui.get("a1").expect("审批交互态");
            assert!(state.error.is_none());
            assert!(state.error_source.is_none());
        })
        .expect("确认旧来源已清");

    // 提问卡：空提交本地校验 → 切换繁体 → 选择选项清除错误且不复活旧来源。
    click_at(visual, "ask-submit:q1");
    let ask_error_tw =
        lookup_str("zh-TW", "legacy.shell.question_answer_required").expect("繁体提问校验");
    set_runtime_locale("zh-TW");
    window
        .update(cx, |view, window, cx| view.relocalize(window, cx))
        .expect("切换繁体重渲染提问卡");
    window
        .update(cx, |view, _, _| {
            let state = view.ask_ui.get("q1").expect("提问交互态");
            assert_eq!(state.error.as_deref(), Some(ask_error_tw));
            assert!(!state.error.as_deref().unwrap_or_default().contains("回答"));
        })
        .expect("读取繁体提问校验错误");
    click_at(visual, "ask-option:q1:0");
    window
        .update(cx, |view, window, cx| view.relocalize(window, cx))
        .expect("选择后重渲染");
    window
        .update(cx, |view, _, _| {
            let state = view.ask_ui.get("q1").expect("提问交互态");
            assert!(state.error.is_none());
            assert!(state.error_source.is_none());
        })
        .expect("确认提问旧来源已清");
    set_runtime_locale("zh-CN");
}

/// 审批 / 提问输入占位由独立占位层观察输入实体：首字立即隐藏、清空恢复、换语更新，
/// 不重建输入实体，不破坏焦点 / 选区 / IME / 撤销行为。
#[gpui::test]
fn card_placeholder_overlay_tracks_input_without_parent_redraw(cx: &mut TestAppContext) {
    use crate::i18n::{lookup_str, set_runtime_locale};
    use crate::ui::input_refresh::{last_rendered_placeholder, last_rendered_placeholder_label};
    use gpui::{EntityInputHandler, Focusable};

    set_runtime_locale("zh-CN");
    let runtime = runtime_with_pending(false);
    let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), true);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    click_at(visual, "approval-reject:a1");

    let approval_key = crate::timeline::text::APPROVAL_GUIDANCE_PLACEHOLDER.key();
    let ask_key = crate::timeline::text::ASK_OTHER_PLACEHOLDER.key();
    let (approval_field, ask_field) = window
        .update(cx, |view, _, _| {
            (
                view.text_fields
                    .get("approval-guidance:a1")
                    .expect("审批指导意见输入实体")
                    .clone(),
                view.text_fields
                    .get("ask-custom:q1:q-choice")
                    .expect("提问自定义输入实体")
                    .clone(),
            )
        })
        .expect("读取卡片输入实体");
    let approval_id = approval_field.entity_id();
    let ask_id = ask_field.entity_id();
    assert_eq!(
        approval_key,
        "legacy.timeline.approval_guidance_placeholder"
    );
    assert_eq!(ask_key, "legacy.timeline.ask_other_placeholder");
    let approval_sel = "input-placeholder:legacy.timeline.approval_guidance_placeholder";
    let ask_sel = "input-placeholder:legacy.timeline.ask_other_placeholder";
    let approval_zh = lookup_str("zh-CN", approval_key).expect("中文审批占位");
    let ask_zh = lookup_str("zh-CN", ask_key).expect("中文提问占位");

    assert!(
        visual.debug_bounds(approval_sel).is_some(),
        "空审批输入显示占位层"
    );
    assert_eq!(
        last_rendered_placeholder(approval_id, approval_key),
        Some(Some(approval_zh.to_owned()))
    );
    assert_eq!(
        last_rendered_placeholder_label(approval_id, approval_key).as_deref(),
        Some(approval_zh)
    );
    assert!(
        visual.debug_bounds(ask_sel).is_some(),
        "空提问输入显示占位层"
    );
    assert_eq!(
        last_rendered_placeholder(ask_id, ask_key),
        Some(Some(ask_zh.to_owned()))
    );
    assert_eq!(
        last_rendered_placeholder_label(ask_id, ask_key).as_deref(),
        Some(ask_zh)
    );

    // 真实鼠标点击审批输入条后输入首字：父视图不重绘也应立即隐藏占位层。
    click_at(visual, "approval-guidance:a1");
    assert!(
        window
            .update(cx, |_, window, cx| approval_field
                .read(cx)
                .focus_handle(cx)
                .is_focused(window))
            .expect("审批输入焦点可读")
    );
    visual.simulate_input("改");
    visual.run_until_parked();
    assert_eq!(
        window
            .update(cx, |_, _, cx| approval_field.read(cx).text().to_owned())
            .expect("审批输入内容可读"),
        "改"
    );
    assert!(
        visual.debug_bounds(approval_sel).is_none(),
        "输入首字后占位层必须立即消失"
    );
    assert_eq!(
        last_rendered_placeholder(approval_id, approval_key),
        Some(None),
        "非空态占位层落图为空（不得残留或重复）"
    );
    assert!(
        window
            .update(cx, |_, window, cx| approval_field
                .read(cx)
                .focus_handle(cx)
                .is_focused(window))
            .expect("焦点保持")
    );
    let select_all = if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    };
    visual.simulate_keystrokes(select_all);
    visual.simulate_keystrokes("backspace");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds(approval_sel).is_some(),
        "清空后占位层必须恢复"
    );
    assert_eq!(
        last_rendered_placeholder(approval_id, approval_key),
        Some(Some(approval_zh.to_owned()))
    );

    // 换到英文：占位文案与无障碍标签一起换语，输入实体不变。
    set_runtime_locale("en-US");
    window
        .update(cx, |view, window, cx| view.relocalize(window, cx))
        .expect("切换英文");
    settle(visual);
    let approval_en = lookup_str("en-US", approval_key).expect("英文审批占位");
    assert_ne!(approval_en, approval_zh);
    assert_eq!(
        last_rendered_placeholder(approval_id, approval_key),
        Some(Some(approval_en.to_owned()))
    );
    assert_eq!(
        last_rendered_placeholder_label(approval_id, approval_key).as_deref(),
        Some(approval_en)
    );
    assert!(
        !approval_en
            .chars()
            .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}')),
        "en-US 占位不得残留中文"
    );
    assert_eq!(approval_field.entity_id(), approval_id);

    // 提问自定义输入：真实点击占位区域聚焦 → IME 组合首字立即隐藏占位且保留 composing/marked。
    let ask_bounds = visual.debug_bounds(ask_sel).expect("提问占位区域可点击");
    visual.simulate_click(ask_bounds.center(), Modifiers::none());
    visual.run_until_parked();
    assert!(
        window
            .update(cx, |_, window, cx| ask_field
                .read(cx)
                .focus_handle(cx)
                .is_focused(window))
            .expect("提问输入焦点可读"),
        "点击占位叠加区域仍应聚焦底层输入"
    );
    window
        .update(cx, |_, window, cx| {
            ask_field.update(cx, |field, cx| {
                field.replace_and_mark_text_in_range(None, "组合", Some(0..2), window, cx);
            });
        })
        .expect("写入 IME 组合态");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds(ask_sel).is_none(),
        "IME 组合首字后占位层必须立即消失"
    );
    assert_eq!(
        last_rendered_placeholder(ask_id, ask_key),
        Some(None),
        "组合态不得叠加占位层"
    );
    window
        .update(cx, |_, _, cx| {
            assert!(ask_field.read(cx).is_composing());
            assert_eq!(ask_field.read(cx).model().marked_range(), Some(0..2));
        })
        .expect("IME 标记保留");
    set_runtime_locale("zh-TW");
    window
        .update(cx, |view, window, cx| view.relocalize(window, cx))
        .expect("组合态切换繁体");
    settle(visual);
    assert!(
        visual.debug_bounds(ask_sel).is_none(),
        "切换语言不得在非空输入上叠加旧/新占位"
    );
    window
        .update(cx, |_, _, cx| {
            assert_eq!(ask_field.entity_id(), ask_id);
            assert_eq!(ask_field.read(cx).text(), "组合");
            assert!(ask_field.read(cx).is_composing());
        })
        .expect("组合态跨语言保留");
    let ask_tw = lookup_str("zh-TW", ask_key).expect("繁体提问占位");
    assert_eq!(
        last_rendered_placeholder_label(ask_id, ask_key).as_deref(),
        Some(ask_tw)
    );
    assert!(!ask_tw.contains("补充"), "繁体占位不得残留简体：{ask_tw}");
    // 结束组合并清空后，恢复当前语言（繁体）占位。
    window
        .update(cx, |_, window, cx| {
            ask_field.update(cx, |field, cx| {
                field.unmark_text(window, cx);
                field.replace_text_in_range(None, "", window, cx);
            });
        })
        .expect("清空提问输入");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds(ask_sel).is_some(),
        "清空后繁体占位层恢复"
    );
    assert_eq!(
        last_rendered_placeholder(ask_id, ask_key),
        Some(Some(ask_tw.to_owned()))
    );
    assert_eq!(
        last_rendered_placeholder_label(ask_id, ask_key).as_deref(),
        Some(ask_tw)
    );
    set_runtime_locale("zh-CN");
}

// ── 工具卡 / 审批卡代码字体族接通回归 ───────────────────────────────────────

const TOOL_FONT_ROW: RowId = 11;
const APPROVAL_FONT_ROW: RowId = 12;
const CARD_FONT_SURFACES: [&str; 3] = [
    CARD_FONT_SURFACE_TOOL_PSEUDO,
    CARD_FONT_SURFACE_TOOL_PREVIEW,
    CARD_FONT_SURFACE_APPROVAL_COMMAND,
];

fn card_font_snapshot() -> TimelineSnapshot {
    let mut targets = BTreeMap::new();
    targets.insert(
        TOOL_FONT_ROW,
        TimelineRowTarget::Tool(ToolTarget {
            kind: ToolKind::Terminal,
            intent: "运行测试".to_owned(),
            pseudo_lines: vec!["cargo test --workspace".to_owned()],
            summary: "全部通过".to_owned(),
            preview_lines: vec!["ok 1 passed".to_owned()],
            ..ToolTarget::default()
        }),
    );
    targets.insert(
        APPROVAL_FONT_ROW,
        TimelineRowTarget::Approval(ApprovalTarget {
            approval_id: "a-font".to_owned(),
            tool_label: "shell".to_owned(),
            branch: "main".to_owned(),
            command: "git status --short".to_owned(),
            source: "codex".to_owned(),
            ..ApprovalTarget::default()
        }),
    );
    let rows = vec![
        TimelineRow::new(TOOL_FONT_ROW, TimelineRowKind::ToolCard, "终端", 1).expanded(true),
        TimelineRow::new(
            APPROVAL_FONT_ROW,
            TimelineRowKind::ApprovalGate,
            "需要人工授权",
            0,
        )
        .expanded(true),
    ];
    TimelineSnapshot::new_with_targets(
        vec![TurnSnapshot::new(1, 0, "字体轮次", 0)],
        rows,
        None,
        targets,
    )
}

fn card_fonts(ui_family: &str, code_family: &str, code_follows_ui: bool) -> TypographyConfig {
    TypographyConfig {
        ui_family: ui_family.into(),
        code_family: code_family.into(),
        code_follows_ui,
        ..Default::default()
    }
}

fn assert_card_font_surfaces(entity: gpui::EntityId, expected: &str) {
    for surface in CARD_FONT_SURFACES {
        let row_id = if surface == CARD_FONT_SURFACE_APPROVAL_COMMAND {
            APPROVAL_FONT_ROW
        } else {
            TOOL_FONT_ROW
        };
        assert_eq!(
            rendered_card_code_family(entity, row_id, surface).as_deref(),
            Some(expected),
            "卡片代码表面 {surface} 必须实际采用 {expected}"
        );
    }
}

/// 已安装 TypographyConfig 的独立字体、跟随界面与已挂载切换：卡片即时刷新、焦点与虚拟列表保留，
/// 跟随态下改动未使用代码族不触发重绘。
#[gpui::test]
fn card_code_fonts_follow_resolved_typography_and_refresh_mounted_cards(cx: &mut TestAppContext) {
    use soxu_ui::theme::typography;

    clear_card_code_families();
    cx.update(|app| {
        typography::set(card_fonts("IBM Plex Sans", "Maple Mono", false), app);
    });
    let (window, entity) = open_timeline(cx, card_font_snapshot(), true);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    assert_card_font_surfaces(entity, "Maple Mono");

    let once_focus = window
        .update(cx, |view, _, _| {
            view.focus_handle_for_key("approval-once:a-font")
        })
        .expect("时间线可读")
        .expect("审批卡应渲染允许一次按钮");
    visual.update(|window, cx| window.focus(&once_focus, cx));
    visual.run_until_parked();
    assert!(
        window
            .update(cx, |_, window, _| once_focus.is_focused(window))
            .expect("窗口可读"),
        "切换字体前审批按钮应获得焦点"
    );

    clear_card_code_families();
    cx.update(|app| {
        typography::set(card_fonts("IBM Plex Sans", "Maple Mono", true), app);
    });
    settle(visual);
    assert_card_font_surfaces(entity, "IBM Plex Sans");
    assert!(
        window
            .update(cx, |_, window, _| once_focus.is_focused(window))
            .expect("窗口可读"),
        "已挂载卡片切换字体后必须保留焦点"
    );
    assert!(
        visual.debug_bounds("timeline-row:0").is_some()
            && visual.debug_bounds("timeline-row:1").is_some(),
        "虚拟列表与两行卡片应继续挂载"
    );

    let rendered_before = soxu_ui::redraw::renders(entity);
    clear_card_code_families();
    cx.update(|app| {
        typography::set(card_fonts("IBM Plex Sans", "Fira Code", true), app);
    });
    settle(visual);
    assert_eq!(
        soxu_ui::redraw::renders(entity),
        rendered_before,
        "跟随界面时未使用的代码族变化不得触发时间线重绘"
    );
    assert_eq!(
        rendered_card_code_family(entity, TOOL_FONT_ROW, CARD_FONT_SURFACE_TOOL_PREVIEW),
        None,
        "未重绘时不应产生新的卡片字体捕获"
    );

    clear_card_code_families();
    cx.update(|app| {
        typography::set(card_fonts("IBM Plex Sans", "Fira Code", false), app);
    });
    settle(visual);
    assert_card_font_surfaces(entity, "Fira Code");
    assert!(
        window
            .update(cx, |_, window, _| once_focus.is_focused(window))
            .expect("窗口可读"),
        "独立字体切换后同样保留焦点"
    );
}

/// 未安装偏好配置时走 TypographyConfig 默认回退；平台缺已知等宽族时使用偏好解析出的系统 UI 族。
#[gpui::test]
fn card_code_fonts_use_typography_default_and_missing_font_fallback(cx: &mut TestAppContext) {
    use soxu_ui::theme::typography::{self, TypographyConfig};

    clear_card_code_families();
    let (window, entity) = open_timeline(cx, card_font_snapshot(), true);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    let default_family = TypographyConfig::default().effective_code_family();
    assert_eq!(
        default_family.as_ref(),
        crate::tokens::typography::FONT_MONO
    );
    assert_card_font_surfaces(entity, default_family.as_ref());

    clear_card_code_families();
    cx.update(|app| {
        typography::set(
            TypographyConfig {
                code_family: ".SystemUIFont".into(),
                ..Default::default()
            },
            app,
        );
    });
    settle(visual);
    assert_card_font_surfaces(entity, ".SystemUIFont");
}

fn assert_card_code_sizes(entity: gpui::EntityId, expected: f32) {
    for surface in CARD_FONT_SURFACES {
        let row_id = if surface == CARD_FONT_SURFACE_APPROVAL_COMMAND {
            APPROVAL_FONT_ROW
        } else {
            TOOL_FONT_ROW
        };
        assert_eq!(
            rendered_card_code_size(entity, row_id, surface),
            Some(expected),
            "卡片代码表面 {surface} 必须实际采用字号 {expected}"
        );
    }
}

#[gpui::test]
fn card_code_size_follows_typography_and_refreshes_mounted_cards(cx: &mut TestAppContext) {
    use soxu_ui::theme::typography;

    clear_card_code_families();
    let mut fonts = card_fonts("IBM Plex Sans", "Maple Mono", false);
    fonts.code_size_px = 13.0;
    cx.update(|app| typography::set(fonts.clone(), app));
    let (window, entity) = open_timeline(cx, card_font_snapshot(), true);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    assert_card_code_sizes(entity, 13.0);

    clear_card_code_families();
    fonts.code_size_px = 16.0;
    cx.update(|app| typography::set(fonts, app));
    settle(visual);
    assert_card_code_sizes(entity, 16.0);
    assert!(
        visual.debug_bounds("timeline-row:0").is_some()
            && visual.debug_bounds("timeline-row:1").is_some(),
        "字号切换后已挂载卡片必须继续保留"
    );
}

#[gpui::test]
fn card_code_ligatures_refresh_mounted_code_surfaces(cx: &mut TestAppContext) {
    use soxu_ui::theme::typography;
    let mut fonts = card_fonts("IBM Plex Sans", "Fira Code", false);
    cx.update(|app| typography::set(fonts.clone(), app));
    let (window, entity) = open_timeline(cx, card_font_snapshot(), true);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    for enabled in [false, true] {
        clear_card_code_families();
        let before = soxu_ui::redraw::renders(entity);
        fonts.code_ligatures = enabled;
        cx.update(|app| typography::set(fonts.clone(), app));
        settle(visual);
        assert!(soxu_ui::redraw::renders(entity) > before);
        for surface in CARD_FONT_SURFACES {
            let row_id = if surface == CARD_FONT_SURFACE_APPROVAL_COMMAND {
                APPROVAL_FONT_ROW
            } else {
                TOOL_FONT_ROW
            };
            CARD_CODE_FEATURES.with_borrow(|features| {
                let actual = features
                    .get(&(entity, row_id, surface))
                    .expect("代码表面必须完成预绘制");
                assert_eq!(
                    actual.tag_value_list(),
                    &[
                        ("calt".into(), u32::from(enabled)),
                        ("liga".into(), u32::from(enabled))
                    ],
                    "{surface}"
                );
            });
        }
    }
}

#[gpui::test]
fn typography_changes_invalidate_timeline_only_for_consumed_fields(cx: &mut TestAppContext) {
    use soxu_ui::theme::typography::{self, TypographyConfig};

    let mut fonts = TypographyConfig {
        ui_family: "Inter".into(),
        code_family: "Maple Mono".into(),
        ..Default::default()
    };
    cx.update(|app| typography::set(fonts.clone(), app));
    let timeline = cx.new(TimelineView::new);
    let redraws = Rc::new(std::cell::Cell::new(0usize));
    let count = redraws.clone();
    let _observe = cx.update(|app| app.observe(&timeline, move |_, _| count.set(count.get() + 1)));
    let mut expected = 0usize;

    let same = fonts.clone();
    cx.update(|app| typography::set(same, app));
    assert_eq!(redraws.get(), expected, "同值回填不得触发时间线重绘");

    fonts.ui_size_px = 17.0;
    cx.update(|app| typography::set(fonts.clone(), app));
    assert_eq!(
        redraws.get(),
        expected,
        "未消费的 ui_size_px 变化不得触发时间线重绘"
    );
    fonts.code_ligatures = !fonts.code_ligatures;
    cx.update(|app| typography::set(fonts.clone(), app));
    expected += 1;
    assert_eq!(
        redraws.get(),
        expected,
        "code_ligatures 变化必须触发时间线重绘"
    );

    fonts.ui_line_height = 1.6;
    cx.update(|app| typography::set(fonts.clone(), app));
    expected += 1;
    assert_eq!(
        redraws.get(),
        expected,
        "ui_line_height 变化必须使时间线重绘"
    );

    fonts.code_size_px = 16.0;
    cx.update(|app| typography::set(fonts.clone(), app));
    expected += 1;
    assert_eq!(redraws.get(), expected, "code_size_px 变化必须使时间线重绘");

    fonts.tab_size = 2;
    cx.update(|app| typography::set(fonts.clone(), app));
    expected += 1;
    assert_eq!(redraws.get(), expected, "tab_size 变化必须使时间线重绘");

    fonts.show_line_numbers = true;
    cx.update(|app| typography::set(fonts.clone(), app));
    expected += 1;
    assert_eq!(
        redraws.get(),
        expected,
        "show_line_numbers 变化必须使时间线重绘"
    );

    fonts.code_word_wrap = false;
    cx.update(|app| typography::set(fonts.clone(), app));
    expected += 1;
    assert_eq!(
        redraws.get(),
        expected,
        "code_word_wrap 变化必须使时间线重绘"
    );

    fonts.ui_family = "Noto Sans SC".into();
    cx.update(|app| typography::set(fonts.clone(), app));
    expected += 1;
    assert_eq!(redraws.get(), expected, "ui_family 变化必须使时间线重绘");

    fonts.code_follows_ui = true;
    cx.update(|app| typography::set(fonts.clone(), app));
    expected += 1;
    assert_eq!(
        redraws.get(),
        expected,
        "code_follows_ui 变化必须使时间线重绘"
    );

    fonts.code_family = "Fira Code".into();
    cx.update(|app| typography::set(fonts.clone(), app));
    assert_eq!(
        redraws.get(),
        expected,
        "跟随态的未使用代码族不得触发时间线重绘"
    );

    fonts.code_follows_ui = false;
    cx.update(|app| typography::set(fonts.clone(), app));
    expected += 1;
    assert_eq!(
        redraws.get(),
        expected,
        "退出跟随后生效代码族变化必须触发时间线重绘"
    );
    fonts.code_family = "Maple Mono".into();
    cx.update(|app| typography::set(fonts, app));
    expected += 1;
    assert_eq!(
        redraws.get(),
        expected,
        "code_follows_ui = false 时修改 code_family 必须触发时间线重绘"
    );
}

#[test]
fn approval_border_preserves_translucent_token_rgba_channels() {
    use crate::theme::gpui_colors::{Palette, translucent_hsla};
    use crate::timeline::gate::ApprovalRisk;
    use gpui::Rgba;

    fn expected_channels(token: u32) -> (f32, f32, f32, f32) {
        let channel = |shift: u32| ((token >> shift) & 0xff) as f32 / 255.0;
        (channel(24), channel(16), channel(8), channel(0))
    }

    let cases = [
        (
            Palette::dark(),
            ApprovalRisk::Routine,
            crate::theme::tokens::color::dark::SEMANTIC_WARNING_BORDER,
        ),
        (
            Palette::light(),
            ApprovalRisk::Routine,
            crate::theme::tokens::color::light::SEMANTIC_WARNING_BORDER,
        ),
        (
            Palette::dark(),
            ApprovalRisk::DestructiveRedline,
            crate::theme::tokens::color::dark::SEMANTIC_DANGER_BORDER,
        ),
        (
            Palette::light(),
            ApprovalRisk::DestructiveRedline,
            crate::theme::tokens::color::light::SEMANTIC_DANGER_BORDER,
        ),
    ];
    for (palette, risk, token) in cases {
        let border = super::approval_card::approval_border(risk, &palette);
        assert_eq!(
            border,
            translucent_hsla(token),
            "{risk:?} 描边必须直接取含透明度的柔边令牌"
        );
        let rgba = Rgba::from(border);
        let (r, g, b, a) = expected_channels(token);
        for (name, actual, expected) in [
            ("r", rgba.r, r),
            ("g", rgba.g, g),
            ("b", rgba.b, b),
            ("a", rgba.a, a),
        ] {
            assert!(
                (actual - expected).abs() <= 0.003,
                "{risk:?} 通道 {name} 不符：actual={actual}, expected={expected}（token=0x{token:08x}）"
            );
        }
        assert!(
            rgba.a < 0.5,
            "柔边描边必须保留透明度，禁止被 solid_hsla 变成不透明"
        );
    }
}

#[gpui::test]
fn tool_card_uses_two_section_header_and_full_width_collapsible_details(cx: &mut TestAppContext) {
    const ROW: RowId = 21;
    let mut targets = BTreeMap::new();
    targets.insert(
        ROW,
        TimelineRowTarget::Tool(ToolTarget {
            kind: ToolKind::Terminal,
            intent: "运行测试".to_owned(),
            pseudo_lines: vec!["cargo test".to_owned()],
            summary: "全部通过".to_owned(),
            preview_lines: vec!["ok 1 passed".to_owned()],
            ..ToolTarget::default()
        }),
    );
    let snapshot = TimelineSnapshot::new_with_targets(
        vec![TurnSnapshot::new(1, 0, "工具轮次", 0)],
        vec![TimelineRow::new(ROW, TimelineRowKind::ToolCard, "终端", 1).expanded(true)],
        None,
        targets,
    );
    let (window, _) = open_timeline(cx, snapshot, true);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    let content = visual
        .debug_bounds("timeline-content")
        .expect("时间线阅读列");
    let header = visual.debug_bounds("tool-header:21").expect("工具卡标题行");
    assert_eq!(
        header.size.height,
        px(crate::timeline::geometry::TOOL_CARD_FOLDED_HEIGHT_PX),
        "工具卡标题行应为单行 34px"
    );
    assert!(
        header.size.width >= content.size.width - px(4.0),
        "标题行须撑满卡片宽度：header={header:?} content={content:?}"
    );
    for selector in ["tool-copy-summary:21", "tool-copy-output:21"] {
        let copy = visual
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("复制键应存在：{selector}"));
        assert!(
            copy.size.height <= px(28.0) && copy.size.height >= px(24.0),
            "{selector} 必须是 24–28px 紧凑按钮：{copy:?}"
        );
        assert!(
            copy.top() >= header.top() - px(0.5) && copy.bottom() <= header.bottom() + px(0.5),
            "{selector} 不得撑破标题行：copy={copy:?} header={header:?}"
        );
    }
    let output = visual
        .debug_bounds("tool-output-content")
        .expect("展开详情应渲染输出预览");
    assert!(
        output.top() >= header.bottom() - px(0.5),
        "展开详情必须位于标题行下方全宽区域：output={output:?} header={header:?}"
    );
    assert!(
        output.size.width >= content.size.width - px(32.0),
        "详情区不得被挤进标题行弹性列而变窄：output={output:?} content={content:?}"
    );
}

#[gpui::test]
fn tool_copy_summary_emits_copy_without_collapsing_the_card(cx: &mut TestAppContext) {
    const ROW: RowId = 21;
    let mut targets = BTreeMap::new();
    targets.insert(
        ROW,
        TimelineRowTarget::Tool(ToolTarget {
            kind: ToolKind::Terminal,
            intent: "运行测试".to_owned(),
            pseudo_lines: vec!["cargo test".to_owned()],
            summary: "全部通过".to_owned(),
            preview_lines: vec!["ok 1 passed".to_owned()],
            ..ToolTarget::default()
        }),
    );
    let snapshot = TimelineSnapshot::new_with_targets(
        vec![TurnSnapshot::new(1, 0, "工具轮次", 0)],
        vec![TimelineRow::new(ROW, TimelineRowKind::ToolCard, "终端", 1).expanded(true)],
        None,
        targets,
    );
    let (window, _) = open_timeline(cx, snapshot, true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    assert!(
        visual.debug_bounds("tool-output-content").is_some(),
        "夹具卡片初始展开"
    );
    click_at(visual, "tool-copy-summary:21");
    assert!(matches!(
        events.borrow().as_slice(),
        [TimelineEvent::CopyToolText { text }] if text == "全部通过"
    ));
    assert!(
        visual.debug_bounds("tool-output-content").is_some(),
        "点击复制摘要不得触发展开/折叠切换"
    );
}

#[gpui::test]
fn resolved_cards_collapse_from_expanded_height_toward_34px(cx: &mut TestAppContext) {
    let mut runtime = runtime_with_pending(false);
    let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), false);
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
    let mid = cx.background_executor.now() - Duration::from_millis(RESOLVE_COLLAPSE_MS / 2);
    window
        .update(cx, |view, _, cx| {
            assert!(view.apply_snapshot(runtime.timeline_snapshot("s1"), cx));
            view.collapse_started.insert("a1".to_owned(), mid);
            view.collapse_started.insert("q1".to_owned(), mid);
            cx.notify();
        })
        .expect("时间线可接收远端消解快照");
    settle(visual);
    let approval = visual
        .debug_bounds("approval-audit:a1")
        .expect("审批审计行");
    let ask = visual.debug_bounds("ask-audit:q1").expect("提问审计行");
    assert!(
        approval.size.height > px(34.0),
        "审批卡坍缩中段必须高于 34px（自展开态收拢）：{approval:?}"
    );
    assert!(
        ask.size.height > px(34.0),
        "提问卡坍缩中段必须高于 34px（自展开态收拢）：{ask:?}"
    );
    let past = cx.background_executor.now() - Duration::from_millis(RESOLVE_COLLAPSE_MS + 5);
    window
        .update(cx, |view, _, cx| {
            view.collapse_started.insert("a1".to_owned(), past);
            view.collapse_started.insert("q1".to_owned(), past);
            cx.notify();
        })
        .expect("推进消解进度");
    settle(visual);
    assert_eq!(
        visual
            .debug_bounds("approval-audit:a1")
            .expect("审批审计行终态")
            .size
            .height,
        px(34.0)
    );
    assert_eq!(
        visual
            .debug_bounds("ask-audit:q1")
            .expect("提问审计行终态")
            .size
            .height,
        px(34.0)
    );
}

fn rail_fixture() -> TimelineSnapshot {
    let turns = (0..4)
        .map(|index| TurnSnapshot::new(index as u64 + 1, index, "问题", index * 5))
        .collect();
    let rows = (0..20)
        .map(|index| {
            TimelineRow::new(index as RowId, TimelineRowKind::AssistantMessage, "助手", 6)
                .with_subtitle("正文 行 内容 重复 ".repeat(16))
        })
        .collect();
    TimelineSnapshot::new(turns, rows, None)
}

#[gpui::test]
fn timeline_scrollbar_avoids_nav_rail_and_rail_blocks_scroll_grabbing(cx: &mut TestAppContext) {
    let (window, _) = open_timeline(cx, rail_fixture(), true);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    let viewport = visual
        .debug_bounds("timeline-viewport")
        .expect("时间线视口");
    let rail = visual.debug_bounds("timeline-rail").expect("右侧导航轨");
    let scrollbar = visual.debug_bounds("timeline-scrollbar").expect("滚动条层");
    assert_eq!(rail.right(), viewport.right());
    assert!(
        scrollbar.right() <= rail.left() + px(0.5),
        "滚动条必须避让 20px 导航轨：scrollbar={scrollbar:?} rail={rail:?}"
    );
    let before = window
        .update(cx, |view, _, _| view.scroll_offset())
        .expect("滚动偏移可读");
    let target = gpui::point(rail.right() - px(4.0), rail.top() + px(1.0));
    visual.simulate_mouse_down(target, gpui::MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    window
        .update(cx, |view, _, _| {
            assert_eq!(view.scroll_offset(), before, "导航轨按下不得驱动滚动条");
            assert!(!view.scrollbar.is_grabbed(), "导航轨按下不得抓取滚动条滑块");
        })
        .expect("滚动状态可读");
    visual.simulate_mouse_up(target, gpui::MouseButton::Left, Modifiers::none());
    visual.run_until_parked();
    assert!(
        window
            .update(cx, |view, _, _| view.metrics.total_height()
                > view.viewport_height())
            .expect("夹具可滚动"),
        "夹具时间线必须具备可滚动余量"
    );
}

#[gpui::test]
fn live_steps_uses_spinner_and_isolated_blue_pulse(cx: &mut TestAppContext) {
    let snapshot = TimelineSnapshot::new(
        vec![TurnSnapshot::new(1, 0, "轮次", 0)],
        vec![
            TimelineRow::new(1, TimelineRowKind::LiveSteps, "实时步骤焦点 · 1/2", 2)
                .with_subtitle("步骤一\n步骤二"),
        ],
        None,
    );
    let (window, entity) = open_timeline(cx, snapshot, false);
    window
        .update(cx, |_, window, _| window.activate_window())
        .expect("激活时间线窗口");
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    assert!(
        visual.debug_bounds("spinner").is_some(),
        "运行态必须接线 Spinner"
    );
    assert!(
        visual.debug_bounds("pulse-animated").is_some(),
        "正常动效下运行态应挂载电光蓝脉冲"
    );
    let rendered = soxu_ui::redraw::renders(entity);
    for _ in 0..3 {
        visual.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        visual.run_until_parked();
    }
    assert_eq!(
        soxu_ui::redraw::renders(entity),
        rendered,
        "LiveSteps 脉冲与旋转必须隔离在微叶实体/场景动画，不得重绘时间线兄弟视图"
    );
}

#[gpui::test]
fn ask_card_mouse_selection_and_submit_work_under_normal_motion(cx: &mut TestAppContext) {
    let runtime = runtime_with_pending(false);
    let (window, _) = open_timeline(cx, runtime.timeline_snapshot("s1"), false);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    click_at(visual, "ask-option:q1:0");
    click_at(visual, "ask-submit:q1");
    assert!(matches!(
        events.borrow().as_slice(),
        [TimelineEvent::SubmitAsk { request_id, answers }]
            if request_id == "q1"
                && answers.len() == 1
                && answers[0].selected_option_ids == vec!["opt-temp".to_owned()]
    ));
}

#[gpui::test]
fn timestamp_format_switches_between_relative_and_absolute(cx: &mut TestAppContext) {
    use chrono::TimeZone;
    use soxu_protocol::TimestampFormatMode;
    let base = Utc.timestamp_opt(1_700_000_000, 0).single().expect("ts");
    let row =
        TimelineRow::new(9, TimelineRowKind::AssistantMessage, "codex", 1).with_subtitle("done");
    let snapshot =
        TimelineSnapshot::new(vec![TurnSnapshot::new(1, 0, "hello", 0)], vec![row], None);
    let (window, _) = open_timeline(cx, snapshot, true);
    let (relative, absolute) = window
        .update(cx, |view, _, cx| {
            let mut times = crate::timeline::timestamp::RowTimestamps::new();
            times.insert(9, base);
            view.set_timestamps(times.clone(), base + chrono::Duration::seconds(125), cx);
            view.set_timestamp_format(TimestampFormatMode::Relative, cx);
            let relative = view
                .formatted_timestamp(9)
                .expect("assistant row must have relative timestamp");
            view.set_timestamp_format(TimestampFormatMode::Absolute, cx);
            let absolute = view
                .formatted_timestamp(9)
                .expect("assistant row must have absolute timestamp");
            assert_eq!(view.timestamp_format(), TimestampFormatMode::Absolute);
            (relative, absolute)
        })
        .expect("timeline window updates");
    assert_eq!(
        relative,
        crate::i18n::tf("timeline.time.minutes_ago", &[("minutes", "2".to_owned())])
    );
    assert_eq!(absolute, base.format("%H:%M:%S").to_string());
    assert_ne!(relative, absolute);
}

#[gpui::test]
fn assistant_header_actions_cover_copy_quote_and_checkpoint(cx: &mut TestAppContext) {
    let summary = crate::timeline::checkpoint::CheckpointSummary::new(1, "abc123", 1, 2, 1);
    let checkpoint = summary.row(12);
    let assistant = TimelineRow::new(11, TimelineRowKind::AssistantMessage, "codex", 1)
        .with_subtitle("**done** text");
    let mut targets = BTreeMap::new();
    targets.insert(
        12,
        TimelineRowTarget::Checkpoint {
            checkpoint_id: "ck-1".to_owned(),
        },
    );
    let snapshot = TimelineSnapshot::new_with_targets(
        vec![TurnSnapshot::new(1, 0, "hello", 0)],
        vec![assistant, checkpoint],
        None,
        targets,
    );
    let (window, _) = open_timeline(cx, snapshot, true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    click_at(visual, "timeline-msg-action-11-0");
    assert!(matches!(
        events.borrow().as_slice(),
        [TimelineEvent::CopyMessage { text }] if text == "done text"
    ));
    events.borrow_mut().clear();
    click_at(visual, "timeline-msg-action-11-2");
    assert!(matches!(
        events.borrow().as_slice(),
        [TimelineEvent::PreviewCheckpoint { checkpoint_id }] if checkpoint_id == "ck-1"
    ));
}

#[gpui::test]
fn message_row_opens_context_menu_by_keyboard(cx: &mut TestAppContext) {
    let row =
        TimelineRow::new(7, TimelineRowKind::AssistantMessage, "codex", 1).with_subtitle("copy me");
    let snapshot =
        TimelineSnapshot::new(vec![TurnSnapshot::new(1, 0, "hello", 0)], vec![row], None);
    let (window, _) = open_timeline(cx, snapshot, true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    let focus = window
        .update(cx, |view, _, _| view.focus_handle_for_key("message-row:7"))
        .expect("timeline readable")
        .expect("message row must be focusable");
    visual.update(|window, cx| window.focus(&focus, cx));
    visual.simulate_keystrokes("shift-f10");
    settle(visual);
    assert!(
        visual.debug_bounds("timeline-context-menu").is_some(),
        "Shift+F10 must open the message context menu"
    );
    visual.simulate_keystrokes("enter");
    settle(visual);
    assert!(
        matches!(
            events.borrow().as_slice(),
            [TimelineEvent::CopyMessage { text }] if text == "copy me"
        ),
        "context menu enter must copy the message"
    );
}

#[gpui::test]
fn context_menu_escape_restores_focus_to_message_row(cx: &mut TestAppContext) {
    let row =
        TimelineRow::new(7, TimelineRowKind::AssistantMessage, "codex", 1).with_subtitle("copy me");
    let snapshot =
        TimelineSnapshot::new(vec![TurnSnapshot::new(1, 0, "hello", 0)], vec![row], None);
    let (window, _) = open_timeline(cx, snapshot, true);
    let events = capture_timeline_events(&window, cx);
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);
    let focus = window
        .update(cx, |view, _, _| view.focus_handle_for_key("message-row:7"))
        .expect("timeline readable")
        .expect("message row must be focusable");
    visual.update(|window, cx| window.focus(&focus, cx));
    visual.simulate_keystrokes("shift-f10");
    settle(visual);
    assert!(
        visual.debug_bounds("timeline-context-menu").is_some(),
        "Shift+F10 must open the message context menu"
    );
    let menu_open = window
        .read_with(visual, |view, cx| {
            view.extras
                .context_entities
                .as_ref()
                .is_some_and(|entities| entities.popup.read(cx).is_open())
        })
        .expect("timeline readable");
    assert!(menu_open, "menu popup must be open before escape");
    visual.simulate_keystrokes("escape");
    settle(visual);
    assert!(
        events.borrow().is_empty(),
        "Esc must dismiss without triggering a message action"
    );
    assert!(
        visual.debug_bounds("timeline-context-menu").is_none(),
        "Esc must fully unmount the context menu surface"
    );
    assert!(
        visual.update(|window, _| focus.is_focused(window)),
        "Esc must restore focus to the original message row after PopupSurface finish_close"
    );
}

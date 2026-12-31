//! 输入舱视图单测：连接态、IME 门控、补全、队列、草稿落盘与选择器能力切换。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use chrono::Utc;
use gpui::{
    Bounds, Context, Entity, EntityInputHandler, KeyDownEvent, Keystroke, Modifiers, Render,
    ScrollDelta, ScrollEvent, ScrollSource, Styled, TestAppContext, TouchPhase, VisualTestContext,
    Window, WindowHandle, div, point, prelude::*, px,
};
use soxu_protocol::{
    AgentCapabilityDescriptor, ComposerChipKind, ModelDescriptor, PermissionLevel,
    PermissionOptionMeta, PermissionTone, QueuedMessageItem, SessionSummary, SessionTarget,
    ThinkingEffort, WorkspaceBucket,
};

use super::keys::{ctrl_enter_stroke, ctrl_shift_enter_stroke, interrupt_enter_stroke};
use super::overlays::place_overlay;
use super::support;
use super::*;
use crate::composer::keys::KeyStroke;
use crate::i18n::composer_text as copy;

/// 建立带一个空闲会话且已连接的真实输入舱窗口。
fn open_composer(cx: &mut TestAppContext) -> WindowHandle<ComposerView> {
    init_test_app(cx);
    let handle = cx.add_window(ComposerView::new);
    handle
        .update(cx, seed_active_session)
        .expect("测试窗口应可更新");
    handle
}

/// 建立指定视口尺寸的真实输入舱窗口（实窗几何回归专用）。
fn open_composer_at(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> WindowHandle<ComposerView> {
    init_test_app(cx);
    let handle = cx.open_window(gpui::size(px(width), px(height)), ComposerView::new);
    handle
        .update(cx, seed_active_session)
        .expect("测试窗口应可更新");
    handle
}

/// 注入全局主题、绑定与按键环境。
fn init_test_app(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        init_autocomplete_keys(cx);
    });
}

/// 注入一个空闲会话并把输入舱置为已连接。
fn seed_active_session(
    view: &mut ComposerView,
    window: &mut Window,
    cx: &mut gpui::Context<ComposerView>,
) {
    let summary = SessionSummary {
        session_id: "s1".to_owned(),
        target: SessionTarget::QuickChat {
            chat_id: "chat-1".to_owned(),
        },
        title: "测试会话".to_owned(),
        agent_id: "codex".to_owned(),
        model_id: "gpt-6.2-sol".to_owned(),
        thinking: None,
        permission: PermissionLevel::default(),
        lifecycle: TurnLifecycleState::Idle,
        bucket: WorkspaceBucket::Done,
        archived: false,
        native_session_id: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    view.update_session(&summary, cx);
    view.set_active_session(Some("s1"), window, cx);
    view.set_connected(true, cx);
}

fn agent(id: &str, installed: bool, live_steer: bool) -> AgentCapabilityDescriptor {
    AgentCapabilityDescriptor {
        agent_id: id.to_owned(),
        display_name: id.to_owned(),
        binary_name: id.to_owned(),
        installed,
        version: None,
        supported_models: vec!["gpt-6.2-sol".to_owned()],
        permissions: vec![
            PermissionOptionMeta {
                id: PermissionLevel::Ask,
                label: "询问执行".to_owned(),
                description: String::new(),
                tone: PermissionTone::Accent,
            },
            PermissionOptionMeta {
                id: PermissionLevel::AutoEdit,
                label: "自动编辑".to_owned(),
                description: String::new(),
                tone: PermissionTone::Warning,
            },
        ],
        supports_thinking: true,
        supports_live_steer: live_steer,
    }
}

fn model(options: Vec<ThinkingEffort>) -> ModelDescriptor {
    ModelDescriptor {
        model_id: "gpt-6.2-sol".to_owned(),
        display_name: "GPT-6.2 Sol".to_owned(),
        tier: "frontier".to_owned(),
        note: String::new(),
        context_window_limit: 200_000,
        thinking_options: options,
        native_direct_only_agent: None,
    }
}

fn queued(queue_id: &str) -> QueuedMessageItem {
    QueuedMessageItem {
        queue_id: queue_id.to_owned(),
        session_id: "s1".to_owned(),
        text: format!("任务 {queue_id}"),
        chips: vec![ComposerChip {
            id: format!("chip-{queue_id}"),
            kind: ComposerChipKind::File,
            label: "main.rs".to_owned(),
            path_or_ref: Some("src/main.rs".to_owned()),
            target_agent: None,
            target_model: None,
            target_thinking: None,
        }],
        behavior: ActiveTurnBehavior::Queue,
        created_at: Utc::now(),
    }
}

type EventLog = Rc<RefCell<Vec<ComposerEvent>>>;

/// 订阅输入舱事件（不吞掉原事件，仅旁路记录）。
fn capture_events(handle: &WindowHandle<ComposerView>, cx: &mut TestAppContext) -> EventLog {
    let events: EventLog = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&events);
    handle
        .update(cx, |_view, _window, cx| {
            cx.subscribe_self(move |_, event: &ComposerEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        })
        .expect("测试窗口应可更新");
    events
}

#[gpui::test]
fn connection_state_tracks_disconnect_and_reconnect(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    handle
        .update(cx, |view, _window, cx| {
            assert!(view.connected());
            view.set_connected(false, cx);
            assert!(!view.connected());
            view.set_connected(true, cx);
            assert!(view.connected());
        })
        .expect("测试窗口应可更新");
    cx.run_until_parked();
}

#[gpui::test]
fn disconnected_banner_renders_and_disappears_on_reconnect(cx: &mut TestAppContext) {
    const BANNER: &str = "composer-disconnected";
    let handle = open_composer(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    visual.run_until_parked();
    assert!(visual.debug_bounds(BANNER).is_none());

    handle
        .update(visual, |view, _, cx| view.set_connected(false, cx))
        .expect("模拟断线");
    visual.run_until_parked();
    composer_bounds(visual, BANNER);

    handle
        .update(visual, |view, _, cx| view.set_connected(true, cx))
        .expect("模拟恢复连接");
    visual.run_until_parked();
    assert!(visual.debug_bounds(BANNER).is_none());
}

#[gpui::test]
fn sessionless_submit_checks_connection_and_keeps_draft(cx: &mut TestAppContext) {
    let handle = cx.add_window(ComposerView::new);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, window, cx| {
            view.set_allow_quick_chat_submit(true, cx);
            view.set_connected(true, cx);
            view.on_input_press_enter(false, false, window, cx);
        })
        .expect("测试窗口应可更新");
    assert!(events.borrow().is_empty());

    handle
        .update(cx, |view, window, cx| {
            view.editor_entity().update(cx, |editor, cx| {
                editor.set_value("first message", window, cx)
            });
            view.add_path_chips(ComposerChipKind::File, &["main.rs".into()], cx);
            view.set_connected(false, cx);
            view.on_input_press_enter(false, false, window, cx);
        })
        .expect("测试窗口应可更新");
    assert!(matches!(
        events.borrow().as_slice(),
        [ComposerEvent::OfflineNotice { .. }]
    ));
    events.borrow_mut().clear();

    handle
        .update(cx, |view, window, cx| {
            view.set_connected(true, cx);
            view.on_input_press_enter(false, false, window, cx);
            assert_eq!(view.draft_text(cx), "first message");
            assert_eq!(view.current_chips().len(), 1);
        })
        .expect("测试窗口应可更新");
    assert!(matches!(
        events.borrow().as_slice(),
        [ComposerEvent::SubmitQuickChat { text, chips }]
            if text == "first message" && chips.len() == 1 && chips[0].label == "main.rs"
    ));
}

/// 真实 `EntityInputHandler` 组合期标记（等价于平台 IME 开始选词）。
fn begin_composition(
    view: &mut ComposerView,
    text: &str,
    window: &mut Window,
    cx: &mut Context<ComposerView>,
) {
    let editor = view.editor_entity();
    let len = text.encode_utf16().count();
    editor.update(cx, |editor, cx| {
        EntityInputHandler::replace_and_mark_text_in_range(
            editor,
            None,
            text,
            Some(len..len),
            window,
            cx,
        );
    });
}

fn finish_composition(
    view: &mut ComposerView,
    window: &mut Window,
    cx: &mut Context<ComposerView>,
) {
    let editor = view.editor_entity();
    editor.update(cx, |editor, cx| {
        EntityInputHandler::unmark_text(editor, window, cx);
    });
}

fn composition_active(
    view: &mut ComposerView,
    window: &mut Window,
    cx: &mut Context<ComposerView>,
) -> bool {
    let editor = view.editor_entity();
    editor.update(cx, |editor, cx| {
        EntityInputHandler::marked_text_range(editor, window, cx).is_some()
    })
}

fn inline_status(view: &ComposerView) -> Option<String> {
    view.inline_status
        .as_ref()
        .map(|(_, message)| message.clone())
}

#[gpui::test]
fn autocomplete_actions_preserve_ime_preedit_until_commit(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    handle
        .update(cx, |view, window, cx| {
            view.editor_entity().update(cx, |editor, cx| {
                editor.set_value("/", window, cx);
                editor.focus_handle(cx).focus(window, cx);
            });
            begin_composition(view, "pl", window, cx);
            view.autocomplete = Some(crate::composer::Autocomplete {
                kind: crate::composer::AutocompleteKind::Slash,
                query: "pl".to_owned(),
                selected: 0,
                rows: vec![
                    ("/plan".to_owned(), String::new()),
                    ("/review".to_owned(), String::new()),
                ],
                targets: Vec::new(),
            });
            cx.notify();
        })
        .expect("测试窗口应可更新");
    cx.run_until_parked();
    let window = handle.into();
    cx.dispatch_action(window, ConfirmEntry);
    cx.dispatch_action(window, SelectNextEntry);
    cx.dispatch_action(window, DismissMenu);
    cx.simulate_keystrokes(window, "enter down tab escape");
    handle
        .update(cx, |view, window, cx| {
            assert_eq!(view.draft_text(cx), "/pl");
            assert_eq!(
                view.editor_entity().read(cx).marked_text_range(cx),
                Some(1..3)
            );
            assert_eq!(
                view.autocomplete.as_ref().map(|auto| auto.selected),
                Some(0)
            );
            finish_composition(view, window, cx);
        })
        .expect("测试窗口应可更新");
    handle
        .update(cx, |view, _window, cx| {
            view.autocomplete = Some(crate::composer::Autocomplete {
                kind: crate::composer::AutocompleteKind::Slash,
                query: "pl".to_owned(),
                selected: 0,
                rows: vec![("/plan".to_owned(), String::new())],
                targets: Vec::new(),
            });
            cx.notify();
        })
        .expect("测试窗口应可更新");
    cx.run_until_parked();
    cx.simulate_keystrokes(window, "enter");
    handle
        .read_with(cx, |view, cx| {
            assert_eq!(view.draft_text(cx), "/plan ");
            assert!(view.autocomplete.is_none());
        })
        .expect("测试窗口应可读取");
}

#[gpui::test]
fn composition_enter_does_not_submit_on_composer_event_path(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    handle
        .update(cx, |view, window, cx| {
            begin_composition(view, "zhong", window, cx);
            assert!(composition_active(view, window, cx), "组合期标记应真实生效");
            view.on_input_press_enter(false, false, window, cx);
            assert_eq!(inline_status(view), None, "组合期 Enter 不得产生发送状态");
            assert_eq!(view.draft_text(cx), "zhong");
            assert!(
                composition_active(view, window, cx),
                "Enter 不得提前结束组合"
            );
        })
        .expect("测试窗口应可更新");
}

#[gpui::test]
fn composition_commit_then_enter_submits_on_composer_event_path(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    handle
        .update(cx, |view, window, cx| {
            begin_composition(view, "提交", window, cx);
            finish_composition(view, window, cx);
            assert!(!composition_active(view, window, cx));
            view.on_input_press_enter(false, false, window, cx);
            assert_eq!(
                inline_status(view).as_deref(),
                Some(copy::STATUS_WAITING_ACK.text())
            );
            assert_eq!(view.draft_text(cx), "提交");
        })
        .expect("测试窗口应可更新");
}

#[gpui::test]
fn composition_shift_enter_only_inserts_newline(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    handle
        .update(cx, |view, window, cx| {
            begin_composition(view, "换行", window, cx);
            view.on_input_press_enter(false, true, window, cx);
            assert_eq!(inline_status(view), None);
            assert_eq!(view.draft_text(cx), "换行");
            assert!(composition_active(view, window, cx));
        })
        .expect("测试窗口应可更新");
}

#[gpui::test]
fn composition_escape_is_not_swallowed_and_does_not_submit(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    handle
        .update(cx, |view, window, cx| {
            begin_composition(view, "取消", window, cx);
            view.menu = ComposerMenu::Plus;
            let handled = view.handle_capture_key(
                &KeyDownEvent {
                    keystroke: Keystroke::parse("escape").expect("escape 应可解析"),
                    is_held: false,
                    prefer_character_input: false,
                },
                window,
                cx,
            );
            assert!(!handled, "组合期 Esc 不应被输入舱吞掉");
            assert_eq!(view.menu, ComposerMenu::Plus, "组合期 Esc 不得关闭菜单");
            assert_eq!(inline_status(view), None);
            assert_eq!(view.draft_text(cx), "取消");
        })
        .expect("测试窗口应可更新");
}

#[test]
fn submitted_prefix_is_removed_without_losing_later_typing() {
    assert_eq!(support::strip_submitted_prefix("abc", "abc"), "");
    assert_eq!(
        support::strip_submitted_prefix("abc\n继续补充", "abc"),
        "\n继续补充"
    );
    assert_eq!(
        support::strip_submitted_prefix("完全改为另一段", "abc"),
        "完全改为另一段"
    );
}

#[test]
fn diff_stat_parser_keeps_files_and_line_counts() {
    let summary = support::parse_change_summary("3 files +47 -4");
    assert_eq!(summary.files, 3);
    assert_eq!(summary.additions, 47);
    assert_eq!(summary.deletions, 4);
    assert!(support::parse_change_summary("  ").is_empty());
}

#[test]
fn agent_completion_defaults_to_first_model_and_thinking_then_removes_token() {
    let agents = vec![agent("codex", true, true)];
    let models = vec![model(vec![ThinkingEffort::High, ThinkingEffort::Low])];
    let selection =
        support::default_handoff_selection("codex", &agents, &models).expect("应生成默认移交");
    assert_eq!(selection.target_agent, "codex");
    assert_eq!(selection.target_model, "gpt-6.2-sol");
    assert_eq!(selection.target_thinking, Some(ThinkingEffort::High));
    assert_eq!(
        crate::composer::autocomplete::remove_last_token("请检查 @co"),
        "请检查 "
    );
}

#[test]
fn queue_cancel_rollback_restores_original_index_without_duplicates() {
    let mut queue = vec![queued("q1"), queued("q2"), queued("q3")];
    let removed = queue.remove(1);
    support::restore_queued_item_at(&mut queue, 1, removed.clone());
    assert_eq!(
        queue
            .iter()
            .map(|item| item.queue_id.as_str())
            .collect::<Vec<_>>(),
        vec!["q1", "q2", "q3"]
    );

    queue.push(removed);
    let retry = queued("q3");
    queue.pop();
    support::restore_queued_item_at(&mut queue, usize::MAX, retry);
    assert_eq!(queue.iter().filter(|item| item.queue_id == "q3").count(), 1);
    assert_eq!(queue.last().map(|item| item.queue_id.as_str()), Some("q3"));
}

#[test]
fn promote_rollback_replaces_the_whole_authoritative_queue() {
    let mut queue = vec![queued("q1"), queued("q2")];
    support::replace_queue_snapshot(&mut queue, vec![queued("q2")]);
    assert_eq!(
        queue
            .iter()
            .map(|item| item.queue_id.as_str())
            .collect::<Vec<_>>(),
        vec!["q2"]
    );
}

#[gpui::test]
fn draft_flush_emits_snapshot_and_drops_stale_generations(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, window, cx| {
            view.agents = vec![agent("codex", true, true)];
            view.models = vec![model(vec![ThinkingEffort::High])];
            view.on_text_changed("第一版".to_owned(), window, cx);
            assert_eq!(view.draft_generation(), 1);
            // 旧代次回执必须被丢弃，绝不覆盖更新后的草稿。
            view.flush_draft(0, cx);
            assert!(
                !events
                    .borrow()
                    .iter()
                    .any(|event| matches!(event, ComposerEvent::SaveDraft(_))),
                "过期代次不得落盘"
            );
            view.on_text_changed("第二版".to_owned(), window, cx);
            assert_eq!(view.draft_generation(), 2);
            view.flush_draft(2, cx);
            assert!(!view.draft.pending(), "落盘后待写标记必须清空");
        })
        .expect("测试窗口应可更新");
    let drafts = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            ComposerEvent::SaveDraft(snapshot) => Some(snapshot.clone()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(drafts.len(), 1, "只有最新代次落盘一次");
    assert_eq!(drafts[0].text, "第二版");
    assert_eq!(drafts[0].generation, 2);
    assert_eq!(drafts[0].session_id, "s1");
}

#[gpui::test]
fn queue_withdraw_emits_cancel_and_reports_status(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, _window, cx| {
            view.agents = vec![agent("codex", true, true)];
            view.update_queue("s1", vec![queued("q1"), queued("q2")], cx);
            view.cancel_queued("s1", "q2", false, cx);
            assert_eq!(view.queue_texts("s1"), vec!["任务 q1".to_owned()]);
            assert_eq!(
                inline_status(view).as_deref(),
                Some(copy::STATUS_WITHDRAW_REQUESTED.text())
            );
        })
        .expect("测试窗口应可更新");
    assert!(matches!(
        events.borrow().as_slice(),
        [ComposerEvent::CancelQueued { queue_id, index, refill, .. }]
            if queue_id == "q2" && *index == 1 && !refill
    ));
}

#[gpui::test]
fn promote_queued_uses_steer_and_drops_item_locally(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, _window, cx| {
            view.agents = vec![agent("codex", true, true)];
            view.update_queue("s1", vec![queued("q1")], cx);
            view.promote_queued("s1", "q1", cx);
            assert!(view.queue_texts("s1").is_empty());
        })
        .expect("测试窗口应可更新");
    assert!(matches!(
        events.borrow().as_slice(),
        [ComposerEvent::PromoteQueued { behavior, queue, .. }]
            if *behavior == ActiveTurnBehavior::Steer && queue.len() == 1
    ));
}

#[gpui::test]
fn picker_switch_reconciles_thinking_and_records_lost_controls(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, _window, cx| {
            view.agents = vec![agent("codex", true, true)];
            view.models = vec![model(vec![ThinkingEffort::Medium])];
            if let Some(session) = view.current_session_mut() {
                session.thinking = Some(ThinkingEffort::Xhigh);
            }
            view.apply_picker(
                "codex".to_owned(),
                "gpt-6.2-sol".to_owned(),
                Some(ThinkingEffort::Xhigh),
                cx,
            );
            assert_eq!(
                view.current_session().and_then(|session| session.thinking),
                Some(ThinkingEffort::Medium),
                "不支持的思考档位必须回退到模型默认"
            );
            let hint = view
                .lost_controls
                .as_ref()
                .expect("应产生 lost-controls 提示");
            assert!(hint.message().contains("思考"));
        })
        .expect("测试窗口应可更新");
    assert!(matches!(
        events.borrow().as_slice(),
        [ComposerEvent::SwitchPermission { agent_id, model_id, .. }]
            if agent_id == "codex" && model_id == "gpt-6.2-sol"
    ));
}

#[gpui::test]
fn lost_controls_timer_repaints_without_input_and_restarts_on_replacement(cx: &mut TestAppContext) {
    use crate::composer::picker::LOST_CONTROLS_HINT;

    const HINT: &str = "composer-lost-controls";
    let handle = open_composer(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    let composer_id = handle
        .update(visual, |_, _, cx| cx.entity_id())
        .expect("读取输入舱实体编号");
    let apply_picker = |visual: &mut VisualTestContext, effort| {
        handle
            .update(visual, |view, _, cx| {
                view.agents = vec![agent("codex", true, true)];
                view.models = vec![model(vec![ThinkingEffort::Medium])];
                view.apply_picker(
                    "codex".to_owned(),
                    "gpt-6.2-sol".to_owned(),
                    Some(effort),
                    cx,
                );
            })
            .expect("切换至不支持原思考档位的模型");
        visual.run_until_parked();
        composer_bounds(visual, HINT);
    };

    apply_picker(visual, ThinkingEffort::Xhigh);
    let visible_renders = soxu_ui::redraw::renders(composer_id);
    visual.background_executor.advance_clock(LOST_CONTROLS_HINT);
    visual.run_until_parked();
    assert!(soxu_ui::redraw::renders(composer_id) > visible_renders);
    assert!(visual.debug_bounds(HINT).is_none(), "到期须自动重绘");

    let half = LOST_CONTROLS_HINT / 2;
    apply_picker(visual, ThinkingEffort::Xhigh);
    visual.background_executor.advance_clock(half);
    apply_picker(visual, ThinkingEffort::Low);
    let replacement_renders = soxu_ui::redraw::renders(composer_id);
    visual.background_executor.advance_clock(half);
    visual.run_until_parked();
    assert_eq!(soxu_ui::redraw::renders(composer_id), replacement_renders);
    composer_bounds(visual, HINT);

    visual.background_executor.advance_clock(half);
    visual.run_until_parked();
    assert!(visual.debug_bounds(HINT).is_none(), "新提示应独立计时");
    handle
        .read_with(visual, |view, _| assert!(view.lost_controls_task.is_none()))
        .expect("到期回调应释放任务");

    apply_picker(visual, ThinkingEffort::Xhigh);
    handle
        .update(visual, |view, window, cx| {
            view.set_active_session(None, window, cx);
            assert!(view.lost_controls_task.is_none());
        })
        .expect("离开当前会话应取消提示任务");
    visual.run_until_parked();
    assert!(visual.debug_bounds(HINT).is_none());
}

#[gpui::test]
fn append_quote_inserts_reference_block_into_draft(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    handle
        .update(cx, |view, window, cx| {
            view.editor_entity()
                .update(cx, |editor, cx| editor.set_value("先看这里", window, cx));
            view.append_quote("let x = 1;\nlet y = 2;", window, cx);
            assert_eq!(
                view.draft_text(cx),
                "先看这里\n> let x = 1;\n> let y = 2;\n"
            );
        })
        .expect("测试窗口应可更新");
}

#[gpui::test]
fn empty_draft_never_emits_submit(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, window, cx| {
            view.on_input_press_enter(false, false, window, cx);
        })
        .expect("测试窗口应可更新");
    assert!(events.borrow().is_empty(), "空草稿不得提交");
}

#[test]
fn permission_rollback_only_when_the_requested_level_is_still_current() {
    let mut permission = PermissionState::for_agent(vec![
        PermissionLevel::Ask,
        PermissionLevel::ReadOnly,
        PermissionLevel::AutoEdit,
    ]);
    permission.try_set(PermissionLevel::ReadOnly);
    support::rollback_permission_if_unchanged(
        &mut permission,
        PermissionLevel::ReadOnly,
        PermissionLevel::Ask,
    );
    assert_eq!(permission.current(), PermissionLevel::Ask);

    // 用户已继续切换到其它档位后，旧请求失败不得覆盖新选择。
    permission.try_set(PermissionLevel::AutoEdit);
    support::rollback_permission_if_unchanged(
        &mut permission,
        PermissionLevel::Ask,
        PermissionLevel::ReadOnly,
    );
    assert_eq!(permission.current(), PermissionLevel::AutoEdit);
}

/// 输入器为 `Ctrl+Enter` 补发的 `PressEnter(secondary=true)` 不得二次提交。
#[gpui::test]
fn secondary_press_enter_is_not_submitted_twice(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    handle
        .update(cx, |view, window, cx| {
            view.editor_entity().update(cx, |editor, cx| {
                editor.set_value("去重验证", window, cx);
            });
            view.on_input_press_enter(true, false, window, cx);
            assert_eq!(
                inline_status(view),
                None,
                "Ctrl+Enter 只由捕获层提交一次，输入器事件必须丢弃"
            );
            assert_eq!(view.draft_text(cx), "去重验证");
        })
        .expect("测试窗口应可更新");
}

#[gpui::test]
fn ctrl_enter_is_recognized_as_steer_without_shift_or_alt(cx: &mut TestAppContext) {
    cx.update(|cx| {
        for (chord, enabled) in [
            ("ctrl-enter", !cx.platform_info().is_mac()),
            ("cmd-enter", cx.platform_info().is_mac()),
        ] {
            assert_eq!(
                ctrl_enter_stroke(&gpui::Keystroke::parse(chord).expect("组合键应可解析"), cx),
                enabled.then(KeyStroke::ctrl_enter),
                "{chord} 应映射为热纠偏"
            );
        }
        for chord in [
            "enter",
            "shift-enter",
            "ctrl-shift-enter",
            "alt-enter",
            "ctrl-alt-enter",
        ] {
            assert_eq!(
                ctrl_enter_stroke(
                    &gpui::Keystroke::parse(chord).expect("测试键位应可解析"),
                    cx
                ),
                None,
                "{chord} 不应被当作 Ctrl+Enter"
            );
        }
    });
}

#[test]
fn alt_enter_is_recognized_only_without_other_modifiers() {
    assert_eq!(
        interrupt_enter_stroke(&gpui::Keystroke::parse("alt-enter").expect("Alt+Enter 应可解析")),
        Some(KeyStroke::alt_enter())
    );
    for keystroke in [
        "enter",
        "shift-alt-enter",
        "ctrl-alt-enter",
        "cmd-alt-enter",
    ] {
        assert_eq!(
            interrupt_enter_stroke(&gpui::Keystroke::parse(keystroke).expect("测试键位应可解析")),
            None,
            "{keystroke} 不应走 Alt+Enter 捕获路径"
        );
    }
}

#[gpui::test]
fn ctrl_shift_enter_is_recognized_only_with_primary_and_shift(cx: &mut TestAppContext) {
    cx.update(|cx| {
        for (keystroke, enabled) in [
            ("ctrl-shift-enter", !cx.platform_info().is_mac()),
            ("cmd-shift-enter", cx.platform_info().is_mac()),
        ] {
            assert_eq!(
                ctrl_shift_enter_stroke(
                    &gpui::Keystroke::parse(keystroke).expect("测试键位应可解析"),
                    cx,
                ),
                enabled.then(KeyStroke::ctrl_shift_enter),
                "{keystroke} 应走 Ctrl/Cmd+Shift+Enter 捕获路径"
            );
        }
        for keystroke in [
            "enter",
            "shift-enter",
            "ctrl-enter",
            "cmd-enter",
            "ctrl-alt-shift-enter",
            "cmd-alt-shift-enter",
        ] {
            assert_eq!(
                ctrl_shift_enter_stroke(
                    &gpui::Keystroke::parse(keystroke).expect("测试键位应可解析"),
                    cx,
                ),
                None,
                "{keystroke} 不应走 Ctrl/Cmd+Shift+Enter 捕获路径"
            );
        }
    });
}

/// 路径身份矩阵：工作区会话与快速对话的草稿目标不同（期望异），
/// 同一会话重进恢复同一目标（期望同）；恢复路径不做同步 `fs::stat`。
#[gpui::test]
fn draft_targets_are_isolated_between_workspace_and_quick_chat(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let drafts: EventLog = Rc::new(RefCell::new(Vec::new()));
    let sink = Rc::clone(&drafts);
    handle
        .update(cx, |view, _window, cx| {
            cx.subscribe_self(move |_, event: &ComposerEvent, _| {
                if let ComposerEvent::SaveDraft(_) = event {
                    sink.borrow_mut().push(event.clone());
                }
            })
            .detach();
            let workspace = SessionSummary {
                session_id: "s2".to_owned(),
                target: SessionTarget::Workspace {
                    workspace_id: "w-42".to_owned(),
                },
                title: "工作区会话".to_owned(),
                agent_id: "codex".to_owned(),
                model_id: "gpt-6.2-sol".to_owned(),
                thinking: None,
                permission: PermissionLevel::default(),
                lifecycle: TurnLifecycleState::Idle,
                bucket: WorkspaceBucket::Done,
                archived: false,
                native_session_id: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            };
            view.update_session(&workspace, cx);
            assert_eq!(
                view.sessions[&"s1".to_owned()].target,
                Some(SessionTarget::QuickChat {
                    chat_id: "chat-1".to_owned()
                })
            );
            assert_eq!(
                view.sessions[&"s2".to_owned()].target,
                Some(SessionTarget::Workspace {
                    workspace_id: "w-42".to_owned()
                })
            );
        })
        .expect("测试窗口应可更新");

    let targets: Vec<SessionTarget> = vec![
        SessionTarget::Workspace {
            workspace_id: "w-42".to_owned(),
        },
        SessionTarget::QuickChat {
            chat_id: "chat-1".to_owned(),
        },
    ];
    for (session_id, expected) in [("s2", &targets[0]), ("s1", &targets[1])] {
        handle
            .update(cx, |view, _window, cx| {
                view.set_active_session(Some(session_id), _window, cx);
            })
            .expect("测试窗口应可更新");
        handle
            .update(cx, |view, window, cx| {
                view.on_text_changed(format!("草稿 {session_id}"), window, cx);
                let generation = view.draft_generation();
                view.flush_draft(generation, cx);
            })
            .expect("测试窗口应可更新");
        let snapshots = drafts.borrow();
        let snapshot = snapshots
            .iter()
            .rev()
            .find_map(|event| match event {
                ComposerEvent::SaveDraft(snapshot) => Some(snapshot.clone()),
                _ => None,
            })
            .expect("每次落盘都必须携带草稿快照");
        assert_eq!(&snapshot.target, expected, "{session_id} 的落盘目标不符");
        assert_eq!(snapshot.session_id, session_id);
    }
    let targets_seen: Vec<SessionTarget> = drafts
        .borrow()
        .iter()
        .filter_map(|event| match event {
            ComposerEvent::SaveDraft(snapshot) => Some(snapshot.target.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        targets_seen.len(),
        2,
        "两个会话各落盘一次（同一会话重进不得重复落盘）"
    );
    assert_ne!(targets_seen[0], targets_seen[1], "两种目标身份必须不同");
}

#[gpui::test]
fn hash_hint_survives_offline_enter_and_closes_on_submit(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, window, cx| {
            seed_submit_draft(view, "#文", window, cx);
            view.focus_editor(window, cx);
            view.set_connected(false, cx);
        })
        .expect("测试窗口应可更新");
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    visual.run_until_parked();
    composer_bounds(visual, "composer-autocomplete-surface");
    visual.simulate_keystrokes("enter");
    assert!(matches!(
        events.borrow().as_slice(),
        [
            ComposerEvent::SymbolQuery { query: Some(query) },
            ComposerEvent::OfflineNotice { .. }
        ] if query == "文"
    ));
    composer_bounds(visual, "composer-autocomplete-surface");

    handle
        .update(visual, |view, _, cx| view.set_connected(true, cx))
        .expect("模拟恢复连接");
    visual.run_until_parked();
    visual.simulate_keystrokes("enter");
    assert!(matches!(
        events.borrow().as_slice(),
        [
            ComposerEvent::SymbolQuery { query: Some(query) },
            ComposerEvent::OfflineNotice { .. },
            ComposerEvent::Submit { text, .. }
        ] if query == "文" && text == "#文"
    ));
    assert!(
        visual
            .debug_bounds("composer-autocomplete-surface")
            .is_none()
    );
    handle
        .read_with(visual, |view, cx| assert_eq!(view.draft_text(cx), "#文"))
        .expect("回执前保留草稿");
}

fn seed_submit_draft(
    view: &mut ComposerView,
    text: &str,
    window: &mut Window,
    cx: &mut Context<ComposerView>,
) {
    view.editor_entity()
        .update(cx, |editor, cx| editor.set_value(text, window, cx));
    view.on_text_changed(text.to_owned(), window, cx);
}

#[gpui::test]
fn send_button_clears_autocomplete_only_when_composer_owns_submission(cx: &mut TestAppContext) {
    for quick_chat in [false, true] {
        let handle = open_composer(cx);
        let events = capture_events(&handle, cx);
        handle
            .update(cx, |view, window, cx| {
                if quick_chat {
                    view.set_active_session(None, window, cx);
                    view.set_allow_quick_chat_submit(true, cx);
                }
                seed_submit_draft(view, "/plan", window, cx);
            })
            .expect("输入带有可选补全的草稿");
        let visual = VisualTestContext::from_window(*handle, cx).into_mut();
        settle_frames(visual);
        composer_bounds(visual, "composer-autocomplete-surface");
        click_selector(visual, "composer-send");
        assert!(matches!(
            (quick_chat, events.borrow().as_slice()),
            (false, [ComposerEvent::Submit { text, .. }])
                | (true, [ComposerEvent::SubmitQuickChat { text, .. }]) if text == "/plan"
        ));
        assert_eq!(
            visual
                .debug_bounds("composer-autocomplete-surface")
                .is_some(),
            quick_chat,
            "快速对话补全应等宿主受理后才关闭"
        );
    }
}

#[gpui::test]
fn submit_ack_clears_autocomplete_with_submitted_draft(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    for quick_chat in [false, true] {
        handle
            .update(cx, |view, window, cx| {
                if quick_chat {
                    view.set_active_session(None, window, cx);
                }
                for (current, submitted, remaining, query) in [
                    ("#文", "#旧稿", "#文", Some("#文")),
                    ("#文", "#文", "", None),
                    ("#文", "#", "文", None),
                    ("旧稿/pl", "旧稿", "/pl", Some("/pl")),
                ] {
                    seed_submit_draft(view, current, window, cx);
                    if quick_chat {
                        view.quick_chat_submit_succeeded(submitted, &[], window, cx);
                    } else {
                        view.submit_succeeded("s1", submitted, &[], window, cx);
                    }
                    assert_eq!(view.draft_text(cx), remaining);
                    assert_eq!(
                        view.autocomplete.as_ref().map(|auto| auto.query.as_str()),
                        query
                    );
                }
            })
            .expect("提交成功回执应清理已发送草稿及其补全");
    }
}

fn open_composer_with_submission_in_flight(
    cx: &mut TestAppContext,
    quick_chat: bool,
) -> (WindowHandle<ComposerView>, EventLog) {
    let handle = open_composer(cx);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, window, cx| {
            if quick_chat {
                view.set_active_session(None, window, cx);
                view.set_allow_quick_chat_submit(true, cx);
            }
            let mut unavailable = agent("pi", true, false);
            unavailable.supported_models.clear();
            view.agents = vec![unavailable, agent("codex", true, false)];
            view.focus_editor(window, cx);
        })
        .expect("聚焦输入舱");
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    visual.run_until_parked();
    visual.simulate_input("旧稿");
    visual.simulate_keystrokes("enter");
    assert!(matches!(
        (quick_chat, events.borrow().as_slice()),
        (false, [ComposerEvent::Submit { text, .. }])
            | (true, [ComposerEvent::SubmitQuickChat { text, .. }]) if text == "旧稿"
    ));
    (handle, events)
}

fn acknowledge_old_draft(
    handle: WindowHandle<ComposerView>,
    visual: &mut VisualTestContext,
    quick_chat: bool,
    remaining: &str,
) {
    handle
        .update(visual, |view, window, cx| {
            assert_eq!(view.draft_text(cx), format!("旧稿{remaining}"));
            if quick_chat {
                view.quick_chat_submit_succeeded("旧稿", &[], window, cx);
            } else {
                view.submit_succeeded("s1", "旧稿", &[], window, cx);
            }
            assert_eq!(view.draft_text(cx), remaining);
        })
        .expect("处理迟到回执");
    visual.run_until_parked();
}

fn exercise_late_ack_preserves_new_autocomplete(cx: &mut TestAppContext, quick_chat: bool) {
    let (handle, events) = open_composer_with_submission_in_flight(cx, quick_chat);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    visual.simulate_input("\n/pl");
    composer_bounds(visual, "composer-autocomplete-surface");
    acknowledge_old_draft(handle, visual, quick_chat, "\n/pl");
    handle
        .read_with(visual, |view, _| {
            assert_eq!(
                view.autocomplete.as_ref().map(|auto| auto.query.as_str()),
                Some("/pl"),
                "迟到回执不得清除新补全"
            );
        })
        .expect("读取剩余草稿的补全");
    composer_bounds(visual, "composer-autocomplete-surface");
    visual.simulate_keystrokes("enter");
    handle
        .read_with(visual, |view, cx| {
            assert_eq!(view.draft_text(cx), "\n/plan ")
        })
        .expect("回车确认候选");
    assert_eq!(events.borrow().len(), 1, "确认候选不得再次发送");
}

#[gpui::test]
fn session_late_ack_preserves_new_autocomplete(cx: &mut TestAppContext) {
    exercise_late_ack_preserves_new_autocomplete(cx, false);
}

#[gpui::test]
fn quick_chat_late_ack_preserves_new_autocomplete(cx: &mut TestAppContext) {
    exercise_late_ack_preserves_new_autocomplete(cx, true);
}

#[gpui::test]
fn late_ack_preserves_autocomplete_selection(cx: &mut TestAppContext) {
    let confirmed_candidates = [false, true].map(|quick_chat| {
        let (handle, events) = open_composer_with_submission_in_flight(cx, quick_chat);
        let visual = VisualTestContext::from_window(*handle, cx).into_mut();
        visual.simulate_input("\n@");
        composer_bounds(visual, "composer-autocomplete-surface");
        visual.simulate_keystrokes("down");
        handle
            .read_with(visual, |view, _| {
                assert_eq!(
                    view.autocomplete
                        .as_ref()
                        .and_then(Autocomplete::selected_value),
                    Some("codex")
                );
            })
            .expect("方向键选中第二项");
        acknowledge_old_draft(handle, visual, quick_chat, "\n@");
        composer_bounds(visual, "composer-autocomplete-surface");
        let selected = handle
            .read_with(visual, |view, _| {
                view.autocomplete
                    .as_ref()
                    .and_then(Autocomplete::selected_value)
                    .map(str::to_owned)
            })
            .expect("读取回执后的高亮项");
        visual.simulate_keystrokes("enter");
        assert_eq!(events.borrow().len(), 1, "确认候选不得再次发送");
        let (draft, handoff) = handle
            .read_with(visual, |view, cx| {
                let handoff = view.current_session().and_then(|session| {
                    session
                        .state
                        .handoff
                        .selection()
                        .map(|selection| selection.target_agent.clone())
                });
                (view.draft_text(cx), handoff)
            })
            .expect("读取确认候选后的草稿和移交目标");
        (selected, draft, handoff)
    });
    assert_eq!(
        confirmed_candidates,
        [
            (
                Some("codex".to_owned()),
                "\n".to_owned(),
                Some("codex".to_owned())
            ),
            (Some("codex".to_owned()), "\n".to_owned(), None),
        ],
        "普通会话和快速对话都应确认有可用模型的第二项，而非保留未替换的 @"
    );
}

#[gpui::test]
fn late_ack_preserves_autocomplete_dismissal(cx: &mut TestAppContext) {
    let stays_closed = [false, true].map(|quick_chat| {
        let (handle, _events) = open_composer_with_submission_in_flight(cx, quick_chat);
        let visual = VisualTestContext::from_window(*handle, cx).into_mut();
        visual.simulate_input("\n@");
        composer_bounds(visual, "composer-autocomplete-surface");
        visual.simulate_keystrokes("escape");
        assert!(
            visual
                .debug_bounds("composer-autocomplete-surface")
                .is_none()
        );
        acknowledge_old_draft(handle, visual, quick_chat, "\n@");
        let autocomplete_cleared = handle
            .read_with(visual, |view, _| view.autocomplete.is_none())
            .expect("读取 Esc 关闭后的补全状态");
        autocomplete_cleared
            && visual
                .debug_bounds("composer-autocomplete-surface")
                .is_none()
    });
    assert_eq!(stays_closed, [true, true], "迟到回执不得重开已关闭的浮层");
}

/// 把窗口推进到几何稳定的一帧：文本块与控件需要完成宽度测量。
fn settle_frames(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

/// 实际输入舱宽度由并排栏或抽屉布局决定，而不是由测试窗口宽度代替。
fn open_composer_with_content_width(
    cx: &mut TestAppContext,
    width: f32,
) -> WindowHandle<ComposerView> {
    use crate::composer::metrics::{CANVAS_GUTTER_PX, ComposerGeometry};
    let (viewport, height) = if width == 760.0 {
        (800.0, 480.0)
    } else {
        (1120.0, 591.0)
    };
    let sidebar = 260.0;
    let inspector = (viewport - sidebar - 2.0 * CANVAS_GUTTER_PX - width).max(0.0);
    let handle = open_composer_at(cx, viewport, height);
    let plan = crate::layout::LayoutPlan::for_width(viewport);
    let geometry = ComposerGeometry::new(viewport, &plan, sidebar, inspector);
    assert_eq!(geometry.content_width, width);
    handle
        .update(cx, |view, _, cx| view.sync_geometry(geometry, cx))
        .expect("模拟宿主传入同步几何");
    handle
}

const COMPOSER_HIT_TARGETS: [&str; 8] = [
    "composer-plus",
    "composer-permission",
    "composer-handoff",
    "composer-picker",
    "composer-mode-steer",
    "composer-mode-queue",
    "composer-mode-interrupt",
    "composer-send",
];

fn composer_bounds(visual: &mut VisualTestContext, id: &'static str) -> Bounds<gpui::Pixels> {
    let bounds = visual
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("缺少 {id}"));
    assert!(
        bounds.size.width > px(0.0) && bounds.size.height > px(0.0),
        "{id}: {bounds:?}"
    );
    bounds
}

fn assert_contained(child: Bounds<gpui::Pixels>, parent: Bounds<gpui::Pixels>) {
    assert!(
        child.left() >= parent.left()
            && child.right() <= parent.right()
            && child.top() >= parent.top()
            && child.bottom() <= parent.bottom(),
        "{child:?} 越出 {parent:?}"
    );
}

#[gpui::test]
fn composer_controls_fit_real_content_width_with_long_and_empty_models(cx: &mut TestAppContext) {
    for locale in ["zh-CN", "en-US", "zh-TW"] {
        crate::i18n::set_runtime_locale(locale);
        for width in [348.0, 448.0, 540.0, 760.0] {
            let handle = open_composer_with_content_width(cx, width);
            let visual = VisualTestContext::from_window(*handle, cx).into_mut();
            for empty in [false, true] {
                handle
                    .update(cx, |view, _, cx| {
                        let mut descriptor = model(Vec::new());
                        descriptor.display_name = "Long named model / 超長模型名稱 ".repeat(12);
                        view.current_session_mut().expect("当前会话").model_id = if empty {
                            String::new()
                        } else {
                            descriptor.model_id.clone()
                        };
                        view.models = if empty { Vec::new() } else { vec![descriptor] };
                        cx.notify();
                    })
                    .expect("更新当前模型");
                settle_frames(visual);
                let frame = composer_bounds(visual, "composer-frame");
                assert_eq!(frame.size.width, px(width));
                let row = composer_bounds(visual, "composer-control-row");
                let buttons = COMPOSER_HIT_TARGETS.map(|id| composer_bounds(visual, id));
                for button in buttons {
                    assert_contained(button, row);
                }
                assert!(
                    buttons
                        .windows(2)
                        .all(|pair| pair[0].right() <= pair[1].left()),
                    "{locale} {width}px empty={empty}: {buttons:?}"
                );
                assert_eq!(
                    buttons[0].size.width,
                    px(crate::composer::spec::CONTROL_HEIGHT_PX)
                );
                for (control, id, shown) in [
                    (buttons[1], "composer-permission-label", width >= 500.0),
                    (buttons[2], "composer-handoff-label", width >= 600.0),
                ] {
                    if shown {
                        assert_contained(composer_bounds(visual, id), control);
                    } else {
                        assert!(visual.debug_bounds(id).is_none());
                        assert_eq!(
                            control.size.width,
                            px(crate::composer::spec::CONTROL_HEIGHT_PX)
                        );
                    }
                }
                let picker = buttons[3];
                let icon = composer_bounds(visual, "composer-picker-icon");
                let text = composer_bounds(visual, "composer-picker-label");
                let arrow = composer_bounds(visual, "composer-picker-chevron");
                for part in [icon, text, arrow] {
                    assert_contained(part, picker);
                }
                assert_eq!(icon.size.width, px(crate::composer::spec::CONTROL_ICON_PX));
                assert_eq!(arrow.size.width, px(crate::composer::spec::INLINE_ICON_PX));
                assert!(icon.right() <= text.left() && text.right() <= arrow.left());
                let hint = composer_bounds(visual, "composer-footer-hint");
                let stats = composer_bounds(visual, "composer-stats");
                assert!(hint.right() <= stats.left());
                assert_contained(stats, frame);
            }
        }
    }
    crate::i18n::set_runtime_locale("zh-CN");
}

/// #403：窄于 420px 时仅收起费用，三语下速率读数与快捷提示均应留在输入舱内。
#[gpui::test]
fn composer_footer_keeps_telemetry_at_cost_breakpoint(cx: &mut TestAppContext) {
    const SPEED: &str = "composer-readout:94.4 tok/s";
    const COST_AND_SPEED: &str = "composer-readout:$31.49 94.4 tok/s";
    let telemetry = soxu_protocol::SessionTelemetryStats {
        used_context_tokens: 172_800,
        context_window_limit: 200_000,
        api_cost_usd: 31.49,
        recent_speed_tps: 94.4,
        ..Default::default()
    };
    let previous_locale = crate::i18n::runtime_locale();
    for locale in ["zh-CN", "en-US", "zh-TW"] {
        crate::i18n::set_runtime_locale(locale);
        for (width, expected, hidden) in [
            (419.0, SPEED, COST_AND_SPEED),
            (420.0, COST_AND_SPEED, SPEED),
            (421.0, COST_AND_SPEED, SPEED),
        ] {
            let handle = open_composer_with_content_width(cx, width);
            handle
                .update(cx, |view, _, cx| {
                    view.update_telemetry("s1", telemetry.clone(), cx);
                })
                .unwrap_or_else(|err| panic!("{locale} {width}px 更新遥测失败：{err}"));
            let visual = VisualTestContext::from_window(*handle, cx).into_mut();
            settle_frames(visual);

            let frame = composer_bounds(visual, "composer-frame");
            let hint = composer_bounds(visual, "composer-footer-hint");
            let stats = composer_bounds(visual, "composer-stats");
            let readout = composer_bounds(visual, expected);
            assert!(visual.debug_bounds(hidden).is_none(), "{locale} {width}px");
            assert_eq!(frame.size.width, px(width));
            assert_contained(hint, frame);
            assert_contained(stats, frame);
            assert_contained(readout, stats);
            assert!(
                hint.right() <= stats.left(),
                "{locale} {width}px: {hint:?} 与 {stats:?} 重叠"
            );
        }
    }
    crate::i18n::set_runtime_locale(&previous_locale);
}

#[gpui::test]
fn composer_compact_controls_keep_clicks_and_keyboard_picker_focus(cx: &mut TestAppContext) {
    let handle = open_composer_with_content_width(cx, 348.0);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, window, cx| {
            view.current_session_mut()
                .expect("当前会话")
                .model_id
                .clear();
            view.editor_entity().update(cx, |editor, cx| {
                editor.set_value("本地夹具草稿", window, cx)
            });
            cx.notify();
        })
        .expect("注入无模型态草稿");
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    settle_frames(visual);

    // 左键拖离与右键按放不打开选择器。
    let trigger = composer_bounds(visual, "composer-picker").center();
    let outside = point(trigger.x, px(360.0));
    visual.simulate_mouse_down(trigger, gpui::MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_move(outside, gpui::MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_up(outside, gpui::MouseButton::Left, Modifiers::none());
    visual.simulate_mouse_down(trigger, gpui::MouseButton::Right, Modifiers::none());
    visual.simulate_mouse_up(trigger, gpui::MouseButton::Right, Modifiers::none());
    handle
        .update(cx, |view, _, _| assert_eq!(view.menu, ComposerMenu::None))
        .expect("不误触发");

    for (control, menu) in [
        ("composer-plus", ComposerMenu::Plus),
        ("composer-permission", ComposerMenu::Permission),
        ("composer-handoff", ComposerMenu::Handoff),
        ("composer-picker", ComposerMenu::Picker),
        ("composer-stats", ComposerMenu::Stats),
    ] {
        click_selector(visual, control);
        settle_frames(visual);
        assert!(
            visual.debug_bounds(overlay_selector(menu)).is_some(),
            "{control}"
        );
        visual.simulate_keystrokes("escape");
        settle_frames(visual);
        handle
            .update(cx, |view, _, _| assert_eq!(view.menu, ComposerMenu::None))
            .expect("Esc 关闭浮层");
    }

    let picker_focus = handle
        .update(cx, |view, _, _| {
            view.control_focuses["composer-picker"].clone()
        })
        .expect("选择器拥有稳定焦点句柄");
    assert!(
        visual.update(|window, cx| {
            (0..16).any(|_| {
                window.focus_next(cx);
                picker_focus.is_focused(window)
            })
        }),
        "Tab 必须可到达选择器"
    );
    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    assert!(visual.debug_bounds("composer-picker-surface").is_some());
    visual.simulate_keystrokes("escape");
    settle_frames(visual);
    assert!(visual.debug_bounds("composer-picker-surface").is_none());
    assert!(visual.update(|window, _| picker_focus.is_focused(window)));

    for (control, behavior) in [
        ("composer-mode-steer", ActiveTurnBehavior::Steer),
        ("composer-mode-interrupt", ActiveTurnBehavior::Interrupt),
        ("composer-mode-queue", ActiveTurnBehavior::Queue),
    ] {
        click_selector(visual, control);
        settle_frames(visual);
        handle
            .update(cx, |view, _, _| {
                assert_eq!(view.current_session().expect("当前会话").behavior, behavior);
            })
            .expect("模式热区仍独立生效");
    }
    click_selector(visual, "composer-send");
    settle_frames(visual);
    assert!(matches!(
        events.borrow().as_slice(),
        [ComposerEvent::Submit { .. }]
    ));
}

/// 队列动作钮几何防呆：固定 `QUEUE_CONTROL_PX` 方盒、两两不交叠且不越出队列行。
///
/// 队列按钮内部**只允许图标**（`button_shell` + 图标子节点），中文标签只走 `aria_label`；
/// 一旦有人把标签塞回固定方盒就会撑破几何，本用例随即失败（P2-3）。
#[gpui::test]
fn queue_action_buttons_stay_square_without_overflow(cx: &mut TestAppContext) {
    let handle = open_composer_at(cx, 1280.0, 720.0);
    handle
        .update(cx, |view, _window, cx| {
            view.agents = vec![agent("codex", true, true)];
            view.update_queue("s1", vec![queued("q1"), queued("q2")], cx);
        })
        .expect("测试窗口应可更新");
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    settle_frames(visual);

    let row = visual.debug_bounds("queue-row:q1").expect("队列行必须渲染");
    let control = crate::composer::queue::QUEUE_CONTROL_PX;
    let actions = crate::composer::queue::actions(true);
    assert!(!actions.is_empty(), "队列必须至少有可用动作钮");

    let mut bounds = Vec::new();
    for action in &actions {
        // `debug_bounds` 只接受 `&'static str`；测试内小量泄漏选择器字符串最简单。
        let selector: &'static str =
            Box::leak(format!("queue-action:q1:{:?}", action.kind).into_boxed_str());
        let button = visual
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} 必须渲染"));
        assert!(
            (button.size.width - px(control)).abs() < px(0.5)
                && (button.size.height - px(control)).abs() < px(0.5),
            "{selector} 必须是 {control}×{control} 纯图标方盒，实际 {button:?}"
        );
        assert!(
            button.left() >= row.left()
                && button.right() <= row.right()
                && button.top() >= row.top()
                && button.bottom() <= row.bottom(),
            "{selector} 必须完整落在队列行内：{button:?} vs {row:?}"
        );
        bounds.push((selector, button));
    }

    for (index, (name, current)) in bounds.iter().enumerate() {
        for (other_name, other) in bounds.iter().skip(index + 1) {
            assert!(
                !current.intersects(other),
                "{name} 与 {other_name} 不得交叠"
            );
        }
    }

    // 动作组总跨度必须严格等于 `钮宽 × 数量 + 间距 × 间隔数`：任何额外可见文本
    // 或宽度改道都会打破这个等式。
    let expected_span = px(control) * actions.len() as f32
        + px(crate::composer::queue::QUEUE_CONTROL_GAP_PX) * (actions.len() - 1) as f32;
    let actual_span = bounds
        .last()
        .map(|(_, last)| last.right())
        .unwrap_or(row.left())
        - bounds
            .first()
            .map(|(_, first)| first.left())
            .unwrap_or(row.left());
    assert!(
        (actual_span - expected_span).abs() < px(1.0),
        "队列动作组跨度必须为 {expected_span:?}，实际 {actual_span:?}"
    );
}

fn click_selector(visual: &mut VisualTestContext, selector: &'static str) {
    let bounds = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("应存在可点击目标 {selector}"));
    visual.simulate_click(bounds.center(), gpui::Modifiers::none());
    visual.run_until_parked();
}

/// `+` 菜单项与动作同源绑定：禁用项明确说明且无副作用；文件/目录选择真实接线；斜杠命令插入草稿。
#[gpui::test]
fn plus_menu_actions_are_wired_from_one_source(cx: &mut TestAppContext) {
    let handle = open_composer_at(cx, 1280.0, 720.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    settle_frames(visual);

    click_selector(visual, "composer-plus");
    settle_frames(visual);
    for key in [
        "context.snippet",
        "context.folder",
        "context.diff",
        "context.terminal",
        "context.image",
        "shortcut.plan",
        "shortcut.review",
        "shortcut.check-all",
    ] {
        let selector: &'static str = Box::leak(format!("plus-item:{key}").into_boxed_str());
        assert!(
            visual.debug_bounds(selector).is_some(),
            "菜单项 {key} 必须保持可见"
        );
    }

    // 无能力项：点击无任何副作用，菜单保持打开并带明确原因。
    click_selector(visual, "plus-item:context.terminal");
    assert!(!cx.did_prompt_for_paths(), "未接入项不得伪装打开选择器");
    handle
        .update(cx, |view, _, cx| {
            assert_eq!(view.menu, ComposerMenu::Plus);
            assert_eq!(view.draft_text(cx), "");
        })
        .expect("输入舱状态可读");
    click_selector(visual, "plus-item:context.image");
    assert!(!cx.did_prompt_for_paths());

    // 文件选择：真实调用原生路径选择器并生成文件芯片。
    click_selector(visual, "plus-item:context.snippet");
    assert!(
        cx.did_prompt_for_paths(),
        "源码文件项必须真实调用路径选择器"
    );
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && options.multiple);
        Some(vec![std::path::PathBuf::from("src/main.rs")])
    });
    visual.run_until_parked();
    handle
        .update(cx, |view, _, _| {
            let chips = view.current_chips();
            assert!(
                chips
                    .iter()
                    .any(|chip| chip.kind == ComposerChipKind::File && chip.label == "main.rs"),
                "文件选择应生成文件芯片：{chips:?}"
            );
        })
        .expect("文件芯片可读");

    // 目录选择：真实调用原生路径选择器并生成目录芯片。
    click_selector(visual, "composer-plus");
    settle_frames(visual);
    click_selector(visual, "plus-item:context.folder");
    assert!(cx.did_prompt_for_paths(), "目录项必须真实调用路径选择器");
    cx.simulate_path_prompt_response(|options| {
        assert!(options.directories && !options.files);
        Some(vec![std::path::PathBuf::from("crates/soxu-desktop")])
    });
    visual.run_until_parked();
    handle
        .update(cx, |view, _, _| {
            assert!(view.current_chips().iter().any(|chip| {
                chip.kind == ComposerChipKind::Folder && chip.label == "soxu-desktop"
            }));
        })
        .expect("目录芯片可读");

    // 快捷指令：真实插入命令并关闭菜单。
    click_selector(visual, "composer-plus");
    settle_frames(visual);
    click_selector(visual, "plus-item:shortcut.plan");
    handle
        .update(cx, |view, _, cx| {
            assert_eq!(view.draft_text(cx), "/plan ");
            assert_eq!(view.menu, ComposerMenu::None);
        })
        .expect("斜杠命令已插入草稿");
}

/// 运行中空草稿的 Ctrl/Cmd+Enter 与 Alt+Enter 不得误触发停止；裸 Enter 遵从已选模式，
/// 显式快捷键仍可覆盖，IME 组合期继续不裁决。
#[gpui::test]
fn running_enter_matrix_respects_selected_mode_and_never_stops_on_empty(cx: &mut TestAppContext) {
    let handle = open_composer_at(cx, 1280.0, 720.0);
    let events = capture_events(&handle, cx);
    let is_mac = cx.update(|cx| cx.platform_info().is_mac());
    let ctrl_enter = if is_mac { "cmd-enter" } else { "ctrl-enter" };
    handle
        .update(cx, |view, window, cx| {
            let session = view.sessions.get_mut("s1").expect("活动会话存在");
            session.lifecycle = TurnLifecycleState::Running;
            session.behavior = ActiveTurnBehavior::Steer;
            view.editor_entity().update(cx, |editor, cx| {
                editor.focus_handle(cx).focus(window, cx);
            });
        })
        .expect("设置运行中会话与焦点");
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    settle_frames(visual);

    visual.simulate_keystrokes(&format!("{ctrl_enter} alt-enter"));
    visual.run_until_parked();
    assert!(
        events.borrow().is_empty(),
        "空草稿 Ctrl/Cmd+Enter 与 Alt+Enter 不得提交或误触停止：{:?}",
        events.borrow()
    );

    handle
        .update(cx, |view, window, cx| {
            view.editor_entity().update(cx, |editor, cx| {
                editor.set_value("运行中纠偏内容", window, cx);
            });
            let session = view.sessions.get_mut("s1").expect("活动会话存在");
            session.behavior = ActiveTurnBehavior::Steer;
        })
        .expect("写入非空草稿");
    settle_frames(visual);
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    assert!(matches!(
        events.borrow().as_slice(),
        [ComposerEvent::Submit {
            behavior: ActiveTurnBehavior::Steer,
            ..
        }]
    ));

    events.borrow_mut().clear();
    handle
        .update(cx, |view, window, cx| {
            view.editor_entity().update(cx, |editor, cx| {
                editor.set_value("显式快捷键覆盖", window, cx);
            });
            let session = view.sessions.get_mut("s1").expect("活动会话存在");
            session.behavior = ActiveTurnBehavior::Queue;
        })
        .expect("切换已选模式为排队");
    settle_frames(visual);
    visual.simulate_keystrokes(ctrl_enter);
    visual.run_until_parked();
    assert!(matches!(
        events.borrow().as_slice(),
        [ComposerEvent::Submit {
            behavior: ActiveTurnBehavior::Steer,
            ..
        }]
    ));
}

/// 键盘路径：Tab 到 `+` 按钮 → Enter 打开菜单 → Tab 到 `/plan` → Enter 插入命令并把焦点交回编辑器。
#[gpui::test]
fn plus_menu_slash_shortcut_is_keyboard_operable_and_returns_focus_to_editor(
    cx: &mut TestAppContext,
) {
    let handle = open_composer_at(cx, 1280.0, 720.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    settle_frames(visual);
    let plus_focus = handle
        .update(cx, |view, _, _| {
            view.control_focuses.get("composer-plus").cloned()
        })
        .expect("输入舱可读")
        .expect("`+` 按钮应有稳定焦点句柄");
    let reached_plus = visual.update(|window, cx| {
        for _ in 0..64 {
            if plus_focus.is_focused(window) {
                return true;
            }
            window.focus_next(cx);
        }
        plus_focus.is_focused(window)
    });
    assert!(reached_plus, "Tab 顺序必须能到达 `+` 按钮");
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    settle_frames(visual);

    let plan_focus = handle
        .update(cx, |view, _, _| {
            view.control_focuses.get("plus-menu:shortcut.plan").cloned()
        })
        .expect("输入舱可读")
        .expect("`/plan` 菜单项应渲染并可聚焦");
    let reached_plan = visual.update(|window, cx| {
        for _ in 0..64 {
            if plan_focus.is_focused(window) {
                return true;
            }
            window.focus_next(cx);
        }
        plan_focus.is_focused(window)
    });
    assert!(reached_plan, "Tab 顺序必须能到达 `/plan` 菜单项");
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    settle_frames(visual);

    handle
        .update(cx, |view, window, cx| {
            assert_eq!(view.draft_text(cx), "/plan ");
            assert_eq!(view.menu, ComposerMenu::None);
            assert!(
                view.editor().read(cx).focus_handle(cx).is_focused(window),
                "插入斜杠命令后焦点必须回到编辑器"
            );
        })
        .expect("输入舱可读");
}

/// 宽窄布局共用唯一可操作的投递方式组，脚条不再渲染重复分组。
#[gpui::test]
fn composer_mode_group_is_unique_across_widths(cx: &mut TestAppContext) {
    for width in [1280.0_f32, 420.0_f32] {
        let handle = open_composer_at(cx, width, 700.0);
        let visual = VisualTestContext::from_window(*handle, cx).into_mut();
        settle_frames(visual);
        assert!(
            visual.debug_bounds("composer-modes").is_some(),
            "宽度 {width} 下必须保留唯一可操作投递方式组"
        );
        assert!(
            visual.debug_bounds("composer-modes-footer").is_none(),
            "宽度 {width} 下脚条不得渲染重复的模式组"
        );
    }
}

/// 宿主输入舱测试壳：复刻工作台 `Titlebar(48) + Body + Statusbar(30)` 纵向骨架，
/// 输入舱贴在主体底部并通过 `with_cache_slot` 回填真实高度（#393 浮层定位回归）。
struct ComposerHost {
    composer: Entity<ComposerView>,
    escape_bubbles: Rc<Cell<usize>>,
}

impl ComposerHost {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let owner = cx.entity_id();
        let composer = cx.new(|cx| ComposerView::new(window, cx).with_cache_slot(owner));
        Self {
            composer,
            escape_bubbles: Rc::new(Cell::new(0)),
        }
    }
}

impl Render for ComposerHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let titlebar = px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX);
        let statusbar = px(crate::tokens::sizing::STATUSBAR_HEIGHT_PX);
        let body_height = (window.viewport_size().height - titlebar - statusbar).max(px(0.0));
        let composer_height = self.composer.read(cx).cached_height().min(body_height);
        let mut composer_bounds = div()
            .w_full()
            .h(composer_height)
            .flex_none()
            .min_w_0()
            .debug_selector(|| "host-composer-slot".into());
        let composer = self
            .composer
            .clone()
            .cached(composer_bounds.style().clone());
        let bubbles = Rc::clone(&self.escape_bubbles);
        div()
            .flex()
            .flex_col()
            .size_full()
            .on_key_down(move |event: &KeyDownEvent, _, _| {
                if event.keystroke.key == "escape" {
                    bubbles.set(bubbles.get() + 1);
                }
            })
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .h(titlebar)
                    .debug_selector(|| "host-titlebar".into()),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .h(body_height)
                    .flex_none()
                    .min_h_0()
                    .child(div().flex_1().min_h_0().w_full())
                    .child(composer_bounds.child(composer)),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .h(statusbar)
                    .debug_selector(|| "host-statusbar".into()),
            )
    }
}

/// 打开带真实工作台纵向骨架的输入舱宿主并回填测试能力数据。
fn open_composer_host(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
) -> (
    WindowHandle<ComposerHost>,
    Entity<ComposerView>,
    &'static mut VisualTestContext,
) {
    init_test_app(cx);
    let handle = cx.open_window(gpui::size(px(width), px(height)), ComposerHost::new);
    let composer = handle
        .read_with(cx, |host, _| host.composer.clone())
        .expect("宿主输入舱可读");
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    composer.update_in(visual, seed_active_session);
    composer.update_in(visual, |view, _window, cx| {
        view.agents = vec![agent("codex", true, true), agent("pi", true, true)];
        view.models = vec![model(vec![
            ThinkingEffort::Low,
            ThinkingEffort::Medium,
            ThinkingEffort::High,
        ])];
        cx.notify();
    });
    settle_frames(visual);
    settle_frames(visual);
    (handle, composer, visual)
}

fn show_menu(composer: &Entity<ComposerView>, visual: &mut VisualTestContext, menu: ComposerMenu) {
    composer.update_in(visual, |view, _window, cx| {
        view.autocomplete = None;
        view.menu = menu;
        cx.notify();
    });
    settle_frames(visual);
}

fn show_autocomplete(composer: &Entity<ComposerView>, visual: &mut VisualTestContext) {
    composer.update_in(visual, |view, window, cx| {
        view.menu = ComposerMenu::None;
        view.editor_entity()
            .update(cx, |editor, cx| editor.set_value("/", window, cx));
        view.on_text_changed("/".to_owned(), window, cx);
    });
    settle_frames(visual);
}

fn overlay_selector(menu: ComposerMenu) -> &'static str {
    match menu {
        ComposerMenu::Picker => "composer-picker-surface",
        ComposerMenu::Stats => "composer-stats-surface",
        ComposerMenu::Plus | ComposerMenu::Permission | ComposerMenu::Handoff => {
            "composer-menu-surface"
        }
        ComposerMenu::None => unreachable!("空菜单没有浮层"),
    }
}

/// 浮层统一几何契约：面板不侵入标题栏/窗口控制簇、bounds 在窗口内、
/// 稳定宽度 `min(POPOVER_WIDTH_PX, W-16)`，底边锚在输入舱上沿上方 `POPOVER_GAP_PX`。
fn assert_overlay_inside_workbench(
    visual: &mut VisualTestContext,
    selector: &'static str,
    width: f32,
    height: f32,
) -> Bounds<gpui::Pixels> {
    let surface = visual
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("浮层 {selector} 必须渲染"));
    let titlebar = visual
        .debug_bounds("host-titlebar")
        .expect("宿主标题栏必须渲染");
    let slot = visual
        .debug_bounds("host-composer-slot")
        .expect("宿主输入舱槽位必须渲染");
    assert!(
        surface.size.width > px(0.0) && surface.size.height > px(0.0),
        "{selector} 必须有真实几何：{surface:?}"
    );
    assert!(
        surface.left() >= px(0.0) && surface.right() <= px(width),
        "{selector} 横向越界：{surface:?} vs {width}"
    );
    assert!(
        surface.top() >= px(0.0) && surface.bottom() <= px(height),
        "{selector} 纵向越界：{surface:?} vs {height}"
    );
    assert!(
        surface.top() >= titlebar.bottom(),
        "{selector} 不得侵入标题栏：{surface:?} vs {titlebar:?}"
    );
    assert!(
        !surface.intersects(&titlebar),
        "{selector} 不得遮挡标题栏：{surface:?} vs {titlebar:?}"
    );
    let controls_width = px(crate::tokens::sizing::WINDOW_CONTROL_WIDTH_PX * 3.0);
    let controls = Bounds {
        origin: point(px(width) - controls_width, px(0.0)),
        size: gpui::size(
            controls_width,
            px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX),
        ),
    };
    assert!(
        !surface.intersects(&controls),
        "{selector} 不得覆盖窗口控制簇：{surface:?} vs {controls:?}"
    );
    let expected_width =
        crate::composer::spec::POPOVER_WIDTH_PX.min(width - crate::tokens::spacing::SPACE_4_PX);
    assert!(
        (surface.size.width - px(expected_width)).abs() <= px(1.0),
        "{selector} 必须采用稳定浮层宽度 {expected_width}px：{surface:?}"
    );
    let expected_gap = px(crate::composer::spec::POPOVER_GAP_PX);
    assert!(
        (slot.top() - surface.bottom() - expected_gap).abs() <= px(1.5),
        "{selector} 底边必须锚定在输入舱上沿上方 {expected_gap:?}：{surface:?} vs {slot:?}"
    );
    surface
}

/// `place_overlay` 纯几何契约：800×480 与 1280×720 下不越过安全顶边、锚在输入舱上方。
#[test]
fn place_overlay_keeps_panels_below_titlebar_and_above_composer() {
    let titlebar = px(crate::tokens::sizing::TITLEBAR_HEIGHT_PX);
    let narrow = place_overlay(
        gpui::size(px(800.0), px(480.0)),
        None,
        px(140.0),
        crate::composer::spec::POPOVER_WIDTH_PX,
    );
    assert_eq!(narrow.width, px(320.0));
    assert_eq!(narrow.x, px(240.0));
    assert_eq!(narrow.bottom, px(302.0));
    assert_eq!(narrow.max_height, px(244.0));
    assert!(
        narrow.bottom - narrow.max_height - px(2.0) >= titlebar,
        "窄视口浮层顶部必须避开标题栏：{narrow:?}"
    );

    let desktop = place_overlay(
        gpui::size(px(1280.0), px(720.0)),
        None,
        px(160.0),
        crate::composer::spec::POPOVER_WIDTH_PX,
    );
    assert_eq!(desktop.width, px(320.0));
    assert_eq!(desktop.x, px(480.0));
    assert_eq!(desktop.bottom, px(522.0));
    assert_eq!(desktop.max_height, px(464.0));
    assert!(desktop.bottom - desktop.max_height - px(2.0) >= titlebar);

    let ultra_narrow = place_overlay(gpui::size(px(320.0), px(480.0)), None, px(140.0), 320.0);
    assert_eq!(ultra_narrow.width, px(304.0));
    assert_eq!(ultra_narrow.x, px(8.0));
    assert_eq!(ultra_narrow.x + ultra_narrow.width, px(312.0));
}

/// 全部输入舱浮层（`+`/权限/移交/统计/选择器/补全）在两个目标视口下共用统一外壳几何。
#[gpui::test]
fn composer_overlays_share_surface_geometry_at_both_viewports(cx: &mut TestAppContext) {
    for (width, height) in [(1280.0_f32, 720.0_f32), (800.0, 480.0)] {
        let (_handle, composer, visual) = open_composer_host(cx, width, height);
        for menu in [
            ComposerMenu::Plus,
            ComposerMenu::Permission,
            ComposerMenu::Handoff,
            ComposerMenu::Stats,
            ComposerMenu::Picker,
        ] {
            show_menu(&composer, visual, menu);
            assert_overlay_inside_workbench(visual, overlay_selector(menu), width, height);
            show_menu(&composer, visual, ComposerMenu::None);
        }
        show_autocomplete(&composer, visual);
        assert_overlay_inside_workbench(visual, "composer-autocomplete-surface", width, height);
        composer.update_in(visual, |view, _window, cx| {
            view.autocomplete = None;
            view.menu = ComposerMenu::None;
            cx.notify();
        });
        settle_frames(visual);
    }
}

/// 800×480：`+` 菜单超出可用高度时启用内部滚动，滚动后末项可点击并真实插入命令。
#[gpui::test]
fn plus_menu_scrolls_last_item_into_view_and_click_lands_at_800x480(cx: &mut TestAppContext) {
    let (_handle, composer, visual) = open_composer_host(cx, 800.0, 480.0);
    click_selector(visual, "composer-plus");
    settle_frames(visual);
    let surface = visual
        .debug_bounds("composer-menu-surface")
        .expect("`+` 菜单必须渲染");
    let titlebar = visual
        .debug_bounds("host-titlebar")
        .expect("宿主标题栏必须渲染");
    assert!(
        surface.top() >= titlebar.bottom(),
        "`+` 菜单不得被钳到标题栏：{surface:?} vs {titlebar:?}"
    );

    let last: &'static str = "plus-item:shortcut.check-all";
    let before = visual.debug_bounds(last).expect("末项必须存在于菜单布局中");
    assert!(
        before.bottom() > surface.bottom(),
        "800×480 下 `+` 菜单应超出可用高度并启用内部滚动：{before:?} vs {surface:?}"
    );

    let pointer = surface.center();
    visual.simulate_mouse_move(pointer, None, Modifiers::default());
    visual.simulate_event(ScrollEvent {
        position: pointer,
        delta: ScrollDelta::Pixels(point(px(0.0), px(-240.0))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    settle_frames(visual);

    let after = visual.debug_bounds(last).expect("滚动后末项仍应存在布局");
    assert!(
        after.top() >= surface.top() - px(0.5) && after.bottom() <= surface.bottom() + px(0.5),
        "滚动后末项必须完整落入可视表面：{after:?} vs {surface:?}"
    );
    assert!(
        after.bottom() < before.bottom(),
        "滚动后末项必须上移到可视区：{after:?} vs {before:?}"
    );

    visual.simulate_click(after.center(), Modifiers::none());
    settle_frames(visual);
    composer.update_in(visual, |view, _window, cx| {
        assert_eq!(view.draft_text(cx), "/check-all ");
        assert_eq!(view.menu, ComposerMenu::None);
    });
}

/// 800×480：`+` 菜单仍可通过 Tab/Enter 键盘导航到可见项并插入命令、还焦编辑器。
#[gpui::test]
fn plus_menu_stays_keyboard_operable_at_800x480(cx: &mut TestAppContext) {
    let (_handle, composer, visual) = open_composer_host(cx, 800.0, 480.0);
    let plus_focus = composer
        .update_in(visual, |view, _window, _cx| {
            view.control_focuses.get("composer-plus").cloned()
        })
        .expect("`+` 按钮应有稳定焦点句柄");
    let reached_plus = visual.update(|window, cx| {
        for _ in 0..64 {
            if plus_focus.is_focused(window) {
                return true;
            }
            window.focus_next(cx);
        }
        plus_focus.is_focused(window)
    });
    assert!(reached_plus, "Tab 顺序必须能到达 `+` 按钮");
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    settle_frames(visual);

    let surface = visual
        .debug_bounds("composer-menu-surface")
        .expect("Enter 应打开 `+` 菜单");
    let titlebar = visual
        .debug_bounds("host-titlebar")
        .expect("宿主标题栏必须渲染");
    assert!(
        surface.top() >= titlebar.bottom(),
        "键盘打开的 `+` 菜单不得侵入标题栏：{surface:?} vs {titlebar:?}"
    );

    let plan_focus = composer
        .update_in(visual, |view, _window, _cx| {
            view.control_focuses.get("plus-menu:shortcut.plan").cloned()
        })
        .expect("`/plan` 菜单项应渲染并可聚焦");
    let reached_plan = visual.update(|window, cx| {
        for _ in 0..64 {
            if plan_focus.is_focused(window) {
                return true;
            }
            window.focus_next(cx);
        }
        plan_focus.is_focused(window)
    });
    assert!(reached_plan, "Tab 顺序必须能到达 `/plan` 菜单项");
    visual.simulate_keystrokes("enter");
    visual.run_until_parked();
    settle_frames(visual);

    composer.update_in(visual, |view, window, cx| {
        assert_eq!(view.draft_text(cx), "/plan ");
        assert_eq!(view.menu, ComposerMenu::None);
        assert!(
            view.editor().read(cx).focus_handle(cx).is_focused(window),
            "插入斜杠命令后焦点必须回到编辑器"
        );
    });
}

/// 320px `+` 菜单：禁用项原因与标签分行并允许换行，完整展示不被单行右缘截断；
/// 行高随内容自增、仍落在浮层内，点击禁用项保持无副作用。
#[gpui::test]
fn plus_menu_disabled_reasons_wrap_fully_inside_320px_surface(cx: &mut TestAppContext) {
    let (_handle, composer, visual) = open_composer_host(cx, 800.0, 480.0);
    show_menu(&composer, visual, ComposerMenu::Plus);
    let surface = visual
        .debug_bounds("composer-menu-surface")
        .expect("`+` 菜单必须渲染");
    assert!(
        (surface.size.width - px(crate::composer::spec::POPOVER_WIDTH_PX)).abs() <= px(1.0),
        "`+` 菜单宽度必须保持 320px：{surface:?}"
    );

    for key in ["context.terminal", "context.image"] {
        let item_selector: &'static str = Box::leak(format!("plus-item:{key}").into_boxed_str());
        let label_selector: &'static str = Box::leak(format!("plus-label:{key}").into_boxed_str());
        let reason_selector: &'static str =
            Box::leak(format!("plus-reason:{key}").into_boxed_str());
        let item = visual
            .debug_bounds(item_selector)
            .unwrap_or_else(|| panic!("禁用项 {key} 必须保持可见"));
        let label = visual
            .debug_bounds(label_selector)
            .unwrap_or_else(|| panic!("禁用项 {key} 标签必须渲染"));
        let reason = visual
            .debug_bounds(reason_selector)
            .unwrap_or_else(|| panic!("禁用项 {key} 原因必须渲染"));
        assert!(
            label.bottom() <= reason.top() + px(0.5),
            "{key} 原因必须独占行并与标签分行：label={label:?} reason={reason:?}"
        );
        assert!(
            reason.left() >= surface.left() && reason.right() <= surface.right(),
            "{key} 原因不得横向越出 320px 浮层：{reason:?} vs {surface:?}"
        );
        assert!(
            reason.size.height > px(crate::tokens::typography::TEXT_MICRO_PX),
            "{key} 原因必须保留完整行高而非被单行截断：{reason:?}"
        );
        assert!(
            item.size.height > px(crate::composer::spec::MENU_ROW_HEIGHT_PX),
            "{key} 禁用行应随两行内容自增高：{item:?}"
        );
        assert!(
            item.left() >= surface.left() && item.right() <= surface.right(),
            "{key} 禁用行必须落在浮层宽度内：{item:?} vs {surface:?}"
        );
    }

    // 禁用项仍不可操作：点击不弹选择器、菜单保持打开。
    click_selector(visual, "plus-item:context.terminal");
    assert!(!cx.did_prompt_for_paths(), "禁用项不得伪装打开选择器");
    composer.update_in(visual, |view, _window, cx| {
        assert_eq!(view.menu, ComposerMenu::Plus);
        assert_eq!(view.draft_text(cx), "");
    });
}

/// 输入舱占位文本字体族必须跟随全局 `TypographyConfig.ui_family`。
#[gpui::test]
fn composer_placeholder_font_family_follows_global_ui_family(cx: &mut TestAppContext) {
    use crate::theme::tokens::typography::FONT_SANS;
    use soxu_ui::theme::typography::{self as typography_config, TypographyConfig};

    let handle = open_composer(cx);
    cx.run_until_parked();
    assert_eq!(
        super::render::last_rendered_placeholder_family().as_deref(),
        Some(FONT_SANS),
        "默认态输入舱占位文本必须保持 FONT_SANS"
    );

    cx.update(|app| {
        typography_config::set(
            TypographyConfig {
                ui_family: "IBM Plex Sans".into(),
                ..Default::default()
            },
            app,
        );
    });
    assert!(
        handle.update(cx, |_, _, cx| cx.notify()).is_ok(),
        "输入舱窗口必须可更新"
    );
    cx.run_until_parked();
    assert_eq!(
        super::render::last_rendered_placeholder_family().as_deref(),
        Some("IBM Plex Sans"),
        "切换全局界面字体后输入舱占位文本必须采用新的 ui_family"
    );
}

#[gpui::test]
fn stats_controls_expose_localized_summary_and_expansion(cx: &mut TestAppContext) {
    use gpui::{AccessibleAction, Element, Role, accesskit::Node};
    use soxu_protocol::SessionTelemetryStats;

    use crate::theme::gpui_colors::Palette;

    init_test_app(cx);
    let (composer, visual) = cx.add_window_view(ComposerView::new);
    composer.update(visual, |view, cx| {
        let previous = crate::i18n::runtime_locale();
        let palette = Palette::dark();
        let empty = SessionTelemetryStats::default();
        let stats = SessionTelemetryStats {
            used_context_tokens: 864,
            context_window_limit: 1000,
            recent_speed_tps: 94.4,
            api_cost_usd: 31.49,
            ..SessionTelemetryStats::default()
        };
        let button_node = |element: &gpui::Stateful<gpui::Div>, id: &'static str| {
            assert_eq!(element.id(), Some(gpui::ElementId::from(id)));
            assert_eq!(element.a11y_role(), Some(Role::Button));
            let mut node = Node::new(Role::Button);
            element.write_a11y_info(&mut node);
            assert!(node.supports_action(AccessibleAction::Click));
            assert!(node.supports_action(AccessibleAction::Focus));
            node
        };

        for locale in ["zh-CN", "zh-TW", "en-US"] {
            crate::i18n::set_runtime_locale(locale);
            let action = copy::STATS_ARIA.text();
            for (telemetry, compact, summary) in [
                (&empty, false, copy::STATS_EMPTY.text()),
                (&stats, false, "86.4% $31.49 94.4 tok/s"),
                (&stats, true, "86.4% 94.4 tok/s"),
            ] {
                for (menu, autocomplete, expanded) in [
                    (ComposerMenu::None, false, false),
                    (ComposerMenu::Stats, false, true),
                    (ComposerMenu::Stats, true, false),
                ] {
                    view.menu = menu;
                    view.autocomplete = autocomplete
                        .then(|| crate::composer::autocomplete::compute("#", &[]))
                        .flatten();
                    let trigger = view.stats_control(telemetry, compact, &palette, cx);
                    let node = button_node(&trigger, "composer-stats");
                    let expected = format!("{action}, {summary}");
                    assert_eq!(node.label(), Some(expected.as_str()));
                    assert_eq!(node.is_expanded(), Some(expanded));
                }
            }

            let panel = view.stats_panel(&stats, &palette, cx);
            assert_eq!(
                gpui::Element::id(&panel),
                Some(gpui::ElementId::from("composer-stats-content"))
            );
            assert_eq!(panel.a11y_role(), Some(Role::Group));
            let mut node = Node::new(Role::Group);
            panel.write_a11y_info(&mut node);
            assert_eq!(node.label(), Some(copy::STATS_TITLE.text()));
            assert!(!node.supports_action(AccessibleAction::Click));
            assert!(!node.supports_action(AccessibleAction::Focus));

            for (expanded, label) in [(false, copy::STATS_MORE), (true, copy::STATS_LESS)] {
                view.stats_more = expanded;
                let toggle = view.stats_more_control(&palette, cx);
                let node = button_node(&toggle, "composer-stats-more");
                assert_eq!(node.label(), Some(label.text()));
                assert_eq!(node.is_expanded(), Some(expanded));
            }
        }
        crate::i18n::set_runtime_locale(&previous);
    });
}

#[path = "focus_tests.rs"]
mod focus_tests;

/// `place_overlay` 实测锚点口径：空画布居中（锚点纵向抬升）与不对称画布横向居中。
#[test]
fn place_overlay_anchors_to_measured_trigger_source_not_viewport_bottom() {
    let centered_anchor = Bounds {
        origin: point(px(300.0), px(240.0)),
        size: gpui::size(px(680.0), px(160.0)),
    };
    let centered = place_overlay(
        gpui::size(px(1280.0), px(720.0)),
        Some(centered_anchor),
        px(160.0),
        crate::composer::spec::POPOVER_WIDTH_PX,
    );
    assert_eq!(centered.x, px(480.0), "横向居中于输入舱所在列");
    assert_eq!(centered.bottom, px(232.0), "底边紧贴输入舱上沿上方 8px");
    assert_eq!(centered.max_height, px(174.0));
    assert!(
        centered.bottom < px(522.0),
        "空画布居中布局下浮层不得漂底：{centered:?}"
    );

    let shifted_anchor = Bounds {
        origin: point(px(160.0), px(360.0)),
        size: gpui::size(px(680.0), px(140.0)),
    };
    let shifted = place_overlay(
        gpui::size(px(1280.0), px(720.0)),
        Some(shifted_anchor),
        px(140.0),
        crate::composer::spec::POPOVER_WIDTH_PX,
    );
    assert_eq!(shifted.x, px(340.0), "锚定不对称画布中心而非视口中心");
    assert_eq!(shifted.bottom, px(352.0));
}

#[gpui::test]
fn preparing_phase_mounts_spinner_inside_send_button(cx: &mut TestAppContext) {
    let handle = open_composer_at(cx, 800.0, 480.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |view, _window, cx| {
            view.current_session_mut().expect("活动会话").lifecycle = TurnLifecycleState::Preparing;
            cx.notify();
        })
        .expect("切换到 Preparing");
    settle_frames(visual);
    let send = visual.debug_bounds("composer-send").expect("发送圆钮");
    let spinner = visual.debug_bounds("spinner").expect("准备期 Spinner");
    assert!(
        send.contains(&spinner.center()),
        "Preparing 主键内必须挂载旋转 Spinner：send={send:?} spinner={spinner:?}"
    );
}

#[gpui::test]
fn hash_autocomplete_inserts_workspace_file_chip(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |view, window, cx| {
            view.set_workspace_index(
                vec!["src/main.rs".to_owned(), "README.md".to_owned()],
                crate::search::SymbolCatalog::empty(),
                cx,
            );
            view.set_symbol_search_result(
                crate::composer::SymbolSearchState::Ready,
                Some(crate::search::SymbolCatalog::empty()),
                cx,
            );
            view.editor_entity().update(cx, |editor, cx| {
                editor.focus_handle(cx).focus(window, cx);
                editor.set_value("#ma", window, cx);
            });
            view.on_text_changed("#ma".to_owned(), window, cx);
        })
        .expect("set workspace index");
    settle_frames(visual);
    handle
        .read_with(visual, |view, _| {
            let auto = view.autocomplete.as_ref().expect("popup open");
            assert_eq!(auto.kind, crate::composer::AutocompleteKind::Hash);
            assert_eq!(auto.selected_value(), Some("src/main.rs"));
        })
        .expect("read autocomplete");
    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    handle
        .read_with(visual, |view, cx| {
            assert_eq!(view.draft_text(cx), "");
            let chips = view.current_chips();
            assert!(
                chips
                    .iter()
                    .any(|chip| chip.path_or_ref.as_deref() == Some("src/main.rs"))
            );
        })
        .expect("read chips");
}

#[gpui::test]
fn slash_autocomplete_lists_discovered_skills_and_inserts_on_enter(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |view, window, cx| {
            view.set_discovered_skills(vec![("audit".to_owned(), "Run audit".to_owned())], cx);
            view.editor_entity().update(cx, |editor, cx| {
                editor.focus_handle(cx).focus(window, cx);
                editor.set_value("/aud", window, cx);
            });
            view.on_text_changed("/aud".to_owned(), window, cx);
        })
        .expect("set discovered skills");
    settle_frames(visual);
    handle
        .read_with(visual, |view, _| {
            let auto = view.autocomplete.as_ref().expect("slash popup");
            assert_eq!(auto.kind, crate::composer::AutocompleteKind::Slash);
            assert_eq!(auto.selected_value(), Some("/audit"));
        })
        .expect("read slash popup");
    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    handle
        .read_with(visual, |view, cx| {
            assert_eq!(view.draft_text(cx), "/audit ")
        })
        .expect("read draft");
}

#[gpui::test]
fn slash_without_matches_closes_popup_and_enter_never_hangs(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, window, cx| {
            view.editor_entity().update(cx, |editor, cx| {
                editor.focus_handle(cx).focus(window, cx);
                editor.set_value("/xyz-no-match", window, cx);
            });
            view.on_text_changed("/xyz-no-match".to_owned(), window, cx);
        })
        .expect("输入无匹配斜杠查询");
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    settle_frames(visual);
    assert!(
        visual
            .debug_bounds("composer-autocomplete-surface")
            .is_none(),
        "无匹配 `/` 查询不得渲染空壳浮层"
    );
    handle
        .read_with(visual, |view, _| {
            assert!(
                view.autocomplete.is_none(),
                "无匹配 `/` 查询必须安全关闭补全状态"
            );
        })
        .expect("读取补全状态");
    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    assert!(
        matches!(
            events.borrow().as_slice(),
            [ComposerEvent::Submit { text, .. }] if text == "/xyz-no-match"
        ),
        "无匹配 `/` 查询按 Enter 必须正常提交而不得卡死"
    );
}

#[gpui::test]
fn steer_fallback_badge_appears_only_when_agent_lacks_live_steer(cx: &mut TestAppContext) {
    let handle = open_composer_at(cx, 1280.0, 720.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |view, window, cx| {
            view.agents = vec![agent("codex", true, false)];
            view.editor_entity().update(cx, |editor, cx| {
                editor.set_value("steer content", window, cx);
            });
            if let Some(session) = view.sessions.get_mut("s1") {
                session.lifecycle = TurnLifecycleState::Running;
                session.behavior = ActiveTurnBehavior::Steer;
            }
            cx.notify();
        })
        .expect("set running steer");
    settle_frames(visual);
    assert!(
        visual.debug_bounds("composer-steer-fallback").is_some(),
        "unsupported live steer must show fallback badge"
    );
    handle
        .update(cx, |view, _window, cx| {
            view.agents = vec![agent("codex", true, true)];
            cx.notify();
        })
        .expect("support live steer");
    settle_frames(visual);
    assert!(
        visual.debug_bounds("composer-steer-fallback").is_none(),
        "supported live steer must hide fallback badge"
    );
}

#[gpui::test]
fn stats_popover_renders_four_segment_context_composition(cx: &mut TestAppContext) {
    let handle = open_composer_at(cx, 1280.0, 720.0);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |view, _window, cx| {
            if let Some(session) = view.current_session_mut() {
                session.state.stats.used_context_tokens = 40_000;
                session.state.stats.context_window_limit = 100_000;
            }
            view.menu = ComposerMenu::Stats;
            cx.notify();
        })
        .expect("open stats popover");
    settle_frames(visual);
    assert!(
        visual.debug_bounds("composer-context-segments").is_some(),
        "stats popover must render the 4-segment context composition"
    );
}

#[test]
fn running_send_and_border_colors_follow_semantic_palette() {
    use soxu_protocol::{ActiveTurnBehavior, TurnLifecycleState};
    use soxu_ui::Icon;

    let palette = crate::theme::gpui_colors::Palette::dark();
    let (icon, bg, fg) = super::controls::send_look(
        TurnLifecycleState::Running,
        false,
        ActiveTurnBehavior::Steer,
        &palette,
    );
    assert_eq!(icon, Icon::Zap);
    assert_eq!(bg, palette.semantic_running);
    assert_eq!(fg, palette.action_on_inverse);

    let (icon, bg, fg) = super::controls::send_look(
        TurnLifecycleState::Running,
        false,
        ActiveTurnBehavior::Interrupt,
        &palette,
    );
    assert_eq!(icon, Icon::OctagonX);
    assert_eq!(bg, palette.semantic_danger);
    assert_eq!(fg, palette.action_on_inverse);

    let (icon, bg, fg) = super::controls::send_look(
        TurnLifecycleState::Running,
        false,
        ActiveTurnBehavior::Queue,
        &palette,
    );
    assert_eq!(icon, Icon::ArrowUp);
    assert_eq!(bg, palette.action_inverse);
    assert_eq!(fg, palette.action_on_inverse);

    let snapshot = |behavior| super::render::ViewSnapshot {
        geometry: crate::composer::metrics::ComposerGeometry {
            content_width: 760.0,
            gutter: 16.0,
            show_permission_label: true,
        },
        phase: TurnLifecycleState::Running,
        draft_empty: false,
        behavior,
        active_known: true,
        supports_live_steer: true,
        can_send: true,
        menu: ComposerMenu::None,
        permission: crate::composer::PermissionState::default(),
        stats: soxu_protocol::SessionTelemetryStats::default(),
        agents: Vec::new(),
        models: Vec::new(),
        agent_id: String::new(),
        model_id: String::new(),
        thinking: None,
        handoff_active: false,
        switch_pending: false,
    };
    assert_eq!(
        super::controls_right::running_mode_border(&snapshot(ActiveTurnBehavior::Steer), &palette),
        Some(palette.semantic_running)
    );
    assert_eq!(
        super::controls_right::running_mode_border(
            &snapshot(ActiveTurnBehavior::Interrupt),
            &palette
        ),
        Some(palette.semantic_danger)
    );
    assert_eq!(
        super::controls_right::running_mode_border(&snapshot(ActiveTurnBehavior::Queue), &palette),
        None
    );
}

#[gpui::test]
fn hash_symbol_popup_renders_kind_and_location_and_inserts_reference_chip(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    handle
        .update(cx, |view, window, cx| {
            let catalog = crate::search::SymbolCatalog::from_protocol(&[
                soxu_protocol::WorkspaceSymbolItem {
                    name: "render_timeline".into(),
                    kind: soxu_protocol::WorkspaceSymbolKind::Function,
                    path: "crates/soxu-desktop/src/timeline/view/render.rs".into(),
                    line: 128,
                    container: None,
                },
            ]);
            view.set_symbol_search_result(
                crate::composer::SymbolSearchState::Ready,
                Some(catalog),
                cx,
            );
            view.editor_entity().update(cx, |editor, cx| {
                editor.focus_handle(cx).focus(window, cx);
                editor.set_value("#render", window, cx);
            });
            view.on_text_changed("#render".to_owned(), window, cx);
        })
        .expect("准备真实符号补全");
    settle_frames(visual);
    handle
        .read_with(visual, |view, _| {
            let auto = view.autocomplete.as_ref().expect("符号弹层");
            assert_eq!(auto.kind, crate::composer::AutocompleteKind::Hash);
            assert_eq!(auto.selected_value(), Some("render_timeline"));
            let detail = &auto.rows[0].1;
            assert!(detail.contains("fn"), "{detail}");
            assert!(
                detail.contains("crates/soxu-desktop/src/timeline/view/render.rs:128"),
                "{detail}"
            );
            assert_eq!(
                auto.selected_target(),
                Some(&crate::composer::AutocompleteTarget::Symbol {
                    name: "render_timeline".into(),
                    kind: crate::search::SymbolKind::Function,
                    path: "crates/soxu-desktop/src/timeline/view/render.rs".into(),
                    line: 128,
                })
            );
        })
        .expect("断言真实返回符号渲染");
    visual.simulate_keystrokes("enter");
    settle_frames(visual);
    handle
        .read_with(visual, |view, cx| {
            assert_eq!(view.draft_text(cx), "");
            let chips = view.current_chips();
            assert!(chips.iter().any(|chip| {
                chip.label.contains("render_timeline")
                    && chip
                        .label
                        .contains("crates/soxu-desktop/src/timeline/view/render.rs:128")
                    && chip.path_or_ref.as_deref()
                        == Some("crates/soxu-desktop/src/timeline/view/render.rs")
            }));
        })
        .expect("选中符号应插入规范上下文引用芯片");
}

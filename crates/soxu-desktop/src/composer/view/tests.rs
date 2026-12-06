//! 输入舱视图单测：连接态、IME 门控、补全、队列、草稿落盘与选择器能力切换。

use std::cell::RefCell;
use std::rc::Rc;

use chrono::Utc;
use gpui::{EntityInputHandler, KeyDownEvent, Keystroke, TestAppContext, Window, WindowHandle};
use soxu_protocol::{
    AgentCapabilityDescriptor, ComposerChipKind, ModelDescriptor, PermissionLevel,
    PermissionOptionMeta, PermissionTone, QueuedMessageItem, SessionSummary, SessionTarget,
    ThinkingEffort, WorkspaceBucket,
};

use super::support;
use super::*;
use crate::i18n::composer_text as copy;

/// 建立带一个空闲会话且已连接的真实输入舱窗口。
fn open_composer(cx: &mut TestAppContext) -> WindowHandle<ComposerView> {
    cx.update(|cx| {
        soxu_ui::init(cx);
        init_autocomplete_keys(cx);
    });
    let handle = cx.add_window(ComposerView::new);
    handle
        .update(cx, |view, window, cx| {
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
        })
        .expect("测试窗口应可更新");
    handle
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
                Some(copy::STATUS_WAITING_ACK)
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
                Some(copy::STATUS_WITHDRAW_REQUESTED)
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

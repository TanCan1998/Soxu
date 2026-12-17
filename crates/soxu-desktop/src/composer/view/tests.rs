//! 输入舱视图单测：连接态、IME 门控、补全、队列、草稿落盘与选择器能力切换。

use std::cell::RefCell;
use std::rc::Rc;

use chrono::Utc;
use gpui::{
    EntityInputHandler, KeyDownEvent, Keystroke, TestAppContext, VisualTestContext, Window,
    WindowHandle, px,
};
use soxu_protocol::{
    AgentCapabilityDescriptor, ComposerChipKind, ModelDescriptor, PermissionLevel,
    PermissionOptionMeta, PermissionTone, QueuedMessageItem, SessionSummary, SessionTarget,
    ThinkingEffort, WorkspaceBucket,
};

use super::keys::{ctrl_enter_stroke, ctrl_shift_enter_stroke, interrupt_enter_stroke};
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

/// `#` 的说明块不得吞掉 `Enter`：在浮层关闭前仍可用 Enter 提交草稿。
#[gpui::test]
fn hash_hint_does_not_swallow_enter_submit(cx: &mut TestAppContext) {
    let handle = open_composer(cx);
    let events = capture_events(&handle, cx);
    handle
        .update(cx, |view, window, cx| {
            view.editor_entity().update(cx, |editor, cx| {
                editor.set_value("#文", window, cx);
            });
            view.on_text_changed("#文".to_owned(), window, cx);
            assert_eq!(
                view.autocomplete.as_ref().map(|auto| auto.kind),
                Some(crate::composer::AutocompleteKind::HashUnavailable)
            );
            assert!(
                !view.apply_autocomplete(window, cx),
                "# 说明块不得被确认成候选"
            );
            view.on_input_press_enter(false, false, window, cx);
        })
        .expect("测试窗口应可更新");
    assert!(
        matches!(events.borrow().as_slice(), [ComposerEvent::Submit { .. }]),
        "# 说明块存在时 Enter 必须落到提交流程，而不是被吞掉"
    );
}

/// 把窗口推进到几何稳定的一帧：文本块与控件需要完成宽度测量。
fn settle_frames(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

/// 左控制行三钮的真实几何：两两不交叠、完整落在控制行内，且各自宽度符合形态（P1-A 叠撞回归）。
///
/// `expect_permission_label` 为 `false` 时断言权限钮已按 `show_permission_label` 契约
/// 退化为纯图标钮（`pages/02` §三.2 的超窄降级要求）。
fn assert_left_control_row_is_disjoint(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    expect_permission_label: bool,
) {
    let handle = open_composer_at(cx, width, height);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    settle_frames(visual);

    let row = visual
        .debug_bounds("composer-control-row")
        .expect("控制行必须渲染");
    let plus = visual
        .debug_bounds("composer-plus")
        .expect("`+` 附件钮必须渲染");
    let permission = visual
        .debug_bounds("composer-permission")
        .expect("常驻权限钮必须渲染");
    let handoff = visual
        .debug_bounds("composer-handoff")
        .expect("移交钮必须渲染");
    let handoff_label = visual
        .debug_bounds("composer-handoff-label")
        .expect("移交钮必须渲染可见文字");

    for (name, bounds) in [
        ("composer-plus", plus),
        ("composer-permission", permission),
        ("composer-handoff", handoff),
    ] {
        assert!(
            bounds.size.width > px(0.0) && bounds.size.height > px(0.0),
            "{name} 必须有真实几何：{bounds:?}"
        );
        assert!(
            bounds.left() >= row.left()
                && bounds.right() <= row.right()
                && bounds.top() >= row.top()
                && bounds.bottom() <= row.bottom(),
            "{name} 必须完整落在控制行内：{bounds:?} vs {row:?}"
        );
    }

    assert!(!plus.intersects(&permission), "`+` 与权限钮不得交叠");
    assert!(!permission.intersects(&handoff), "权限钮与移交钮不得交叠");
    assert!(!plus.intersects(&handoff), "`+` 与移交钮不得交叠");

    // 权限钮标签：宽屏必须真实排版，超窄区间必须消失（退化为纯图标）。
    let permission_label = visual.debug_bounds("composer-permission-label");
    if expect_permission_label {
        let label = permission_label.expect("宽屏下权限钮必须展示可见中文标签");
        assert!(
            label.size.width > px(0.0)
                && label.left() >= permission.left()
                && label.right() <= permission.right(),
            "权限标签必须是实际排版且落在权限钮内部：{label:?} vs {permission:?}"
        );
    } else {
        assert!(
            permission_label.is_none(),
            "超窄区间权限钮必须退化为纯图标钮，实际仍渲染标签：{permission_label:?}"
        );
    }

    // `+` 是纯图标钮：宽度锁定为一个控制高度，绝不会被 ARIA 文案撑开。
    let control_height = crate::composer::spec::CONTROL_HEIGHT_PX;
    assert!(
        (plus.size.width - px(control_height)).abs() < px(0.5),
        "`+` 必须是 `CONTROL_HEIGHT_PX` 见方的纯图标钮，实际 {plus:?}"
    );
    // 移交钮包含图标 + 「@移交」文字，必须自适应撑宽（旧实现固定 28px 才会叠撞）。
    assert!(
        handoff.size.width > px(control_height) + px(8.0),
        "移交钮宽度必须容纳图标与文字，实际 {handoff:?}"
    );
    assert!(
        handoff_label.size.width > px(0.0)
            && handoff_label.left() >= handoff.left()
            && handoff_label.right() <= handoff.right(),
        "移交文字必须是实际排版且落在按钮内部：{handoff_label:?} vs {handoff:?}"
    );
}

/// `1280×720` 桌面视口下左控制行不得出现任何叠撞。
#[gpui::test]
fn left_control_row_buttons_never_overlap_at_desktop_viewport(cx: &mut TestAppContext) {
    assert_left_control_row_is_disjoint(cx, 1280.0, 720.0, true);
}

/// `800×480` 最小视口下左控制行不得出现任何叠撞（窄视口挤压回归）。
#[gpui::test]
fn left_control_row_buttons_never_overlap_at_minimum_viewport(cx: &mut TestAppContext) {
    assert_left_control_row_is_disjoint(cx, 800.0, 480.0, true);
}

/// `360×480` 超窄视口（`MIN_WINDOW_WIDTH`，低于 `BREAKPOINT_ULTRA_COMPACT_PX`）：
/// 权限钮必须按契约退化为纯图标钮，且左行三钮仍不叠撞、不越界。
#[gpui::test]
fn left_control_row_degrades_permission_label_at_ultra_narrow_viewport(cx: &mut TestAppContext) {
    assert_left_control_row_is_disjoint(cx, 360.0, 480.0, false);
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

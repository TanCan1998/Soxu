//! 权限审批卡与结构化提问卡测试（独立文件：不进渲染体量统计）。

use super::*;

fn routine() -> PermissionGate {
    PermissionGate::new(
        "approval-1",
        ApprovalRisk::Routine,
        "Bash 命令执行",
        "feat/m2-cli",
        "cargo clippy -p soxu-desktop",
        "命中普通命令审批",
    )
}

fn redline() -> PermissionGate {
    PermissionGate::new(
        "approval-2",
        ApprovalRisk::DestructiveRedline,
        "Bash 命令执行",
        "feat/m2-cli",
        "git clean -fdX temp-fixtures/",
        "命中文件清理规则：将删除受忽略的临时测试产物",
    )
}

fn two_options() -> Vec<AskOption> {
    vec![
        AskOption::new("A：独立 timeline 子目录", true),
        AskOption::new("B：并入 shell.rs", false),
        AskOption::new("C：新建 crate", false),
    ]
}

#[test]
fn routine_card_enables_all_three_actions() {
    let gate = routine();
    assert_eq!(gate.actions().len(), 3);
    assert!(gate.session_allow_enabled());
    assert_eq!(gate.default_focus(), ApprovalAction::AllowOnce);
    assert_eq!(gate.enter_action(), ApprovalAction::AllowOnce);
    assert_eq!(gate.banner(), None);
    assert_eq!(gate.border_token(true), dark::SEMANTIC_WARNING_BORDER);
    assert_eq!(gate.border_token(false), light::SEMANTIC_WARNING_BORDER);
    assert_eq!(gate.title(), "需要人工授权 · Bash 命令执行");
    assert_eq!(gate.workspace_badge(), "工作区: feat/m2-cli");
    assert_eq!(DETAIL_MAX_HEIGHT_PX, 96.0);
    assert_eq!(TOUCH_TARGET_MIN_PX, 44.0);
}

#[test]
fn redline_disables_session_allow_and_defaults_to_reject() {
    let mut gate = redline();
    // 高危红线：只暴露「拒绝并指导」与「允许一次」。
    assert_eq!(
        gate.actions(),
        &[
            ApprovalAction::RejectWithGuidance,
            ApprovalAction::AllowOnce
        ]
    );
    assert!(!gate.session_allow_enabled());
    // 默认焦点与确认键都不得落在批准上。
    assert_eq!(gate.default_focus(), ApprovalAction::RejectWithGuidance);
    assert_eq!(gate.enter_action(), ApprovalAction::RejectWithGuidance);
    assert_eq!(gate.focused_action(), ApprovalAction::RejectWithGuidance);
    // 服务端同样拒绝被禁用的动作，且状态不变。
    assert_eq!(
        gate.resolve(ApprovalAction::AllowSession, ApprovalSource::Local),
        ResolveOutcome::Disabled
    );
    assert!(!gate.is_resolved());
    // 绯红等宽描边 + 风险横幅。
    assert_eq!(gate.border_token(true), dark::SEMANTIC_DANGER_BORDER);
    assert_eq!(gate.border_token(false), light::SEMANTIC_DANGER_BORDER);
    assert_eq!(gate.banner(), Some(text::REDLINE_BANNER));
    assert!(ApprovalRisk::Routine.banner().is_none());
    let allow_once_label = ApprovalAction::AllowOnce.label();
    assert_eq!(
        allow_once_label,
        crate::i18n::timeline_text::APPROVAL_ALLOW_ONCE
    );
    assert_eq!(allow_once_label, "允许一次 (Enter)");
    assert!(!allow_once_label.contains('\u{21B5}'));
    assert!(ApprovalAction::AllowOnce.is_primary());
    assert!(!ApprovalAction::AllowSession.is_primary());
}

#[test]
fn reject_requires_guidance_before_taking_effect() {
    let mut gate = routine();
    assert_eq!(
        gate.resolve(
            ApprovalAction::RejectWithGuidance,
            ApprovalSource::Remote("iPhone 遥控端".to_string())
        ),
        ResolveOutcome::GuidanceRequired
    );
    assert!(gate.guidance_open());
    assert!(!gate.is_resolved());

    gate.set_guidance("改用 tempfile::TempDir，不要清理真实目录");
    assert_eq!(
        gate.resolve(
            ApprovalAction::RejectWithGuidance,
            ApprovalSource::Remote("iPhone 遥控端".to_string())
        ),
        ResolveOutcome::Applied
    );
    assert!(!gate.guidance_open());
    assert_eq!(
        gate.audit_line("22:41:08").as_deref(),
        Some("已拒绝并提交修改指引 (由 iPhone 遥控端 确认 · 22:41:08)")
    );
}

#[test]
fn cross_device_resolution_is_first_wins_and_idempotent() {
    let mut gate = routine();
    assert_eq!(
        gate.resolve(
            ApprovalAction::AllowOnce,
            ApprovalSource::Remote("iPhone 遥控端".to_string())
        ),
        ResolveOutcome::Applied
    );
    // 桌面端随后点击：幂等忽略，不覆盖先到决议。
    assert_eq!(
        gate.resolve(ApprovalAction::AllowOnce, ApprovalSource::Local),
        ResolveOutcome::AlreadyResolved
    );
    assert_eq!(
        gate.resolve(
            ApprovalAction::RejectWithGuidance,
            ApprovalSource::Remote("Android 遥控端".to_string())
        ),
        ResolveOutcome::AlreadyResolved
    );
    let resolution = gate.resolution().cloned();
    assert_eq!(
        resolution,
        Some(Resolution {
            action: ApprovalAction::AllowOnce,
            source: ApprovalSource::Remote("iPhone 遥控端".to_string()),
        })
    );
    assert_eq!(
        gate.audit_line("22:41:08").as_deref(),
        Some("已批准执行 (由 iPhone 遥控端 确认 · 22:41:08)")
    );
    // 已决议后焦点锁定在已采纳动作上。
    assert_eq!(gate.focused_action(), ApprovalAction::AllowOnce);
    // 未决议时没有审计行。
    assert_eq!(routine().audit_line("00:00:00"), None);
}

#[test]
fn session_allow_on_routine_card_is_accepted() {
    let mut gate = routine();
    assert_eq!(
        gate.resolve(ApprovalAction::AllowSession, ApprovalSource::Local),
        ResolveOutcome::Applied
    );
    assert_eq!(
        gate.audit_line("09:00:00").as_deref(),
        Some("已允许本会话同类操作 (由 桌面端 确认 · 09:00:00)")
    );
}

#[test]
fn collapse_progress_is_monotonic_and_reaches_one() {
    use crate::timeline::geometry::RESOLVE_COLLAPSE_MS;
    assert_eq!(RESOLVE_COLLAPSE_MS, 200);
    assert_eq!(collapse_progress(0), 0.0);
    assert_eq!(collapse_progress(RESOLVE_COLLAPSE_MS), 1.0);
    // 超出时长后钳到 1.0，中点应落在 0.5 附近（ease-in-out）。
    assert_eq!(collapse_progress(RESOLVE_COLLAPSE_MS * 10), 1.0);
    let mid = collapse_progress(RESOLVE_COLLAPSE_MS / 2);
    assert!((mid - 0.5).abs() < 1e-3);
    // 单调不减。
    let mut previous = 0.0;
    for ms in 0..=RESOLVE_COLLAPSE_MS {
        let value = collapse_progress(ms);
        assert!(value >= previous);
        previous = value;
    }
}

#[test]
fn ask_card_digit_shortcuts_and_single_select() {
    let mut card = AskCard::new(vec![AskQuestion::single(
        "需你确认架构选型",
        "时间线视图放在哪里？",
        two_options(),
    )]);
    assert_eq!(card.progress_label(), "问题 1 / 1 · 需你确认架构选型");
    // 数字快选 1-9。
    assert!(card.select_digit('1'));
    assert_eq!(card.selection(), &[0]);
    assert!(card.select_digit('3'));
    assert_eq!(card.selection(), &[2], "单选必须替换旧选择");
    // 0 与越界忽略。
    assert!(!card.select_digit('0'));
    assert!(!card.select_digit('x'));
    assert!(!card.select(9));
    assert_eq!(card.selection(), &[2]);
    assert_eq!(AskQuestion::digit_shortcut(0), Some('1'));
    assert_eq!(AskQuestion::digit_shortcut(8), Some('9'));
    assert_eq!(AskQuestion::digit_shortcut(9), None);
    assert!(card.can_submit());
}

#[test]
fn ask_card_multi_select_and_navigation_bounds() {
    let mut card = AskCard::new(vec![
        AskQuestion::multiple("可选多项", "选出所有适用项", two_options()),
        AskQuestion::single("第二题", "继续", two_options()),
    ]);
    // 多选切换。
    assert!(card.select(0));
    assert!(card.select(2));
    assert_eq!(card.selection(), &[0, 2]);
    assert!(card.select(0));
    assert_eq!(card.selection(), &[2]);

    // 未答完不得提交。
    assert!(!card.can_submit());
    // 上一题边界。
    assert!(!card.prev_question());
    assert!(card.next_question());
    assert_eq!(card.current(), 1);
    assert_eq!(card.progress_label(), "问题 2 / 2 · 第二题");
    // 末题边界。
    assert!(!card.next_question());

    // 自由补充也算作答。
    card.set_free_text("补充：需要与 M5-B 对齐");
    assert!(card.can_submit());

    let answers = card.answers();
    assert_eq!(answers.len(), 2);
    assert_eq!(answers[0].1, vec!["C：新建 crate".to_string()]);
    assert_eq!(answers[1].2, "补充：需要与 M5-B 对齐");
    assert_eq!(AskCard::option_min_height_px(), 44.0);
}

#[test]
fn gates_project_into_timeline_rows() {
    let routine_row = routine().row(1);
    assert_eq!(routine_row.kind, TimelineRowKind::ApprovalGate);
    assert_eq!(routine_row.tone, RowTone::NeedsInput);
    assert!(routine_row.expanded, "未决审批卡默认展开");
    assert_eq!(
        routine_row.subtitle.as_deref(),
        Some("cargo clippy -p soxu-desktop")
    );
    // 高危红线 → 绯红行。
    assert_eq!(redline().row(2).tone, RowTone::Danger);
    // 已决议 → 收拢成单行（不再默认展开）。
    let mut resolved = routine();
    resolved.resolve(ApprovalAction::AllowOnce, ApprovalSource::Local);
    assert!(!resolved.row(3).expanded);

    // 提问卡：琥珀 + 展开 + 正文行数 = 选项数。
    let card = AskCard::new(vec![AskQuestion::single(
        "需你确认架构选型",
        "放哪里？",
        two_options(),
    )]);
    let row = card.row(4);
    assert_eq!(row.kind, TimelineRowKind::AskQuestion);
    assert_eq!(row.tone, RowTone::NeedsInput);
    assert_eq!(row.body_lines, 3);
    assert!(row.expanded);
}

#[test]
fn empty_ask_card_is_safe() {
    let mut card = AskCard::new(Vec::new());
    assert_eq!(card.total(), 0);
    assert_eq!(card.current_question(), None);
    assert!(!card.next_question());
    assert!(!card.prev_question());
    assert!(!card.select(0));
    assert!(!card.select_digit('1'));
    assert!(card.selection().is_empty());
    assert!(card.free_text().is_empty());
    assert_eq!(card.progress_label(), "问题 1 / 0 · ");
    assert!(card.answers().is_empty());
}

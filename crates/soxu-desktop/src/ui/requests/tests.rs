use super::*;
use chrono::Utc;
use soxu_protocol::{
    ActionableError, ComposerChipKind, ErrorCode, QueuedMessageItem, RpcResultData,
};

fn failed(summary: &str) -> RequestOutcome {
    RequestOutcome::Failed(Box::new(ActionableError::new(
        ErrorCode::InternalError,
        summary,
        "本次操作未生效",
        "重试一次",
    )))
}

#[test]
fn resolve_returns_kind_and_removes_entry() {
    let mut tracker = RequestTracker::new();
    tracker.begin("desktop-rpc-1", PendingRequestKind::CreateQuickChat);
    assert_eq!(tracker.len(), 1);

    let resolution = tracker
        .resolve(
            "desktop-rpc-1",
            RequestOutcome::Ok(Box::new(RpcResultData::Ack)),
        )
        .expect("已登记的请求必须能结算");
    assert_eq!(resolution.kind, PendingRequestKind::CreateQuickChat);
    assert!(resolution.outcome.is_ok());
    assert!(tracker.is_empty());
    assert_eq!(tracker.ignored(), 0);
}

#[test]
fn unknown_request_id_is_ignored_and_counted() {
    let mut tracker = RequestTracker::new();
    tracker.begin("desktop-rpc-1", PendingRequestKind::Other);

    assert!(tracker.resolve("desktop-rpc-9", failed("x")).is_none());
    assert_eq!(tracker.ignored(), 1);
    assert_eq!(tracker.len(), 1, "未知 ID 不得影响已登记请求");

    // 同一 ID 只结算一次。
    assert!(tracker.resolve("desktop-rpc-1", failed("x")).is_some());
    assert!(tracker.resolve("desktop-rpc-1", failed("x")).is_none());
    assert_eq!(tracker.ignored(), 2);
}

#[test]
fn resolve_many_fails_every_listed_request_once() {
    let mut tracker = RequestTracker::new();
    for (id, kind) in [
        ("desktop-rpc-1", PendingRequestKind::CreateQuickChat),
        ("desktop-rpc-2", PendingRequestKind::GetStateSnapshot),
        ("desktop-rpc-3", PendingRequestKind::CreateSession),
    ] {
        tracker.begin(id, kind);
    }

    let ids = vec![
        "desktop-rpc-1".to_string(),
        "desktop-rpc-2".to_string(),
        "desktop-rpc-3".to_string(),
        "desktop-rpc-404".to_string(),
    ];
    let resolved = tracker.resolve_many(&ids, failed("连接中断"));
    assert_eq!(resolved.len(), 3, "只有已登记的 ID 会被结算");
    let kinds: Vec<PendingRequestKind> = resolved.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        vec![
            PendingRequestKind::CreateQuickChat,
            PendingRequestKind::GetStateSnapshot,
            PendingRequestKind::CreateSession,
        ]
    );
    assert!(tracker.is_empty());
    assert_eq!(tracker.ignored(), 1, "未登记的 ID 记入忽略计数");
    for resolution in resolved {
        let error = resolution.outcome.error().expect("断线必须是失败结局");
        assert!(!error.remediation_zh.is_empty());
    }
}

#[test]
fn drain_all_clears_pending_with_actionable_error() {
    let mut tracker = RequestTracker::new();
    tracker.begin("desktop-rpc-1", PendingRequestKind::Other);
    tracker.begin("desktop-rpc-2", PendingRequestKind::Other);

    let drained = tracker.drain_all("应用窗口已关闭");
    assert_eq!(drained.len(), 2);
    assert!(tracker.is_empty());
    for resolution in drained {
        let error = resolution.outcome.error().expect("必须给出失败");
        assert!(error.summary_zh.contains("应用窗口已关闭"));
        assert!(!error.remediation_zh.is_empty());
    }
}

#[test]
fn labels_are_never_empty() {
    for kind in [
        PendingRequestKind::CreateQuickChat,
        PendingRequestKind::CreateSession,
        PendingRequestKind::GetStateSnapshot,
        PendingRequestKind::Other,
    ] {
        assert!(!kind.success_label().is_empty());
        assert!(!kind.failure_title().is_empty());
    }
}

#[test]
fn write_contexts_survive_until_their_own_request_resolves() {
    let item = QueuedMessageItem {
        queue_id: "q1".to_owned(),
        session_id: "s1".to_owned(),
        text: "稍后再发".to_owned(),
        chips: vec![ComposerChip {
            id: "chip-1".to_owned(),
            kind: ComposerChipKind::File,
            label: "main.rs".to_owned(),
            path_or_ref: Some("src/main.rs".to_owned()),
            target_agent: None,
            target_model: None,
            target_thinking: None,
        }],
        behavior: ActiveTurnBehavior::Queue,
        created_at: Utc::now(),
    };
    let context = RequestContext::CancelQueued {
        session_id: "s1".to_owned(),
        index: 2,
        item: item.clone(),
        refill: true,
    };
    let mut tracker = RequestTracker::new();
    tracker.begin_with_context(
        "desktop-rpc-write",
        PendingRequestKind::CancelQueuedTurn,
        Some(context.clone()),
    );
    tracker.begin(
        "desktop-rpc-unrelated",
        PendingRequestKind::GetStateSnapshot,
    );

    assert_eq!(
        tracker.context_of("desktop-rpc-write"),
        Some(&context),
        "请求发起时的回滚上下文必须保持原样"
    );
    assert!(tracker.context_of("desktop-rpc-unrelated").is_none());

    let resolution = tracker
        .resolve("desktop-rpc-write", failed("队列取消失败"))
        .expect("已登记请求应恰好结算一次");
    assert_eq!(resolution.kind, PendingRequestKind::CancelQueuedTurn);
    assert_eq!(resolution.context, Some(context));
    assert_eq!(tracker.len(), 1, "不同请求的上下文不得串扰");
    assert_eq!(
        tracker.kind_of("desktop-rpc-unrelated"),
        Some(PendingRequestKind::GetStateSnapshot)
    );
}

#[test]
fn permission_and_approval_contexts_keep_rollback_inputs() {
    let mut tracker = RequestTracker::new();
    tracker.begin_with_context(
        "permission",
        PendingRequestKind::SwitchSessionCapabilities,
        Some(RequestContext::PermissionSwitch {
            session_id: "s1".to_owned(),
            requested: PermissionLevel::ReadOnly,
            previous: PermissionLevel::Ask,
        }),
    );
    tracker.begin_with_context(
        "approval",
        PendingRequestKind::ResolveApproval,
        Some(RequestContext::ResolveApproval {
            approval_id: "a1".to_owned(),
            action: ApprovalResolutionKind::RejectWithGuidance,
            guidance_note: Some("改用只读命令".to_owned()),
        }),
    );
    tracker.begin_with_context(
        "input",
        PendingRequestKind::SubmitUserInput,
        Some(RequestContext::SubmitUserInput {
            request_id: "ask-1".to_owned(),
        }),
    );

    assert!(matches!(
        tracker.context_of("permission"),
        Some(RequestContext::PermissionSwitch {
            requested: PermissionLevel::ReadOnly,
            previous: PermissionLevel::Ask,
            ..
        })
    ));
    assert!(matches!(
        tracker.context_of("approval"),
        Some(RequestContext::ResolveApproval {
            action: ApprovalResolutionKind::RejectWithGuidance,
            guidance_note: Some(note),
            ..
        }) if note == "改用只读命令"
    ));
    assert_eq!(
        tracker.context_of("input"),
        Some(&RequestContext::SubmitUserInput {
            request_id: "ask-1".to_owned(),
        })
    );
}

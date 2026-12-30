//! 桌面端写命令的唯一构造点。
//!
//! UI 事件只提供已校验的字段；本模块负责把它们装配成协议 v1 的
//! [`RpcCommand`]。集中在这里可以让线缆形状、`resolved_by` 与
//! 时间戳来源在无窗口环境下被真实回归。

use soxu_protocol::{
    ActiveTurnBehavior, ApprovalResolutionKind, ComposerChip, HandoffScopeOptions,
    HandoffSelection, PendingUserInputAnswer, PermissionLevel, RpcCommand, ThinkingEffort,
};

/// 使用快速对话默认驱动创建无项目会话。
pub fn create_quick_chat() -> RpcCommand {
    RpcCommand::CreateQuickChat {
        title: None,
        agent_id: "claude".to_owned(),
        model_id: None,
        permission: None,
        thinking: None,
    }
}

/// 为新建会话补齐缺省权限；守护进程的 reconcile 负责能力回退。
pub(crate) fn with_default_permission(
    mut command: RpcCommand,
    default: PermissionLevel,
) -> RpcCommand {
    match &mut command {
        RpcCommand::CreateSession { permission, .. }
        | RpcCommand::CreateQuickChat { permission, .. } => {
            permission.get_or_insert(default);
        }
        _ => {}
    }
    command
}

/// 提交新回合，或按运行中投递方式发送 Queue / Steer / Interrupt。
#[allow(clippy::too_many_arguments)]
pub fn submit_turn(
    session_id: String,
    text: String,
    chips: Vec<ComposerChip>,
    behavior: ActiveTurnBehavior,
    handoff: Option<HandoffSelection>,
    handoff_scope: Option<HandoffScopeOptions>,
) -> RpcCommand {
    RpcCommand::SubmitTurn {
        session_id,
        text,
        chips,
        behavior,
        handoff,
        handoff_scope,
    }
}

/// 停止当前会话的活跃回合。
pub fn stop_turn(session_id: String) -> RpcCommand {
    RpcCommand::StopTurn { session_id }
}

/// 切换当前会话的权限及能力组合。
#[allow(clippy::too_many_arguments)]
pub fn switch_session_capabilities(
    session_id: String,
    agent_id: String,
    model_id: String,
    permission: PermissionLevel,
    thinking: Option<ThinkingEffort>,
    behavior: ActiveTurnBehavior,
) -> RpcCommand {
    RpcCommand::SwitchSessionCapabilities {
        session_id,
        agent_id,
        model_id: (!model_id.is_empty()).then_some(model_id),
        permission: Some(permission),
        thinking,
        behavior,
    }
}

/// 取消一条待发队列条目。
pub fn cancel_queued_turn(session_id: String, queue_id: String) -> RpcCommand {
    RpcCommand::CancelQueuedTurn {
        session_id,
        queue_id,
    }
}

/// 把一条待发队列条目提级为 Steer 或 Interrupt。
pub fn promote_queued_turn(
    session_id: String,
    queue_id: String,
    target_behavior: ActiveTurnBehavior,
) -> RpcCommand {
    RpcCommand::PromoteQueuedTurn {
        session_id,
        queue_id,
        target_behavior,
    }
}

/// 提交审批决议；桌面端是唯一允许的审计来源。
pub fn resolve_approval(
    approval_id: String,
    resolution: ApprovalResolutionKind,
    guidance_note: Option<String>,
) -> RpcCommand {
    RpcCommand::ResolveApproval {
        approval_id,
        resolution,
        guidance_note,
        resolved_by: "soxu-desktop".to_owned(),
    }
}

/// 提交结构化提问答案。
pub fn submit_user_input(answer: PendingUserInputAnswer) -> RpcCommand {
    RpcCommand::SubmitUserInput(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use soxu_protocol::{ComposerChipKind, PendingUserInputAnswerItem};

    fn wire(command: RpcCommand) -> Value {
        serde_json::to_value(command).expect("命令必须可序列化")
    }

    fn chip() -> ComposerChip {
        ComposerChip {
            id: "file-1".to_owned(),
            kind: ComposerChipKind::File,
            label: "main.rs".to_owned(),
            path_or_ref: Some("src/main.rs".to_owned()),
            target_agent: None,
            target_model: None,
            target_thinking: None,
        }
    }

    #[test]
    fn creation_defaults_preserve_explicit_permission() {
        let quick = with_default_permission(create_quick_chat(), PermissionLevel::ReadOnly);
        assert!(matches!(
            quick,
            RpcCommand::CreateQuickChat {
                permission: Some(PermissionLevel::ReadOnly),
                ..
            }
        ));
        let create = RpcCommand::CreateSession {
            target: soxu_protocol::SessionTarget::Workspace {
                workspace_id: "fixture".into(),
            },
            title: None,
            agent_id: "claude".into(),
            model_id: None,
            permission: Some(PermissionLevel::Plan),
            thinking: None,
        };
        assert_eq!(
            with_default_permission(create.clone(), PermissionLevel::AutoEdit),
            create
        );
    }

    #[test]
    fn submit_turn_preserves_handoff_and_behavior() {
        let command = submit_turn(
            "s1".to_owned(),
            "检查实现".to_owned(),
            vec![chip()],
            ActiveTurnBehavior::Steer,
            Some(HandoffSelection {
                target_agent: "claude".to_owned(),
                target_model: "sonnet".to_owned(),
                target_thinking: Some(ThinkingEffort::High),
            }),
            Some(HandoffScopeOptions::default()),
        );
        assert_eq!(
            wire(command),
            json!({
                "method": "submit_turn",
                "params": {
                    "session_id": "s1",
                    "text": "检查实现",
                    "chips": [{
                        "id": "file-1",
                        "kind": "file",
                        "label": "main.rs",
                        "path_or_ref": "src/main.rs",
                        "target_agent": null,
                        "target_model": null,
                        "target_thinking": null
                    }],
                    "behavior": "steer",
                    "handoff": {
                        "target_agent": "claude",
                        "target_model": "sonnet",
                        "target_thinking": "high"
                    },
                    "handoff_scope": {
                        "summary_turns": 3,
                        "include_uncommitted_diff_paths": true,
                        "spawn_worktree": false
                    }
                }
            })
        );
    }

    #[test]
    fn queue_cancel_and_promote_have_exact_methods() {
        assert_eq!(
            wire(cancel_queued_turn("s1".to_owned(), "q1".to_owned())),
            json!({
                "method": "cancel_queued_turn",
                "params": { "session_id": "s1", "queue_id": "q1" }
            })
        );
        assert_eq!(
            wire(promote_queued_turn(
                "s1".to_owned(),
                "q1".to_owned(),
                ActiveTurnBehavior::Interrupt,
            )),
            json!({
                "method": "promote_queued_turn",
                "params": {
                    "session_id": "s1",
                    "queue_id": "q1",
                    "target_behavior": "interrupt"
                }
            })
        );
    }

    #[test]
    fn approval_and_user_input_keep_audit_contract() {
        assert_eq!(
            wire(resolve_approval(
                "a1".to_owned(),
                ApprovalResolutionKind::RejectWithGuidance,
                Some("改用只读命令".to_owned()),
            )),
            json!({
                "method": "resolve_approval",
                "params": {
                    "approval_id": "a1",
                    "resolution": "reject_with_guidance",
                    "guidance_note": "改用只读命令",
                    "resolved_by": "soxu-desktop"
                }
            })
        );

        let answer = PendingUserInputAnswer {
            request_id: "ask-1".to_owned(),
            answers: vec![PendingUserInputAnswerItem {
                question_id: "question-1".to_owned(),
                selected_option_ids: vec!["option-1".to_owned()],
                custom_note: Some("补充".to_owned()),
            }],
            submitted_at: chrono::DateTime::from_timestamp(1_700_000_000, 0)
                .expect("固定时间戳应有效"),
        };
        assert_eq!(
            wire(submit_user_input(answer)),
            json!({
                "method": "submit_user_input",
                "params": {
                    "request_id": "ask-1",
                    "answers": [{
                        "question_id": "question-1",
                        "selected_option_ids": ["option-1"],
                        "custom_note": "补充"
                    }],
                    "submitted_at": "2023-11-14T22:13:20Z"
                }
            })
        );
    }
}

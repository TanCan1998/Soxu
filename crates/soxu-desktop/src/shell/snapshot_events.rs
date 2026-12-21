//! 将有序、未被刷新覆盖的领域事件折叠到壳层快照。
//!
//! [`apply`] 是生产壳层与端到端测试共用的唯一折叠入口：测试不得在侧旁复制一份
//! 折叠逻辑，否则生产漏折叠会被副本掩盖。

use std::sync::Arc;

use soxu_protocol::{DaemonEvent, StateSnapshot};

/// 将一条领域事件折叠进当前投影快照；返回是否改变了快照内容。
///
/// 仅处理影响 `StateSnapshot` 字段的事件：未知或纯时间线/运行态事件返回 `false`。
pub fn apply(snapshot: &mut Arc<StateSnapshot>, event: &DaemonEvent) -> bool {
    if let DaemonEvent::SnapshotSynced(current) = event {
        *snapshot = Arc::new(current.clone());
        return true;
    }
    match event {
        DaemonEvent::ProjectUpdated(project) => {
            insert(&mut Arc::make_mut(snapshot).projects, project, |item| {
                &item.project_id
            })
        }
        DaemonEvent::WorkspaceUpdated(workspace) => {
            insert(&mut Arc::make_mut(snapshot).workspaces, workspace, |item| {
                &item.workspace_id
            })
        }
        DaemonEvent::QuickChatUpdated(chat) => {
            insert(&mut Arc::make_mut(snapshot).quick_chats, chat, |item| {
                &item.chat_id
            })
        }
        DaemonEvent::SessionUpdated(session) => {
            insert(&mut Arc::make_mut(snapshot).sessions, session, |item| {
                &item.session_id
            })
        }
        DaemonEvent::ApprovalRequested(approval) => insert(
            &mut Arc::make_mut(snapshot).pending_approvals,
            approval,
            |item| &item.approval_id,
        ),
        DaemonEvent::ApprovalResolved { approval_id, .. } => Arc::make_mut(snapshot)
            .pending_approvals
            .retain(|item| item.approval_id != *approval_id),
        DaemonEvent::UserInputRequested(input) => {
            insert(&mut Arc::make_mut(snapshot).pending_inputs, input, |item| {
                &item.request_id
            })
        }
        DaemonEvent::UserInputSubmitted(input) => Arc::make_mut(snapshot)
            .pending_inputs
            .retain(|item| item.request_id != input.request_id),
        DaemonEvent::SubagentUpdated(subagent) => {
            insert(&mut Arc::make_mut(snapshot).subagents, subagent, |item| {
                &item.subagent_id
            })
        }
        DaemonEvent::PairingDeviceUpdated(device) => insert(
            &mut Arc::make_mut(snapshot).paired_devices,
            device,
            |item| &item.device_id,
        ),
        DaemonEvent::PreferencesChanged(preferences) => {
            Arc::make_mut(snapshot).preferences = preferences.clone()
        }
        _ => return false,
    }
    true
}

fn insert<T: Clone>(items: &mut Vec<T>, value: &T, id: impl Fn(&T) -> &str) {
    if let Some(current) = items.iter_mut().find(|item| id(item) == id(value)) {
        current.clone_from(value);
    } else {
        items.push(value.clone());
    }
}

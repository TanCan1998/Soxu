//! 首屏快照投影：状态栏计数与快照持有（纯内存、只读）。
//!
//! 只跟踪计数所需的标识集合，绝不把事件流本身留在内存里；
//! 集合有硬上限 [`MAX_TRACKED_IDS`]，超限后停止登记新标识并标记饱和
//! （计数可能少计，但内存不随事件流增长）。

use std::collections::HashSet;
use std::sync::Arc;

use soxu_protocol::{DaemonEvent, StateSnapshot};

/// 单类标识跟踪上限（项目/工作区/会话/待审批各自独立计算）。
pub const MAX_TRACKED_IDS: usize = 4096;

/// 状态栏展示的四类计数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotCounts {
    pub projects: usize,
    pub workspaces: usize,
    pub sessions: usize,
    pub pending_approvals: usize,
}

impl SnapshotCounts {
    /// 直接从快照推导（归档的工作区/会话不计入）。
    pub fn from_snapshot(snapshot: &StateSnapshot) -> Self {
        Self {
            projects: snapshot.projects.len().min(MAX_TRACKED_IDS),
            workspaces: snapshot
                .workspaces
                .iter()
                .filter(|workspace| !workspace.archived)
                .count()
                .min(MAX_TRACKED_IDS),
            sessions: snapshot
                .sessions
                .iter()
                .filter(|session| !session.archived)
                .count()
                .min(MAX_TRACKED_IDS),
            pending_approvals: snapshot.pending_approvals.len().min(MAX_TRACKED_IDS),
        }
    }
}

/// 快照 + 增量事件推导出的只读视图模型。
#[derive(Debug, Default)]
pub struct DaemonProjection {
    snapshot: Option<Arc<StateSnapshot>>,
    project_ids: HashSet<String>,
    workspace_ids: HashSet<String>,
    session_ids: HashSet<String>,
    approval_ids: HashSet<String>,
    /// 某类标识超过跟踪上限后置真：计数退化为「至少这么多」。
    saturated: bool,
}

impl DaemonProjection {
    /// 应用一次全量快照（建连/重连首屏）。
    pub fn apply_snapshot(&mut self, snapshot: Arc<StateSnapshot>) {
        let saturated = snapshot.projects.len() > MAX_TRACKED_IDS
            || snapshot.workspaces.len() > MAX_TRACKED_IDS
            || snapshot.sessions.len() > MAX_TRACKED_IDS
            || snapshot.pending_approvals.len() > MAX_TRACKED_IDS;

        self.project_ids = snapshot
            .projects
            .iter()
            .take(MAX_TRACKED_IDS)
            .map(|project| project.project_id.clone())
            .collect();
        self.workspace_ids = snapshot
            .workspaces
            .iter()
            .filter(|workspace| !workspace.archived)
            .take(MAX_TRACKED_IDS)
            .map(|workspace| workspace.workspace_id.clone())
            .collect();
        self.session_ids = snapshot
            .sessions
            .iter()
            .filter(|session| !session.archived)
            .take(MAX_TRACKED_IDS)
            .map(|session| session.session_id.clone())
            .collect();
        self.approval_ids = snapshot
            .pending_approvals
            .iter()
            .take(MAX_TRACKED_IDS)
            .map(|approval| approval.approval_id.clone())
            .collect();
        self.saturated = saturated;
        self.snapshot = Some(snapshot);
    }

    /// 应用一条已通过游标门控的事件。
    pub fn apply_event(&mut self, event: &DaemonEvent) {
        match event {
            DaemonEvent::SnapshotSynced(snapshot) => {
                self.apply_snapshot(Arc::new(snapshot.clone()));
            }
            DaemonEvent::ProjectUpdated(project) => {
                insert_capped(
                    &mut self.project_ids,
                    &mut self.saturated,
                    &project.project_id,
                );
            }
            DaemonEvent::WorkspaceUpdated(workspace) => {
                if workspace.archived {
                    self.workspace_ids.remove(&workspace.workspace_id);
                } else {
                    insert_capped(
                        &mut self.workspace_ids,
                        &mut self.saturated,
                        &workspace.workspace_id,
                    );
                }
            }
            DaemonEvent::SessionUpdated(session) => {
                if session.archived {
                    self.session_ids.remove(&session.session_id);
                } else {
                    insert_capped(
                        &mut self.session_ids,
                        &mut self.saturated,
                        &session.session_id,
                    );
                }
            }
            DaemonEvent::ApprovalRequested(approval) => {
                insert_capped(
                    &mut self.approval_ids,
                    &mut self.saturated,
                    &approval.approval_id,
                );
            }
            DaemonEvent::ApprovalResolved { approval_id, .. } => {
                self.approval_ids.remove(approval_id);
            }
            _ => {}
        }
    }

    /// 最近一次全量快照（首屏渲染用；后续增量不复制快照）。
    pub fn snapshot(&self) -> Option<&Arc<StateSnapshot>> {
        self.snapshot.as_ref()
    }

    pub fn has_snapshot(&self) -> bool {
        self.snapshot.is_some()
    }

    /// 标识跟踪是否已饱和（计数可能少计）。
    pub fn saturated(&self) -> bool {
        self.saturated
    }

    pub fn counts(&self) -> SnapshotCounts {
        SnapshotCounts {
            projects: self.project_ids.len(),
            workspaces: self.workspace_ids.len(),
            sessions: self.session_ids.len(),
            pending_approvals: self.approval_ids.len(),
        }
    }
}

fn insert_capped(set: &mut HashSet<String>, saturated: &mut bool, id: &str) {
    if set.contains(id) {
        return;
    }
    if set.len() >= MAX_TRACKED_IDS {
        *saturated = true;
        return;
    }
    set.insert(id.to_owned());
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use soxu_protocol::{
        ApprovalItemSnapshot, PermissionLevel, ProjectSummary, SessionSummary, SessionTarget,
        TurnLifecycleState, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary,
    };

    fn project(id: &str) -> ProjectSummary {
        ProjectSummary {
            project_id: id.to_owned(),
            name: id.to_owned(),
            display_path: "~/work".to_owned(),
            root_path: "/work".to_owned(),
            is_git_repo: true,
            default_branch: Some("main".to_owned()),
            aggregated_bucket: WorkspaceBucket::Done,
            workspace_count: 1,
        }
    }

    fn workspace(id: &str, archived: bool) -> WorkspaceSummary {
        WorkspaceSummary {
            workspace_id: id.to_owned(),
            project_id: "p1".to_owned(),
            project_name: "p1".to_owned(),
            display_path: "~/work/p1".to_owned(),
            branch: "main".to_owned(),
            isolation: WorkspaceIsolation::Local,
            agent_id: "claude".to_owned(),
            model_id: "m".to_owned(),
            bucket: WorkspaceBucket::Done,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: Utc::now(),
        }
    }

    fn session(id: &str, archived: bool) -> SessionSummary {
        SessionSummary {
            session_id: id.to_owned(),
            target: SessionTarget::QuickChat {
                chat_id: "q1".to_owned(),
            },
            title: id.to_owned(),
            agent_id: "claude".to_owned(),
            model_id: "m".to_owned(),
            thinking: None,
            permission: PermissionLevel::Ask,
            lifecycle: TurnLifecycleState::Idle,
            bucket: WorkspaceBucket::Done,
            archived,
            native_session_id: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn approval(id: &str) -> ApprovalItemSnapshot {
        ApprovalItemSnapshot {
            approval_id: id.to_owned(),
            session_id: "s1".to_owned(),
            target: SessionTarget::QuickChat {
                chat_id: "q1".to_owned(),
            },
            branch_label: "main".to_owned(),
            agent_id: "claude".to_owned(),
            tool_kind: "shell".to_owned(),
            command_or_target: "ls".to_owned(),
            risk_note: String::new(),
            high_risk: false,
            allow_session_permitted: true,
            diff_preview: Vec::new(),
            audit: None,
            created_at: Utc::now(),
        }
    }

    #[test]
    fn snapshot_counts_exclude_archived_children() {
        let snapshot = StateSnapshot {
            projects: vec![project("p1")],
            workspaces: vec![workspace("w1", false), workspace("w2", true)],
            sessions: vec![session("s1", false), session("s2", true)],
            pending_approvals: vec![approval("a1")],
            ..StateSnapshot::default()
        };
        assert_eq!(
            SnapshotCounts::from_snapshot(&snapshot),
            SnapshotCounts {
                projects: 1,
                workspaces: 1,
                sessions: 1,
                pending_approvals: 1,
            }
        );
    }

    #[test]
    fn events_move_counts_without_growing_memory() {
        let snapshot = StateSnapshot {
            projects: vec![project("p1")],
            workspaces: vec![workspace("w1", false)],
            sessions: vec![session("s1", false)],
            pending_approvals: vec![approval("a1")],
            ..StateSnapshot::default()
        };
        let mut projection = DaemonProjection::default();
        projection.apply_snapshot(Arc::new(snapshot));
        assert_eq!(
            projection.counts(),
            SnapshotCounts {
                projects: 1,
                workspaces: 1,
                sessions: 1,
                pending_approvals: 1,
            }
        );

        projection.apply_event(&DaemonEvent::ApprovalRequested(approval("a2")));
        projection.apply_event(&DaemonEvent::ApprovalRequested(approval("a2")));
        assert_eq!(
            projection.counts().pending_approvals,
            2,
            "同一 id 不重复计数"
        );

        projection.apply_event(&DaemonEvent::ApprovalResolved {
            approval_id: "a1".to_owned(),
            session_id: "s1".to_owned(),
            audit: soxu_protocol::ApprovalAuditRecord {
                resolution: soxu_protocol::ApprovalResolutionKind::ApproveOnce,
                resolved_by: "desktop".to_owned(),
                guidance_note: None,
                resolved_at: Utc::now(),
            },
        });
        assert_eq!(projection.counts().pending_approvals, 1);

        projection.apply_event(&DaemonEvent::SessionUpdated(session("s1", true)));
        assert_eq!(projection.counts().sessions, 0);
        projection.apply_event(&DaemonEvent::SessionUpdated(session("s1", false)));
        assert_eq!(projection.counts().sessions, 1);

        projection.apply_event(&DaemonEvent::WorkspaceUpdated(workspace("w2", false)));
        assert_eq!(projection.counts().workspaces, 2);
        projection.apply_event(&DaemonEvent::WorkspaceUpdated(workspace("w1", true)));
        assert_eq!(projection.counts().workspaces, 1);
        assert!(!projection.saturated());
    }

    #[test]
    fn snapshot_replaces_previous_state() {
        let mut projection = DaemonProjection::default();
        projection.apply_snapshot(Arc::new(StateSnapshot {
            projects: vec![project("p1"), project("p2")],
            ..StateSnapshot::default()
        }));
        assert_eq!(projection.counts().projects, 2);

        projection.apply_snapshot(Arc::new(StateSnapshot {
            projects: vec![project("p3")],
            ..StateSnapshot::default()
        }));
        assert_eq!(projection.counts().projects, 1);
        assert!(projection.has_snapshot());
        assert_eq!(
            projection
                .snapshot()
                .map(|snapshot| snapshot.projects.len()),
            Some(1)
        );
    }
}

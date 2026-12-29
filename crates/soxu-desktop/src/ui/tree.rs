//! 左栏树构造：由 Daemon 快照生成「快速对话 / 项目 → 工作区 / 已归档」扁平行序列。
//!
//! 设计要点（`pages/01-desktop-workbench.md` §二）：
//! - **树只描述「是什么」**：每行给出深度、是否可展开、状态点与计数徽章；
//!   展开/折叠与选中由 [`crate::ui::state::WorkbenchState`] 持有，本模块不改状态；
//! - **状态点与页签同源**：都用 [`TreeStatus`]（= 页签状态语义），避免两套判定；
//! - **排序可预期**：项目按聚合状态桶优先级、再按名称；工作区按状态桶优先级、
//!   再按 `updated_at` 倒序，保证同一快照两次构造结果逐行一致；
//! - **空态必须可操作**：无快照时给出 `Empty(NoDaemon)` 行，而不是渲染空白左栏。
//!
//! 纯内存、零 I/O，可在无 GPU 环境完整单测。

use std::collections::BTreeSet;

use soxu_protocol::{
    ProjectSummary, QuickChatSummary, SessionSummary, StateSnapshot, WorkspaceBucket,
    WorkspaceSummary,
};

use crate::i18n::LocalizedStr;
use crate::i18n::wave_f1_text as copy;
use crate::ui::tabs::TabStatus;

/// 左栏行状态（与页签状态同源）。
pub type TreeStatus = TabStatus;

/// 一行左栏内容的语义种类。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SidebarRowKind {
    /// 分组头：「快速对话」。
    QuickChatGroup,
    /// 无项目快速对话。
    QuickChat {
        /// 快速对话标识。
        chat_id: String,
    },
    /// 一级节点：项目文件夹。
    Project {
        /// 项目标识。
        project_id: String,
    },
    /// 二级节点：工作区 / Worktree。
    Workspace {
        /// 工作区标识。
        workspace_id: String,
        /// 所属项目标识。
        project_id: String,
    },
    /// 分组头：「已归档」。
    ArchivedGroup,
    /// 已归档工作区。
    ArchivedWorkspace {
        /// 工作区标识。
        workspace_id: String,
    },
    /// 已归档快速对话。
    ArchivedQuickChat { chat_id: String },
    /// 已归档会话。
    ArchivedSession {
        /// 会话标识。
        session_id: String,
    },
    /// 空态行（无快照 / 无项目）。
    Empty {
        /// 空态原因。
        reason: EmptyReason,
    },
}

/// 左栏空态原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyReason {
    /// 守护进程未连接，拿不到快照。
    NoDaemon,
    /// 已连接但没有任何项目与工作区。
    NoProjects,
}

impl EmptyReason {
    /// 空态主文案（可操作提示由视图补齐）。
    pub const fn label(self) -> LocalizedStr {
        match self {
            Self::NoDaemon => copy::ui::NO_DAEMON,
            Self::NoProjects => copy::ui::NO_PROJECTS,
        }
    }
}

/// 一行左栏内容。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarRow {
    /// 语义种类。
    pub kind: SidebarRowKind,
    /// 主文案。
    pub label: String,
    /// 次要文案（项目脱敏路径、分支名等）。
    pub subtitle: Option<String>,
    /// 运行意图第二行（运行中 / 待输入工作区的意图摘要，供左栏双行展示）。
    pub intent: Option<String>,
    /// 状态圆点。
    pub status: TreeStatus,
    /// 缩进层级（`0` 为分组头/一级节点，`1` 为二级节点）。
    pub depth: u8,
    /// 是否可展开（分组头与项目节点）。
    pub expandable: bool,
    /// 当前是否展开。
    pub expanded: bool,
    /// 右侧计数徽章（待审批 / 失败 / 归档数量）。
    pub badge: Option<u32>,
    /// 是否为当前选中的行。
    pub active: bool,
    /// 是否为归档区行（渲染为低饱和）。
    pub archived: bool,
    /// 工作区是否处于异常/失败态（渲染左栏异常恢复卡）。
    pub needs_recovery: bool,
    /// 工作区异常原因摘要（存在错误提示时非空）。
    pub recovery_reason: Option<String>,
}

impl SidebarRow {
    /// 稳定行标识（用于 GPUI 元素 ID 与点击命中的 ID）。
    pub fn id(&self) -> String {
        match &self.kind {
            SidebarRowKind::QuickChatGroup => "group:quick-chat".to_owned(),
            SidebarRowKind::QuickChat { chat_id } => format!("quick-chat:{chat_id}"),
            SidebarRowKind::Project { project_id } => format!("project:{project_id}"),
            SidebarRowKind::Workspace { workspace_id, .. } => format!("workspace:{workspace_id}"),
            SidebarRowKind::ArchivedGroup => "group:archived".to_owned(),
            SidebarRowKind::ArchivedWorkspace { workspace_id } => {
                format!("archived-workspace:{workspace_id}")
            }
            SidebarRowKind::ArchivedQuickChat { chat_id } => format!("archived-chat:{chat_id}"),
            SidebarRowKind::ArchivedSession { session_id } => {
                format!("archived-session:{session_id}")
            }
            SidebarRowKind::Empty { .. } => "row:empty".to_owned(),
        }
    }

    /// 该行对应的展开键（分组/项目节点用于持久化展开态）。
    pub fn expand_key(&self) -> Option<String> {
        match &self.kind {
            SidebarRowKind::QuickChatGroup => Some("quick-chat".to_owned()),
            SidebarRowKind::Project { project_id } => Some(format!("project:{project_id}")),
            SidebarRowKind::ArchivedGroup => Some("archived".to_owned()),
            _ => None,
        }
    }
}

/// 左栏树的构造参数。
#[derive(Clone, Copy, Debug, Default)]
pub struct SidebarTree;

impl SidebarTree {
    /// 由快照构造扁平行序列。
    pub fn build(
        snapshot: Option<&StateSnapshot>,
        expanded: &BTreeSet<String>,
        active_workspace: Option<&str>,
        active_session: Option<&str>,
    ) -> Vec<SidebarRow> {
        let Some(snapshot) = snapshot else {
            return vec![empty_row(EmptyReason::NoDaemon)];
        };

        let mut rows = Vec::new();
        let mut quick_chats: Vec<&QuickChatSummary> = snapshot
            .quick_chats
            .iter()
            .filter(|chat| !chat.archived)
            .collect();
        quick_chats.sort_by(|left, right| {
            left.bucket
                .priority_rank()
                .cmp(&right.bucket.priority_rank())
                .then_with(|| left.title.cmp(&right.title))
        });

        let quick_chat_count = quick_chats.len();
        let quick_expanded = expanded.contains("quick-chat");
        rows.push(SidebarRow {
            kind: SidebarRowKind::QuickChatGroup,
            label: copy::ui::QUICK_CHAT.to_owned(),
            subtitle: None,
            intent: None,
            status: TreeStatus::Idle,
            depth: 0,
            expandable: true,
            expanded: quick_expanded,
            badge: Some(quick_chats.len() as u32),
            active: false,
            archived: false,
            needs_recovery: false,
            recovery_reason: None,
        });
        if quick_expanded {
            for chat in quick_chats {
                let active = active_session == Some(chat.chat_id.as_str());
                rows.push(SidebarRow {
                    kind: SidebarRowKind::QuickChat {
                        chat_id: chat.chat_id.clone(),
                    },
                    label: chat.title.clone(),
                    subtitle: Some(chat.agent_id.clone()),
                    intent: None,
                    status: TreeStatus::from_bucket(chat.bucket),
                    depth: 1,
                    expandable: false,
                    expanded: false,
                    badge: None,
                    active,
                    archived: false,
                    needs_recovery: false,
                    recovery_reason: None,
                });
            }
        }

        // 项目：按聚合状态桶优先级、再按名称排序。
        let mut projects: Vec<&ProjectSummary> = snapshot.projects.iter().collect();
        projects.sort_by(|left, right| {
            left.aggregated_bucket
                .priority_rank()
                .cmp(&right.aggregated_bucket.priority_rank())
                .then_with(|| left.name.cmp(&right.name))
        });

        if projects.is_empty() && quick_chat_count == 0 {
            rows.push(empty_row(EmptyReason::NoProjects));
        }

        let active_bucket_by_project = |project_id: &str| -> Option<WorkspaceBucket> {
            snapshot
                .workspaces
                .iter()
                .filter(|workspace| workspace.project_id == project_id && !workspace.archived)
                .map(|workspace| workspace.bucket)
                .min_by_key(|bucket| bucket.priority_rank())
        };

        for project in &projects {
            let key = format!("project:{}", project.project_id);
            let expanded_now = expanded.contains(&key);
            let badge = snapshot
                .workspaces
                .iter()
                .filter(|workspace| {
                    workspace.project_id == project.project_id
                        && !workspace.archived
                        && workspace.bucket == WorkspaceBucket::NeedsInput
                })
                .count() as u32;
            rows.push(SidebarRow {
                kind: SidebarRowKind::Project {
                    project_id: project.project_id.clone(),
                },
                label: project.name.clone(),
                subtitle: Some(sidebar_display_path(&project.display_path)),
                intent: None,
                status: active_bucket_by_project(&project.project_id)
                    .map_or(TreeStatus::Idle, TreeStatus::from_bucket),
                depth: 0,
                expandable: true,
                expanded: expanded_now,
                badge: (badge > 0).then_some(badge),
                active: false,
                archived: false,
                needs_recovery: false,
                recovery_reason: None,
            });
            if !expanded_now {
                continue;
            }

            let mut workspaces: Vec<&WorkspaceSummary> = snapshot
                .workspaces
                .iter()
                .filter(|workspace| {
                    workspace.project_id == project.project_id && !workspace.archived
                })
                .collect();
            workspaces.sort_by(|left, right| {
                left.bucket
                    .priority_rank()
                    .cmp(&right.bucket.priority_rank())
                    .then_with(|| right.updated_at.cmp(&left.updated_at))
                    .then_with(|| left.workspace_id.cmp(&right.workspace_id))
            });
            for workspace in workspaces {
                let status = workspace_status(snapshot, workspace);
                let (needs_recovery, recovery_reason) = workspace_recovery(workspace, status);
                rows.push(SidebarRow {
                    kind: SidebarRowKind::Workspace {
                        workspace_id: workspace.workspace_id.clone(),
                        project_id: workspace.project_id.clone(),
                    },
                    label: workspace
                        .label
                        .clone()
                        .unwrap_or_else(|| workspace.branch.clone()),
                    subtitle: Some(sidebar_display_path(&workspace.display_path)),
                    intent: workspace_intent(workspace, status),
                    status,
                    depth: 1,
                    expandable: false,
                    expanded: false,
                    badge: None,
                    active: active_workspace == Some(workspace.workspace_id.as_str()),
                    archived: false,
                    needs_recovery,
                    recovery_reason,
                });
            }
        }

        // 归档区：工作区与会话各按标识稳定排序。
        let mut archived_workspaces: Vec<&WorkspaceSummary> =
            snapshot.workspaces.iter().filter(|w| w.archived).collect();
        archived_workspaces.sort_by(|left, right| left.workspace_id.cmp(&right.workspace_id));
        let mut archived_sessions: Vec<&SessionSummary> = snapshot
            .sessions
            .iter()
            .filter(|session| session.archived)
            .collect();
        archived_sessions.sort_by(|left, right| left.session_id.cmp(&right.session_id));

        let mut archived_chats: Vec<_> = snapshot
            .quick_chats
            .iter()
            .filter(|chat| chat.archived)
            .collect();
        archived_chats.sort_by(|left, right| {
            left.title
                .cmp(&right.title)
                .then_with(|| left.chat_id.cmp(&right.chat_id))
        });
        let archived_total =
            archived_workspaces.len() + archived_sessions.len() + archived_chats.len();
        let archived_expanded = expanded.contains("archived");
        rows.push(SidebarRow {
            kind: SidebarRowKind::ArchivedGroup,
            label: copy::ui::ARCHIVED.to_owned(),
            subtitle: None,
            intent: None,
            status: TreeStatus::Idle,
            depth: 0,
            expandable: true,
            expanded: archived_expanded,
            badge: Some(archived_total as u32),
            active: false,
            archived: true,
            needs_recovery: false,
            recovery_reason: None,
        });
        if archived_expanded {
            for workspace in archived_workspaces {
                rows.push(SidebarRow {
                    kind: SidebarRowKind::ArchivedWorkspace {
                        workspace_id: workspace.workspace_id.clone(),
                    },
                    label: workspace.branch.clone(),
                    subtitle: None,
                    intent: None,
                    status: TreeStatus::Idle,
                    depth: 1,
                    expandable: false,
                    expanded: false,
                    badge: None,
                    active: false,
                    archived: true,
                    needs_recovery: false,
                    recovery_reason: None,
                });
            }
            for chat in archived_chats {
                rows.push(SidebarRow {
                    kind: SidebarRowKind::ArchivedQuickChat {
                        chat_id: chat.chat_id.clone(),
                    },
                    label: chat.title.clone(),
                    subtitle: Some(chat.agent_id.clone()),
                    intent: None,
                    status: TreeStatus::Idle,
                    depth: 1,
                    expandable: false,
                    expanded: false,
                    badge: None,
                    active: false,
                    archived: true,
                    needs_recovery: false,
                    recovery_reason: None,
                });
            }
            for session in archived_sessions {
                rows.push(SidebarRow {
                    kind: SidebarRowKind::ArchivedSession {
                        session_id: session.session_id.clone(),
                    },
                    label: session.title.clone(),
                    subtitle: Some(session.agent_id.clone()),
                    intent: None,
                    status: TreeStatus::Idle,
                    depth: 1,
                    expandable: false,
                    expanded: false,
                    badge: None,
                    active: false,
                    archived: true,
                    needs_recovery: false,
                    recovery_reason: None,
                });
            }
        }

        rows
    }
}

#[path = "tree_pinned.rs"]
mod tree_pinned;
use tree_pinned::*;

#[cfg(test)]
#[path = "tree_tests.rs"]
mod tests;

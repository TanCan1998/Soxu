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
    ProjectSummary, QuickChatSummary, SessionSummary, StateSnapshot, TurnLifecycleState,
    WorkspaceBucket, WorkspaceSummary,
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
                });
            }
        }

        rows
    }
}

/// 工作区行的状态点：优先用其会话的活跃回合生命周期覆盖状态桶。
fn workspace_status(snapshot: &StateSnapshot, workspace: &WorkspaceSummary) -> TreeStatus {
    let lifecycle = snapshot
        .sessions
        .iter()
        .filter(|session| {
            !session.archived
                && matches!(
                    &session.target,
                    soxu_protocol::SessionTarget::Workspace { workspace_id }
                        if workspace_id == &workspace.workspace_id
                )
        })
        .map(|session| session.lifecycle)
        .min_by_key(|lifecycle| match lifecycle {
            TurnLifecycleState::Running => 0,
            TurnLifecycleState::Preparing => 1,
            TurnLifecycleState::Idle => 2,
        })
        .unwrap_or(TurnLifecycleState::Idle);
    match workspace.bucket {
        WorkspaceBucket::NeedsInput | WorkspaceBucket::Failed => {
            TabStatus::from_bucket(workspace.bucket)
        }
        bucket => TabStatus::resolve(bucket, lifecycle),
    }
}

fn empty_row(reason: EmptyReason) -> SidebarRow {
    SidebarRow {
        kind: SidebarRowKind::Empty { reason },
        label: reason.label().to_owned(),
        subtitle: None,
        intent: None,
        status: TreeStatus::Idle,
        depth: 0,
        expandable: false,
        expanded: false,
        badge: None,
        active: false,
        archived: false,
    }
}

/// 左栏路径副标题：折叠主目录并保留简称路径，绝不暴露真实用户名。
pub fn sidebar_display_path(path: &str) -> String {
    let redacted = crate::modals::inspector::redact_home_in_paths(path);
    if let Some(rest) = redacted.strip_prefix("~/") {
        let last = rest.split(['/', '\\']).rfind(|segment| !segment.is_empty());
        return last.map_or_else(|| "~".to_owned(), |segment| format!("~/{segment}"));
    }
    let segments: Vec<&str> = redacted
        .split(['/', '\\'])
        .filter(|segment| !segment.is_empty() && !is_drive_segment(segment))
        .collect();
    if segments.is_empty() {
        redacted
    } else {
        let start = segments.len().saturating_sub(2);
        segments[start..].join("/")
    }
}

fn is_drive_segment(segment: &str) -> bool {
    let bytes = segment.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// 运行中 / 待输入工作区的第二行意图：优先非空摘要，否则回落现有本地化状态文案。
fn workspace_intent(workspace: &WorkspaceSummary, status: TreeStatus) -> Option<String> {
    if !matches!(status, TreeStatus::Running | TreeStatus::NeedsInput) {
        return None;
    }
    let summary = workspace.summary.trim();
    if !summary.is_empty() {
        return Some(summary.to_owned());
    }
    Some(match status {
        TreeStatus::Running => copy::ui::STATUS_RUNNING.to_owned(),
        TreeStatus::NeedsInput => copy::ui::STATUS_NEEDS_INPUT.to_owned(),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use soxu_protocol::{PermissionLevel, SessionTarget};

    fn project(id: &str, bucket: WorkspaceBucket) -> ProjectSummary {
        ProjectSummary {
            project_id: id.to_owned(),
            name: id.to_owned(),
            display_path: format!("~/work/{id}"),
            root_path: format!("/work/{id}"),
            is_git_repo: true,
            default_branch: Some("main".to_owned()),
            aggregated_bucket: bucket,
            workspace_count: 1,
        }
    }

    fn workspace(
        id: &str,
        project_id: &str,
        bucket: WorkspaceBucket,
        archived: bool,
    ) -> WorkspaceSummary {
        WorkspaceSummary {
            workspace_id: id.to_owned(),
            project_id: project_id.to_owned(),
            project_name: project_id.to_owned(),
            display_path: format!("~/work/{project_id}/{id}"),
            branch: format!("feat/{id}"),
            isolation: soxu_protocol::WorkspaceIsolation::Local,
            agent_id: "claude".to_owned(),
            model_id: "m".to_owned(),
            bucket,
            summary: String::new(),
            diff_stat: String::new(),
            label: None,
            archived,
            needs_recovery: false,
            recovery_reason: None,
            updated_at: Utc::now(),
        }
    }

    fn session(
        id: &str,
        target: SessionTarget,
        archived: bool,
        lifecycle: TurnLifecycleState,
    ) -> SessionSummary {
        SessionSummary {
            session_id: id.to_owned(),
            target,
            title: format!("会话 {id}"),
            agent_id: "claude".to_owned(),
            model_id: "m".to_owned(),
            thinking: None,
            permission: PermissionLevel::Ask,
            lifecycle,
            bucket: WorkspaceBucket::Done,
            archived,
            native_session_id: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    fn fixture() -> StateSnapshot {
        StateSnapshot {
            projects: vec![
                project("p-done", WorkspaceBucket::Done),
                project("p-needs", WorkspaceBucket::NeedsInput),
            ],
            workspaces: vec![
                workspace("w1", "p-needs", WorkspaceBucket::Running, false),
                workspace("w2", "p-needs", WorkspaceBucket::NeedsInput, false),
                workspace("w-archived", "p-done", WorkspaceBucket::Done, true),
            ],
            quick_chats: vec![QuickChatSummary {
                chat_id: "q1".to_owned(),
                title: "架构推演".to_owned(),
                agent_id: "pi".to_owned(),
                model_id: "m".to_owned(),
                bucket: WorkspaceBucket::Done,
                archived: false,
                updated_at: Utc::now(),
            }],
            sessions: vec![
                session(
                    "s-run",
                    SessionTarget::Workspace {
                        workspace_id: "w1".to_owned(),
                    },
                    false,
                    TurnLifecycleState::Running,
                ),
                session(
                    "s-archived",
                    SessionTarget::QuickChat {
                        chat_id: "q1".to_owned(),
                    },
                    true,
                    TurnLifecycleState::Idle,
                ),
            ],
            ..StateSnapshot::default()
        }
    }

    #[test]
    fn no_snapshot_yields_actionable_empty_row() {
        let rows = SidebarTree::build(None, &BTreeSet::new(), None, None);
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].kind,
            SidebarRowKind::Empty {
                reason: EmptyReason::NoDaemon
            }
        );
        assert!(!rows[0].label.is_empty());
        assert_eq!(rows[0].id(), "row:empty");
    }

    #[test]
    fn connected_without_projects_yields_no_projects_empty_row() {
        let snapshot = StateSnapshot::default();
        let rows = SidebarTree::build(Some(&snapshot), &BTreeSet::new(), None, None);
        assert!(rows.iter().any(|row| matches!(
            row.kind,
            SidebarRowKind::Empty {
                reason: EmptyReason::NoProjects
            }
        )));
    }

    #[test]
    fn projects_sort_by_bucket_priority_then_name() {
        let snapshot = fixture();
        let rows = SidebarTree::build(Some(&snapshot), &BTreeSet::new(), None, None);
        let projects: Vec<&str> = rows
            .iter()
            .filter_map(|row| match &row.kind {
                SidebarRowKind::Project { project_id } => Some(project_id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(projects, vec!["p-needs", "p-done"], "待批项目必须置顶");
        // 未展开时子行不出现。
        assert!(
            !rows
                .iter()
                .any(|row| matches!(row.kind, SidebarRowKind::Workspace { .. }))
        );
    }

    #[test]
    fn expansion_reveals_children_with_depth_and_status() {
        let snapshot = fixture();
        let mut expanded = BTreeSet::new();
        expanded.insert("project:p-needs".to_owned());
        expanded.insert("quick-chat".to_owned());
        let rows = SidebarTree::build(Some(&snapshot), &expanded, Some("w2"), Some("q1"));

        let quick = rows
            .iter()
            .find(|row| matches!(row.kind, SidebarRowKind::QuickChat { .. }))
            .expect("展开后应出现快速对话行");
        assert_eq!(quick.depth, 1);
        assert!(quick.active, "选中会话必须标为 active");

        let needs_project = rows
            .iter()
            .find(|row| matches!(&row.kind, SidebarRowKind::Project { project_id } if project_id == "p-needs"))
            .expect("项目行必须存在");
        assert!(needs_project.expanded);
        assert_eq!(needs_project.badge, Some(1), "待批徽章计数");

        let workspaces: Vec<&SidebarRow> = rows
            .iter()
            .filter(|row| matches!(row.kind, SidebarRowKind::Workspace { .. }))
            .collect();
        assert_eq!(workspaces.len(), 2);
        assert_eq!(
            workspaces[0].label, "feat/w2",
            "待批工作区优先于运行中工作区"
        );
        assert_eq!(workspaces[0].status, TreeStatus::NeedsInput);
        assert_eq!(
            workspaces[1].status,
            TreeStatus::Running,
            "运行中的会话生命周期覆盖状态桶"
        );
        assert!(workspaces[0].active);
        assert!(workspaces.iter().all(|row| row.depth == 1));
    }

    #[test]
    fn archived_group_collapses_and_expands() {
        let snapshot = fixture();
        let collapsed = SidebarTree::build(Some(&snapshot), &BTreeSet::new(), None, None);
        let group = collapsed
            .iter()
            .find(|row| matches!(row.kind, SidebarRowKind::ArchivedGroup))
            .expect("归档分组必须存在");
        assert!(!group.expanded);
        assert_eq!(group.badge, Some(2), "1 个工作区 + 1 个会话");

        let mut expanded = BTreeSet::new();
        expanded.insert("archived".to_owned());
        let expanded_rows = SidebarTree::build(Some(&snapshot), &expanded, None, None);
        assert_eq!(
            expanded_rows
                .iter()
                .filter(|row| row.archived && row.depth == 1)
                .count(),
            2
        );
    }

    #[test]
    fn sidebar_paths_are_redacted_and_intent_falls_back_to_localized_status() {
        let home_path = ["c:/users", "example", "projects", "soxu"].join("/");
        assert_eq!(sidebar_display_path(&home_path), "~/soxu");
        assert_eq!(sidebar_display_path("D:\\repos\\soxu"), "repos/soxu");
        let user = "alice";
        let cases = [
            (format!(r"C:\Users\{user}\soxu"), "~/soxu"),
            (format!(r"D:\Users\{user}\soxu"), "~/soxu"),
            (format!(r"D:\Users\{user}"), "~"),
            (format!("C:/Users/{user}/soxu"), "~/soxu"),
            (format!(r"C:\Users\{user}/soxu"), "~/soxu"),
            (format!("/Users/{user}/soxu"), "~/soxu"),
            (format!("/home/{user}/soxu"), "~/soxu"),
            (format!(r"\\?\D:\Users\{user}\soxu"), "~/soxu"),
            (format!("d:/USERS/{}/soxu", "Alice"), "~/soxu"),
        ];
        for (leaked, expected) in &cases {
            let display = sidebar_display_path(leaked);
            assert!(
                !display.to_lowercase().contains(user),
                "{leaked} 泄露用户名：{display}"
            );
            assert_eq!(display, *expected, "{leaked}");
        }
        let snapshot = fixture();
        let mut expanded = BTreeSet::new();
        expanded.insert("project:p-needs".to_owned());
        let rows = SidebarTree::build(Some(&snapshot), &expanded, Some("w2"), None);
        let project = rows
            .iter()
            .find(|row| matches!(row.kind, SidebarRowKind::Project { .. }));
        assert_eq!(
            project.and_then(|row| row.subtitle.as_deref()),
            Some("~/p-needs")
        );
        let intent = |rows: &[SidebarRow], status: TreeStatus| {
            rows.iter()
                .find(|row| {
                    matches!(row.kind, SidebarRowKind::Workspace { .. }) && row.status == status
                })
                .and_then(|row| row.intent.clone())
        };
        assert_eq!(
            intent(&rows, TreeStatus::Running).as_deref(),
            Some(copy::ui::STATUS_RUNNING.text())
        );
        assert_eq!(
            intent(&rows, TreeStatus::NeedsInput).as_deref(),
            Some(copy::ui::STATUS_NEEDS_INPUT.text())
        );
        let mut summary = snapshot;
        summary.workspaces[0].summary = "正在补全四栏布局回归".to_owned();
        let rows = SidebarTree::build(Some(&summary), &expanded, Some("w2"), None);
        assert_eq!(
            intent(&rows, TreeStatus::Running).as_deref(),
            Some("正在补全四栏布局回归")
        );
    }

    #[test]
    fn row_ids_are_stable_and_unique_per_snapshot() {
        let snapshot = fixture();
        let mut expanded = BTreeSet::new();
        expanded.insert("project:p-needs".to_owned());
        expanded.insert("archived".to_owned());
        expanded.insert("quick-chat".to_owned());
        let first = SidebarTree::build(Some(&snapshot), &expanded, None, None);
        let second = SidebarTree::build(Some(&snapshot), &expanded, None, None);
        let ids: Vec<String> = first.iter().map(SidebarRow::id).collect();
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(ids.len(), unique.len(), "行 ID 必须唯一");
        assert_eq!(
            ids,
            second.iter().map(SidebarRow::id).collect::<Vec<_>>(),
            "同一快照两次构造必须逐行一致"
        );
        assert_eq!(
            first
                .iter()
                .find(|row| matches!(row.kind, SidebarRowKind::QuickChatGroup))
                .and_then(SidebarRow::expand_key),
            Some("quick-chat".to_owned())
        );
    }
}

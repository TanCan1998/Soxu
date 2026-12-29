//! 左栏树构造与状态回归（从 `tree.rs` 拆分，保持生产文件 ≤ 500 行）。

use super::*;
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

use super::*;

fn context() -> OverlayContext {
    OverlayContext {
        connected: true,
        diagnostics: true,
        native_history: true,
        devices: Vec::new(),
        magpie_managed: Some(true),
        available_clis: vec!["pi".to_owned()],
        pairing_transport: PairingTransportMode::LanDirect,
        workspaces: vec![WorkspaceChoice {
            id: "wks_1".to_owned(),
            project: "Soxu".to_owned(),
            branch: "main".to_owned(),
            path: "/work/soxu".to_owned(),
        }],
        sessions: vec![SessionChoice {
            id: "ses_1".to_owned(),
            title: "会话一".to_owned(),
            workspace_id: "wks_1".to_owned(),
        }],
        inbox: vec![
            InboxItem {
                key: "a1".to_owned(),
                session_id: "ses_1".to_owned(),
                kind: InboxKind::Approval,
                title: "shell".to_owned(),
                project: Some("Soxu".to_owned()),
            },
            InboxItem {
                key: "q1".to_owned(),
                session_id: "ses_1".to_owned(),
                kind: InboxKind::Input,
                title: "选择方案".to_owned(),
                project: Some("Soxu".to_owned()),
            },
        ],
    }
}

#[test]
fn load_only_requests_when_not_ready() {
    let mut data = InspectorData::default();
    assert!(data.begin_diagnostics());
    assert!(data.diagnostics.is_loading());
    assert!(!data.begin_diagnostics(), "在途时不得重复请求");
    data.diagnostics = Load::Ready(EnvironmentDiagnostics::default());
    assert!(!data.begin_diagnostics(), "已就绪时不得重复请求");
    data.rescan_diagnostics();
    assert!(data.diagnostics.is_loading(), "显式重扫必须重新进入在途");
}

#[test]
fn inbox_filter_confines_selection_and_tracks_unread() {
    let context = context();
    let mut inbox = InboxData::default();
    assert_eq!(inbox.visible(&context).len(), 2);
    inbox.toggle_selected("q1");
    assert_eq!(inbox.selected.as_deref(), Some("q1"));
    inbox.set_filter(InboxFilter::Approvals, &context);
    assert_eq!(
        inbox.selected.as_deref(),
        Some("a1"),
        "过滤掉选中项后必须收敛到首个可见项"
    );
    assert_eq!(inbox.visible(&context).len(), 1);
    assert!(inbox.acknowledge("a1"));
    assert!(!inbox.acknowledge("a1"), "已读标记必须幂等");
    assert_eq!(inbox.unread(&context), 1);
}

#[test]
fn commit_selection_and_gate_drive_preview() {
    let mut commit = CommitData::default();
    assert!(commit.prepare(
        "wks_1",
        vec![
            crate::modals::CommitFile::new("src/main.rs", 4, 1),
            crate::modals::CommitFile::new("src/lib.rs", 2, 0)
        ]
    ));
    assert!(!commit.can_preview(), "缺少简述时门禁不通过");
    commit.draft.summary = "新增提交弹窗".to_owned();
    commit.draft.scope = "desktop".to_owned();
    assert_eq!(commit.selected_paths().len(), 2);
    assert!(commit.toggle("src/lib.rs"));
    assert_eq!(commit.selected_paths(), vec!["src/main.rs".to_owned()]);
    assert!(commit.can_preview());
    assert_eq!(commit.message(), "✨ feat(desktop): 新增提交弹窗");
    assert!(
        commit.prepare(
            "wks_1",
            vec![crate::modals::CommitFile::new("current.rs", 1, 1)]
        ),
        "同工作区的变更清单允许更新"
    );
    assert_eq!(commit.message(), "✨ feat(desktop): 新增提交弹窗");
}

#[test]
fn rewind_requires_fresh_preview_after_selection_change() {
    let mut rewind = RewindData::default();
    assert!(rewind.set_target(Some(("wks_1", "ses_1"))));
    assert!(
        !rewind.set_target(Some(("wks_1", "ses_1"))),
        "同目标不重复重置"
    );
    assert!(rewind.select("ckpt_1"));
    assert!(!rewind.select("ckpt_1"), "重复选中不重置预演");
    rewind.preview = Load::Loading;
    assert!(rewind.select("ckpt_2"));
    assert!(rewind.preview.is_idle(), "换目标必须作废旧预演");
    assert!(!rewind.is_acknowledged());
    assert!(rewind.can_preview());
}

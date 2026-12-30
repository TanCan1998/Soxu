use super::*;

fn context() -> OverlayContext {
    OverlayContext {
        connected: true,
        endpoint_loopback: Some(true),
        redact_home: true,
        can_reconnect: true,
        diagnostics: true,
        native_history: true,
        git_write: true,
        native_history_actions: true,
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
fn diagnostics_and_history_failures_are_terminal_until_explicit_refresh() {
    let mut data = InspectorData {
        diagnostics: Load::Failed("boom".to_owned()),
        history: Load::Failed("boom".to_owned()),
        ..InspectorData::default()
    };
    assert!(!data.begin_diagnostics(), "失败是稳定终态，不得自动重发");
    assert!(
        !data.begin_history(String::new()),
        "历史失败同样不得自动重发"
    );
    data.force_history();
    assert!(data.history.is_idle(), "显式刷新先复位终态");
    assert!(data.begin_history(String::new()));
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
fn acknowledge_all_marks_visible_items_only() {
    let context = context();
    let mut inbox = InboxData::default();
    inbox.set_filter(InboxFilter::Approvals, &context);
    assert_eq!(inbox.acknowledge_all(&context), 1, "只标记当前可见项");
    assert!(inbox.is_acknowledged("a1"));
    assert!(!inbox.is_acknowledged("q1"));
    assert_eq!(inbox.acknowledge_all(&context), 0, "幂等：无新增");
    inbox.set_filter(InboxFilter::All, &context);
    assert_eq!(inbox.acknowledge_all(&context), 1);
    assert_eq!(inbox.unread(&context), 0);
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

fn offer(transport: PairingTransportMode) -> super::super::PairingOffer {
    let now = chrono::Utc::now();
    super::super::PairingOffer {
        offer: soxu_protocol::PairingOfferPayload {
            offer_id: "offer_1".to_owned(),
            daemon_fingerprint: "fp".to_owned(),
            endpoint_url: "http://127.0.0.1:7698".to_owned(),
            transport,
            one_time_token: "token_1".to_owned(),
            expires_at: now + chrono::Duration::seconds(60),
        },
        code: soxu_protocol::PairingCodeSnapshot {
            code_id: "code_1".to_owned(),
            six_digit_code: "123456".to_owned(),
            offer_url: "http://127.0.0.1:7698/#offer=token_1".to_owned(),
            expires_at: now + chrono::Duration::seconds(60),
            ttl_seconds: 300,
        },
    }
}

#[test]
fn pairing_payload_is_bound_to_requested_transport() {
    let mut data = PairingData::default();
    assert!(data.retarget(PairingTransportMode::LanDirect));
    assert!(data.offer.is_loading());
    assert!(
        !data.retarget(PairingTransportMode::LanDirect),
        "同模式不重复请求"
    );
    assert!(
        !data.accept(offer(PairingTransportMode::EncryptedRelay)),
        "切模式后旧模式的回包必须丢弃"
    );
    data.in_flight = None;
    assert!(data.accept(offer(PairingTransportMode::LanDirect)));
    assert!(data.seconds_left().is_some_and(|seconds| seconds > 0));
    assert!(data.retarget(PairingTransportMode::EncryptedRelay));
    assert!(data.offer.is_loading(), "切模式必须先清旧载荷");
}

#[test]
fn device_revoke_gate_rejects_second_in_flight_request() {
    let mut data = PairingData::default();
    assert!(data.begin_revoke("dev_1"));
    assert!(data.is_revoking("dev_1"));
    assert!(!data.begin_revoke("dev_2"), "同一时刻只允许一笔在途吊销");
    assert!(!data.finish_revoke(Some("dev_2")), "异设备回包不得收口");
    assert!(data.is_revoking("dev_1"));
    assert!(data.finish_revoke(Some("dev_1")));
    assert!(!data.is_revoking("dev_1"));
    assert!(!data.finish_revoke(None), "无在途时忽略回包");
}

#[test]
fn pairing_expired_countdown_is_zero() {
    let mut data = PairingData::default();
    let mut payload = offer(PairingTransportMode::LanDirect);
    payload.offer.expires_at = chrono::Utc::now() - chrono::Duration::seconds(1);
    data.offer = Load::Ready(payload);
    assert_eq!(data.seconds_left(), Some(0));
    assert!(data.copyable_url().is_none());
}

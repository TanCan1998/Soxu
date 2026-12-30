use chrono::{DateTime, Utc};
use serde_json::json;
use soxu_protocol::{
    DaemonFeature, DaemonFeatureSet, NativeHistoryActionRequest, NativeHistoryEntryId,
    PROTOCOL_VERSION, PermissionLevel, RpcCommand, RpcRequest, RpcResponse, RpcResultData,
    SessionSummary, SessionTarget, SoxuPreferences, TurnLifecycleState, WorkspaceBucket,
    WorkspaceSymbolItem, WorkspaceSymbolKind, WorkspaceSymbolsRequest, WorkspaceSymbolsResult,
};
use std::collections::BTreeMap;

#[test]
fn legacy_preferences_without_keybindings_remain_lossless() {
    let legacy = serde_json::to_value(SoxuPreferences::default()).expect("序列化默认偏好");
    assert!(
        !legacy
            .as_object()
            .expect("偏好应为对象")
            .contains_key("keybindings")
    );
    let decoded: SoxuPreferences =
        serde_json::from_value(legacy).expect("缺少 keybindings 的旧 JSON 必须可反序列化");
    assert_eq!(decoded, SoxuPreferences::default());
    assert!(decoded.keybindings.is_none());

    let custom: SoxuPreferences =
        serde_json::from_str(r#"{"themeMode":"light","locale":"en-US","remoteIdleLockMin":30}"#)
            .expect("旧版本自定义偏好");
    assert!(custom.keybindings.is_none());
    assert_eq!(custom.theme_mode, soxu_protocol::ThemeMode::Light);
    assert_eq!(custom.locale, "en-US");
    assert_eq!(custom.remote_idle_lock_min, 30);

    let explicitly_empty: SoxuPreferences =
        serde_json::from_str(r#"{"keybindings":{}}"#).expect("空映射");
    assert_eq!(explicitly_empty.keybindings, Some(BTreeMap::new()));
    assert_eq!(
        serde_json::to_value(explicitly_empty).expect("显式清空保留在线缆")["keybindings"],
        json!({})
    );
    let null_value: SoxuPreferences =
        serde_json::from_str(r#"{"keybindings":null}"#).expect("兼容空可选值");
    assert!(null_value.keybindings.is_none());
}

#[test]
fn keybindings_serialize_in_stable_sorted_order() {
    let mut bindings = BTreeMap::new();
    bindings.insert("z.toggle".to_owned(), "ctrl+z".to_owned());
    bindings.insert("a.open".to_owned(), "ctrl+o".to_owned());
    bindings.insert("m.search".to_owned(), "ctrl+shift+f".to_owned());
    let prefs = SoxuPreferences {
        keybindings: Some(bindings),
        ..SoxuPreferences::default()
    };
    let encoded = serde_json::to_string(&prefs).expect("序列化偏好");
    assert!(encoded.contains(
        r#""keybindings":{"a.open":"ctrl+o","m.search":"ctrl+shift+f","z.toggle":"ctrl+z"}"#
    ));
    let mut reversed_prefs = SoxuPreferences::default();
    for (key, value) in [
        ("m.search", "ctrl+shift+f"),
        ("z.toggle", "ctrl+z"),
        ("a.open", "ctrl+o"),
    ] {
        reversed_prefs
            .keybindings
            .get_or_insert_with(BTreeMap::new)
            .insert(key.to_owned(), value.to_owned());
    }
    assert_eq!(
        encoded,
        serde_json::to_string(&reversed_prefs).expect("不同插入顺序仍稳定序列化")
    );

    let decoded: SoxuPreferences = serde_json::from_str(&encoded).expect("反序列化偏好");
    assert_eq!(decoded, prefs);
}

#[test]
fn capability_negotiation_is_additive_across_old_and_new_peers() {
    let disabled = DaemonFeatureSet::default();
    assert_eq!(disabled, DaemonFeatureSet::disabled());
    for feature in DaemonFeature::ALL {
        assert!(!disabled.is_enabled(feature), "{feature:?} 缺省必须关闭");
    }

    let legacy = DaemonFeatureSet::from_features(DaemonFeature::DESKTOP_DEFAULTS);
    for feature in DaemonFeature::DESKTOP_DEFAULTS {
        assert!(legacy.is_enabled(feature));
    }
    for feature in [
        DaemonFeature::GitWrite,
        DaemonFeature::NativeHistoryActions,
        DaemonFeature::WorkspaceSymbols,
    ] {
        assert!(
            !legacy.is_enabled(feature),
            "{feature:?} 不得随旧九项自动开启"
        );
    }

    let wire = r#"{"declared":["git_write","future_capability","workspace_symbols"]}"#;
    let declared: DaemonFeatureSet = serde_json::from_str(wire).expect("未知能力令牌不得导致失败");
    assert!(declared.is_enabled(DaemonFeature::GitWrite));
    assert!(declared.is_enabled(DaemonFeature::WorkspaceSymbols));
    assert!(!declared.is_enabled(DaemonFeature::NativeHistoryActions));
    assert!(!declared.is_enabled(DaemonFeature::ManagedScripts));
    assert_eq!(declared.unknown_tokens(), vec!["future_capability"]);
    assert_eq!(
        declared
            .declared
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["git_write", "future_capability", "workspace_symbols"]
    );
    assert_eq!(
        serde_json::to_string(&declared).expect("序列化能力声明"),
        wire,
        "旧端不认识的令牌必须原样保留"
    );
    assert_eq!(
        DaemonFeature::from_token("git_write"),
        Some(DaemonFeature::GitWrite)
    );
    assert_eq!(
        DaemonFeature::from_token("native_history_actions"),
        Some(DaemonFeature::NativeHistoryActions)
    );
    assert_eq!(
        DaemonFeature::from_token("workspace_symbols"),
        Some(DaemonFeature::WorkspaceSymbols)
    );
    assert_eq!(PROTOCOL_VERSION, 1);
}

#[test]
fn native_history_action_requests_have_exact_stable_wire_shape() {
    let resume = RpcRequest {
        request_id: "req_resume".to_owned(),
        command: RpcCommand::ResumeNativeHistory(NativeHistoryActionRequest {
            entry_id: NativeHistoryEntryId::try_from("nh_0123456789abcdef".to_owned())
                .expect("有效句柄"),
            workspace_id: Some("wks_01".to_owned()),
            title: Some("恢复排查".to_owned()),
        }),
    };
    let resume_value = json!({
        "request_id": "req_resume",
        "command": {
            "method": "resume_native_history",
            "params": {
                "entry_id": "nh_0123456789abcdef",
                "workspace_id": "wks_01",
                "title": "恢复排查"
            }
        }
    });
    assert_eq!(
        serde_json::to_value(&resume).expect("序列化恢复请求"),
        resume_value
    );
    assert_eq!(
        serde_json::from_value::<RpcRequest>(resume_value).expect("反序列化恢复请求"),
        resume
    );

    let fork = RpcRequest {
        request_id: "req_fork".to_owned(),
        command: RpcCommand::ForkNativeHistory(NativeHistoryActionRequest {
            entry_id: NativeHistoryEntryId::try_from("nh_fedcba9876543210".to_owned())
                .expect("有效句柄"),
            workspace_id: None,
            title: None,
        }),
    };
    let fork_value = json!({
        "request_id": "req_fork",
        "command": {
            "method": "fork_native_history",
            "params": {
                "entry_id": "nh_fedcba9876543210",
                "workspace_id": null,
                "title": null
            }
        }
    });
    assert_eq!(
        serde_json::to_value(&fork).expect("序列化分叉请求"),
        fork_value
    );
    assert_eq!(
        serde_json::from_value::<RpcRequest>(fork_value).expect("反序列化分叉请求"),
        fork
    );
}

#[test]
fn native_history_action_accepts_optional_fields_and_requires_entry_id() {
    let fork: RpcRequest = serde_json::from_str(
        r#"{"request_id":"req_fork","command":{"method":"fork_native_history","params":{"entry_id":"nh_fedcba9876543210"}}}"#,
    )
    .expect("缺省可选字段必须可解析");
    assert_eq!(
        fork.command,
        RpcCommand::ForkNativeHistory(NativeHistoryActionRequest {
            entry_id: NativeHistoryEntryId::try_from("nh_fedcba9876543210".to_owned())
                .expect("有效句柄"),
            workspace_id: None,
            title: None,
        })
    );
    assert!(
        serde_json::from_str::<RpcRequest>(
            r#"{"request_id":"req_bad","command":{"method":"resume_native_history","params":{}}}"#
        )
        .is_err(),
        "entry_id 必填"
    );
}

#[test]
fn native_history_entry_id_rejects_non_opaque_wire_values() {
    for suffix in ["a".repeat(16), "0123456789abcdef".repeat(4)] {
        let raw = format!("nh_{suffix}");
        let id = serde_json::from_value::<NativeHistoryEntryId>(json!(raw)).expect("有效句柄");
        assert_eq!(id.as_str(), raw);
        assert_eq!(serde_json::to_value(id).expect("透明字符串"), json!(raw));
    }
    for raw in [
        "".to_owned(),
        "nh_".to_owned(),
        format!("nh_{}", "a".repeat(15)),
        format!("nh_{}", "a".repeat(65)),
        "nh_0123456789abcdeF".to_owned(),
        "nh_0123456789abcdeg".to_owned(),
        "0123456789abcdef".to_owned(),
        "12345678-1234-1234-1234-123456789abc".to_owned(),
        "ses_fixture".to_owned(),
        "/etc/passwd".to_owned(),
        "Z:\\fixture\\history".to_owned(),
        "nh_0123456789abcdef/../x".to_owned(),
        "nh_0123456789abcdef\\x".to_owned(),
        "nh_0123456789abcdef:x".to_owned(),
        "nh_0123456789abcdef..".to_owned(),
        "nh_0123456789abcdef ".to_owned(),
        "nh_0123456789abcdef\t".to_owned(),
        "nh_0123456789abcdef\0".to_owned(),
    ] {
        assert!(
            NativeHistoryEntryId::try_from(raw.clone()).is_err(),
            "{raw:?}"
        );
        assert!(
            serde_json::from_value::<NativeHistoryEntryId>(json!(raw)).is_err(),
            "{raw:?}"
        );
        for method in ["resume_native_history", "fork_native_history"] {
            assert!(serde_json::from_value::<RpcRequest>(json!({
                "request_id": "invalid", "command": {"method": method, "params": {"entry_id": raw}}
            })).is_err(), "{method}: {raw:?}");
        }
    }
}

#[test]
fn native_history_actioned_result_has_exact_stable_wire_shape() {
    let timestamp: DateTime<Utc> = DateTime::parse_from_rfc3339("2026-12-30T08:00:00Z")
        .expect("固定时间戳")
        .with_timezone(&Utc);
    let session = SessionSummary {
        session_id: "sess_phase2".to_owned(),
        target: SessionTarget::QuickChat {
            chat_id: "qc_fixture".to_owned(),
        },
        title: "恢复的历史会话".to_owned(),
        agent_id: "codex".to_owned(),
        model_id: "group/fixture".to_owned(),
        thinking: None,
        permission: PermissionLevel::ReadOnly,
        lifecycle: TurnLifecycleState::Idle,
        bucket: WorkspaceBucket::Done,
        archived: false,
        native_session_id: None,
        created_at: timestamp,
        updated_at: timestamp,
    };
    let response = RpcResponse::ok("req_resume", RpcResultData::NativeHistoryActioned(session));
    let expected = json!({
        "request_id": "req_resume",
        "ok": true,
        "result": {
            "kind": "native_history_actioned",
            "data": {
                "session_id": "sess_phase2",
                "target": {"kind": "quick_chat", "chat_id": "qc_fixture"},
                "title": "恢复的历史会话",
                "agent_id": "codex",
                "model_id": "group/fixture",
                "thinking": null,
                "permission": "read-only",
                "lifecycle": "idle",
                "bucket": "done",
                "archived": false,
                "native_session_id": null,
                "created_at": "2026-12-30T08:00:00Z",
                "updated_at": "2026-12-30T08:00:00Z"
            }
        },
        "error": null
    });
    assert_eq!(
        serde_json::to_value(&response).expect("序列化响应"),
        expected
    );
    assert_eq!(
        serde_json::from_value::<RpcResponse>(expected).expect("反序列化响应"),
        response
    );
}

#[test]
fn workspace_symbol_requests_have_exact_stable_wire_shape() {
    let request = RpcRequest {
        request_id: "req_symbols".to_owned(),
        command: RpcCommand::ListWorkspaceSymbols(WorkspaceSymbolsRequest {
            workspace_id: "wks_01".to_owned(),
            query: Some("parse".to_owned()),
            limit: Some(20),
        }),
    };
    let value = json!({
        "request_id": "req_symbols",
        "command": {
            "method": "list_workspace_symbols",
            "params": {"workspace_id": "wks_01", "query": "parse", "limit": 20}
        }
    });
    assert_eq!(
        serde_json::to_value(&request).expect("序列化符号请求"),
        value
    );
    assert_eq!(
        serde_json::from_value::<RpcRequest>(value).expect("反序列化符号请求"),
        request
    );

    let minimal: RpcRequest = serde_json::from_str(
        r#"{"request_id":"req_symbols","command":{"method":"list_workspace_symbols","params":{"workspace_id":"wks_01"}}}"#,
    )
    .expect("缺省可选字段必须可解析");
    assert_eq!(
        minimal.command,
        RpcCommand::ListWorkspaceSymbols(WorkspaceSymbolsRequest {
            workspace_id: "wks_01".to_owned(),
            query: None,
            limit: None,
        })
    );
}

#[test]
fn workspace_symbol_kinds_and_result_have_exact_stable_wire_shape() {
    for (kind, wire) in [
        (WorkspaceSymbolKind::Function, "function"),
        (WorkspaceSymbolKind::Struct, "struct"),
        (WorkspaceSymbolKind::Enum, "enum"),
        (WorkspaceSymbolKind::Trait, "trait"),
        (WorkspaceSymbolKind::Class, "class"),
        (WorkspaceSymbolKind::Interface, "interface"),
        (WorkspaceSymbolKind::Method, "method"),
        (WorkspaceSymbolKind::Const, "const"),
        (WorkspaceSymbolKind::Type, "type"),
        (WorkspaceSymbolKind::Module, "module"),
    ] {
        let encoded = serde_json::to_string(&kind).expect("序列化符号种类");
        assert_eq!(encoded, format!("\"{wire}\""));
        assert_eq!(
            serde_json::from_str::<WorkspaceSymbolKind>(&encoded).expect("反序列化符号种类"),
            kind
        );
    }

    let result = RpcResultData::WorkspaceSymbols(WorkspaceSymbolsResult {
        workspace_id: "wks_01".to_owned(),
        symbols: vec![
            WorkspaceSymbolItem {
                name: "parse_config".to_owned(),
                kind: WorkspaceSymbolKind::Function,
                path: "crates/core/config.rs".to_owned(),
                line: 42,
                container: Some("Config".to_owned()),
            },
            WorkspaceSymbolItem {
                name: "Config".to_owned(),
                kind: WorkspaceSymbolKind::Struct,
                path: "crates/core/config.rs".to_owned(),
                line: 12,
                container: None,
            },
        ],
        limited: true,
    });
    let expected = json!({
        "kind": "workspace_symbols",
        "data": {
            "workspace_id": "wks_01",
            "symbols": [
                {
                    "name": "parse_config",
                    "kind": "function",
                    "path": "crates/core/config.rs",
                    "line": 42,
                    "container": "Config"
                },
                {
                    "name": "Config",
                    "kind": "struct",
                    "path": "crates/core/config.rs",
                    "line": 12,
                    "container": null
                }
            ],
            "limited": true
        }
    });
    assert_eq!(
        serde_json::to_value(&result).expect("序列化符号结果"),
        expected
    );
    assert_eq!(
        serde_json::from_value::<RpcResultData>(expected).expect("反序列化符号结果"),
        result
    );
}

#[test]
fn workspace_symbol_paths_reject_absolute_and_escaping_paths() {
    let long_path = "a".repeat(1025);
    for path in [
        "/etc/passwd",
        "Z:\\isolated\\project\\src\\lib.rs",
        "C:a",
        "\\\\server\\share",
        "src\\lib.rs",
        "src/../../outside.rs",
        "../outside.rs",
        "src/./lib.rs",
        "src//lib.rs",
        "src/",
        "",
        "src/a\0b",
        "src/a\tb",
        "src/a\rb",
        "src/a\nb",
        "src/a\u{007f}b",
        "src/a\u{0085}b",
        &long_path,
    ] {
        let raw = json!({
            "kind": "workspace_symbols",
            "data": {
                "workspace_id": "wks_01",
                "symbols": [{
                    "name": "leak",
                    "kind": "function",
                    "path": path,
                    "line": 1,
                    "container": null
                }],
                "limited": false
            }
        });
        assert!(
            serde_json::from_value::<RpcResultData>(raw).is_err(),
            "{path:?} 不得进入符号结果线缆"
        );
    }
}

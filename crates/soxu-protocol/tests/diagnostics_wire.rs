use serde_json::json;
use soxu_protocol::{
    DaemonFeature, EnvironmentDiagnostics, EnvironmentMode, ListNativeHistoryRequest,
    NativeHistoryEntry, NativeHistoryListed, PROTOCOL_VERSION, ProbeStatus, RpcCommand,
    RpcResultData, ServerHello, StateSnapshot,
};

#[test]
fn readonly_commands_keep_stable_wire_tags() {
    let cases = [
        (
            RpcCommand::GetEnvironmentDiagnostics,
            json!({"method": "get_environment_diagnostics"}),
        ),
        (
            RpcCommand::ListNativeHistory(ListNativeHistoryRequest {
                agent_id: Some("pi".into()),
                limit: Some(12),
                query: None,
            }),
            json!({"method": "list_native_history", "params": {
                "agent_id": "pi", "limit": 12, "query": null
            }}),
        ),
    ];
    for (command, wire) in cases {
        assert_eq!(serde_json::to_value(&command).expect("序列化"), wire);
        assert_eq!(
            serde_json::from_value::<RpcCommand>(wire).expect("解码"),
            command
        );
    }
    assert_eq!(
        serde_json::from_value::<RpcCommand>(
            json!({"method": "list_native_history", "params": {}})
        )
        .expect("缺省过滤条件"),
        RpcCommand::ListNativeHistory(ListNativeHistoryRequest::default()),
    );
}

#[test]
fn readonly_responses_are_additive_and_roundtrip() {
    let cases = [
        (
            "environment_diagnostics",
            RpcResultData::EnvironmentDiagnostics(EnvironmentDiagnostics {
                mode: EnvironmentMode::MagpieManaged,
                gateway_marker: ProbeStatus::Available,
                gateway_checked: true,
                gateway_reachable: true,
                gateway_latency_ms: Some(3),
                ..EnvironmentDiagnostics::default()
            }),
        ),
        (
            "native_history_listed",
            RpcResultData::NativeHistoryListed(NativeHistoryListed {
                entries: vec![NativeHistoryEntry {
                    entry_id: "fixture-session".into(),
                    agent_id: "codex".into(),
                    read_only: true,
                    ..NativeHistoryEntry::default()
                }],
                ..NativeHistoryListed::default()
            }),
        ),
    ];
    for (kind, result) in cases {
        let wire = serde_json::to_value(&result).expect("序列化");
        assert_eq!(wire["kind"], kind);
        assert_eq!(
            serde_json::from_value::<RpcResultData>(wire).expect("解码"),
            result
        );
    }

    let wire = json!({"kind": "environment_diagnostics", "data": {"mode": "magpie_managed"}});
    let RpcResultData::EnvironmentDiagnostics(result) =
        serde_json::from_value(wire).expect("解码缺省字段")
    else {
        panic!("结果类型错误")
    };
    assert_eq!(result.mode, EnvironmentMode::MagpieManaged);
    assert_eq!(result.gateway_marker, ProbeStatus::NotChecked);
    assert!(!result.gateway_reachable);
    assert!(result.native_clis.is_empty());
    assert_eq!(
        serde_json::from_value::<NativeHistoryListed>(json!({})).expect("缺省历史字段"),
        NativeHistoryListed::default()
    );
}

#[test]
fn readiness_defaults_off_on_legacy_hello_and_new_tokens_roundtrip() {
    let legacy = json!({
        "daemon_version": "0.1.0", "daemon_fingerprint": "fixture", "protocol_version": 1,
        "magpie_detected": false, "latest_seq": 0, "snapshot": StateSnapshot::default()
    });
    let hello: ServerHello = serde_json::from_value(legacy).expect("解码旧版握手");
    assert_eq!(hello.protocol_version, PROTOCOL_VERSION);
    assert!(hello.capabilities.is_none());
    let disabled = hello.capabilities.unwrap_or_default();
    for (feature, token) in [
        (
            DaemonFeature::EnvironmentDiagnostics,
            "environment_diagnostics",
        ),
        (
            DaemonFeature::NativeHistoryListing,
            "native_history_listing",
        ),
    ] {
        assert!(!disabled.is_enabled(feature));
        assert_eq!(serde_json::to_value(feature).expect("序列化能力位"), token);
        assert_eq!(
            serde_json::from_value::<DaemonFeature>(json!(token)).expect("解码能力位"),
            feature
        );
    }
}

//! Issue #311：工作区 Diff / 单文件审阅 / 文件清单三项 v1 加法 RPC 的线缆形状。
//!
//! 断言的是**稳定线缆名与字段形状**，不是实现细节：
//! - `RpcCommand` 的 `method` 取值与 `RpcResultData` 的 `kind` 取值；
//! - 三种基准的判别联合形状；
//! - 端点身份在可变工作树端不得携带固定提交/树 OID；
//! - 新增可选字段的 `#[serde(default)]` 容错；
//! - 既有 v1 形状与 `PROTOCOL_VERSION` 不因本 Issue 变化。

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use soxu_protocol::*;

const TIME: &str = "2026-11-30T12:00:00Z";
const BASE_COMMIT: &str = "1111111111111111111111111111111111111111";
const BASE_TREE: &str = "2222222222222222222222222222222222222222";

fn assert_wire<T: DeserializeOwned + Serialize>(expected: Value) -> T {
    let decoded: T = serde_json::from_value(expected.clone()).expect("解析约定的 JSON");
    assert_eq!(
        serde_json::to_value(&decoded).expect("编码协议值"),
        expected
    );
    decoded
}

fn command(method: &str, params: Value) {
    assert_wire::<RpcRequest>(
        json!({"request_id":"r-1", "command":{"method":method, "params":params}}),
    );
}

fn result(kind: &str, data: Value) {
    assert_wire::<RpcResponse>(
        json!({"request_id":"r-1", "ok":true, "result":{"kind":kind, "data":data}, "error":null}),
    );
}

#[test]
fn capability_tokens_are_additive_and_version_stays_v1() {
    assert_eq!(PROTOCOL_VERSION, 1, "本 Issue 是 v1 加法，不得提升协议版本");
    assert_eq!(
        DaemonFeature::from_token("workspace_diff"),
        Some(DaemonFeature::WorkspaceDiff)
    );
    assert_eq!(
        DaemonFeature::from_token("workspace_file_tree"),
        Some(DaemonFeature::WorkspaceFileTree)
    );
    assert_eq!(DaemonFeature::WorkspaceDiff.token(), "workspace_diff");
    assert_eq!(
        DaemonFeature::WorkspaceFileTree.token(),
        "workspace_file_tree"
    );
    // 缺省关闭：默认集合里两个新能力位都不可用（fail-closed 的前提）。
    let default = DaemonFeatureSet::default();
    for feature in [
        DaemonFeature::WorkspaceDiff,
        DaemonFeature::WorkspaceFileTree,
    ] {
        assert!(!default.is_enabled(feature), "{feature:?} 默认必须关闭");
    }
    // 旧客户端只声明既有四项时，新能力位仍然关闭。
    let legacy = DaemonFeatureSet::from_features([
        DaemonFeature::ManagedScripts,
        DaemonFeature::Schedules,
        DaemonFeature::Heartbeats,
        DaemonFeature::ControlledPty,
    ]);
    assert!(!legacy.is_enabled(DaemonFeature::WorkspaceDiff));
    assert!(!legacy.is_enabled(DaemonFeature::WorkspaceFileTree));
    assert!(legacy.unknown_tokens().is_empty());
}

#[test]
fn workspace_diff_base_is_a_discriminated_union() {
    for (raw, expected) in [
        (
            json!({"kind":"uncommitted"}),
            WorkspaceDiffBase::Uncommitted,
        ),
        (
            json!({"kind":"base_ref","reference":"refs/heads/main"}),
            WorkspaceDiffBase::BaseRef {
                reference: "refs/heads/main".to_owned(),
            },
        ),
        (
            json!({"kind":"checkpoint","checkpoint_id":"cp-1"}),
            WorkspaceDiffBase::Checkpoint {
                checkpoint_id: CheckpointId("cp-1".to_owned()),
            },
        ),
    ] {
        assert_eq!(assert_wire::<WorkspaceDiffBase>(raw), expected);
    }
    // 未知基准与缺字段都必须失败，不能静默降级成 Uncommitted。
    for invalid in [
        json!({"kind":"worktree"}),
        json!({"kind":"base_ref"}),
        json!({"kind":"checkpoint"}),
    ] {
        assert!(
            serde_json::from_value::<WorkspaceDiffBase>(invalid.clone()).is_err(),
            "{invalid} 必须被拒绝"
        );
    }
}

#[test]
fn get_workspace_diff_request_and_result_shape() {
    command(
        "get_workspace_diff",
        json!({
            "workspace_id":"ws-1", "session_id":"sess-1",
            "base":{"kind":"base_ref","reference":"refs/remotes/origin/main"},
            "paths":["src/lib.rs"]
        }),
    );
    // 未给出 paths 时必须按空集（全部已跟踪变更）解析。
    let defaulted: WorkspaceDiffRequest = serde_json::from_value(json!({
        "workspace_id":"ws-1", "session_id":"sess-1", "base":{"kind":"uncommitted"}
    }))
    .expect("可选字段必须有默认值");
    assert!(defaulted.paths.is_empty());

    let base_endpoint = json!({
        "baseline": null,
        "tree_oid": BASE_TREE,
        "commit_oid": BASE_COMMIT,
        "coverage": null,
        "omissions": [],
        "state": "unavailable",
        "untracked_paths": 0
    });
    let worktree_endpoint = json!({
        "baseline": null,
        "tree_oid": null,
        "commit_oid": null,
        "coverage": null,
        "omissions": [],
        "state": "unavailable",
        "untracked_paths": 2
    });
    result(
        "workspace_diff",
        json!({
            "workspace_id":"ws-1", "session_id":"sess-1",
            "base":{"kind":"uncommitted"},
            "from":base_endpoint, "to":worktree_endpoint,
            "coverage":{"tracked_paths":3,"untracked_paths":2,"omitted_paths":2,"manifest_digest":null},
            "omissions":[],
            "incomplete_reason":"endpoint_coverage",
            "files":[{
                "change":{"kind":"modified","path":"src/lib.rs","previous_path":null},
                "binary":false,"added_lines":2,"deleted_lines":1,
                "hunks":[{"old_start":1,"old_lines":1,"new_start":1,"new_lines":2}]
            }]
        }),
    );
}

#[test]
fn checkpoint_based_workspace_diff_keeps_fixed_identity() {
    let fixed = json!({
        "baseline":{"kind":"checkpoint","checkpoint_id":"cp-1"},
        "tree_oid": BASE_TREE,
        "commit_oid": BASE_COMMIT,
        "coverage":{"tracked_paths":12,"untracked_paths":0,"omitted_paths":0,"manifest_digest":null},
        "omissions":[],
        "state": "complete",
        "untracked_paths": 0
    });
    let decoded = assert_wire::<WorkspaceDiffEndpoint>(fixed);
    assert_eq!(decoded.state, CheckpointState::Complete);
    // 工作树端携带 fixed 身份在类型上仍可构造，但服务端绝不这样返回；
    // 这里断言的是「可变端一律 null」的线缆约定被如实表达。
    let worktree = assert_wire::<WorkspaceDiffEndpoint>(json!({
        "baseline": null, "tree_oid": null, "commit_oid": null,
        "coverage": null, "omissions": [], "state": "unavailable", "untracked_paths": 0
    }));
    assert!(worktree.commit_oid.is_none());
    assert!(worktree.tree_oid.is_none());
}

#[test]
fn read_diff_review_carries_real_text_or_an_explicit_reason() {
    command(
        "read_diff_review",
        json!({
            "workspace_id":"ws-1", "session_id":"sess-1",
            "base":{"kind":"uncommitted"}, "path":"src/lib.rs"
        }),
    );
    let payload = json!({
        "workspace_id":"ws-1", "session_id":"sess-1",
        "base":{"kind":"uncommitted"},
        "path":"src/lib.rs", "previous_path":null, "kind":"modified", "binary":false,
        "patch":"diff --git a/src/lib.rs b/src/lib.rs\n--- a/src/lib.rs\n+++ b/src/lib.rs\n@@ -1 +1 @@\n-old\n+new\n",
        "patch_bytes":78, "truncated":false, "skip_reason":null,
        "base_commit_oid":BASE_COMMIT, "base_tree_oid":BASE_TREE,
        "head_commit_oid":null, "head_tree_oid":null,
        "observed_at":TIME
    });
    let decoded = assert_wire::<DiffReviewPayload>(payload);
    assert!(decoded.patch.expect("必须搬运真实行文本").contains("+new"));
    assert!(decoded.skip_reason.is_none());

    for (reason, truncated) in [
        (DiffReviewSkipReason::ReviewBudget, true),
        (DiffReviewSkipReason::BinaryContent, false),
        (DiffReviewSkipReason::Unchanged, false),
        (DiffReviewSkipReason::UnsupportedEncoding, true),
    ] {
        let raw = json!({
            "workspace_id":"ws-1", "session_id":"sess-1",
            "base":{"kind":"uncommitted"}, "path":"src/lib.rs",
            "previous_path":null, "kind":"unchanged", "binary":false,
            "patch":null, "patch_bytes":0, "truncated":truncated,
            "skip_reason": serde_json::to_value(reason).expect("原因标签"),
            "base_commit_oid":BASE_COMMIT, "base_tree_oid":BASE_TREE,
            "head_commit_oid":null, "head_tree_oid":null, "observed_at":TIME
        });
        let decoded = assert_wire::<DiffReviewPayload>(raw);
        assert_eq!(decoded.skip_reason, Some(reason));
        assert_eq!(decoded.truncated, reason.withholds_content());
        assert!(decoded.patch.is_none(), "命中原因时不得返回半份补丁");
    }
    result("diff_review", payload_for_result());
}

fn payload_for_result() -> Value {
    json!({
        "workspace_id":"ws-1", "session_id":"sess-1",
        "base":{"kind":"uncommitted"},
        "path":"src/lib.rs", "previous_path":null, "kind":"modified", "binary":false,
        "patch":"@@ -1 +1 @@\n-old\n+new\n", "patch_bytes":20,
        "truncated":false, "skip_reason":null,
        "base_commit_oid":BASE_COMMIT, "base_tree_oid":BASE_TREE,
        "head_commit_oid":null, "head_tree_oid":null, "observed_at":TIME
    })
}

#[test]
fn list_workspace_files_defaults_ignored_off_and_untracked_on() {
    let defaulted: WorkspaceFileTreeRequest =
        serde_json::from_value(json!({"workspace_id":"ws-1"})).expect("可选字段必须有默认值");
    assert!(!defaulted.include_ignored, "ignored 默认必须关闭");
    assert!(defaulted.include_untracked, "untracked 默认必须包含");
    assert_eq!(defaulted.directory_prefix, None);
    assert_eq!(defaulted.max_entries, None);
    assert_eq!(defaulted.max_depth, None);

    command(
        "list_workspace_files",
        json!({
            "workspace_id":"ws-1", "directory_prefix":"src/",
            "max_entries":64, "max_depth":8,
            "include_ignored":true, "include_untracked":true
        }),
    );
    let entries = json!([
        {"path":"src/lib.rs","kind":"file","tracked":true,"ignored":false,"depth":2},
        {"path":"src/link","kind":"symlink","tracked":true,"ignored":false,"depth":2},
        {"path":"src/vendor","kind":"submodule","tracked":true,"ignored":false,"depth":2},
        {"path":"src/.env.local","kind":"file","tracked":false,"ignored":true,"depth":2}
    ]);
    result(
        "workspace_file_tree",
        json!({
            "workspace_id":"ws-1",
            "entries":entries,
            "total_tracked":3, "total_untracked":0, "total_ignored":1,
            "truncated":false, "incomplete_reason":[],
            "observed_at":TIME
        }),
    );
    assert_wire::<FileTreeIncomplete>(json!("entry_budget"));
    assert_wire::<FileTreeIncomplete>(json!("depth_budget"));
    assert_wire::<FileTreeIncomplete>(json!("byte_budget"));
    assert_wire::<FileTreeIncomplete>(json!("path_not_representable"));
}

#[test]
fn session_less_requests_keep_the_same_wire_shape() {
    // #322：`session_id` 仍是必填 `String`，空串只是新增的合法取值，
    // 字段名、位置与结果回填方式都不变。
    command(
        "get_workspace_diff",
        json!({
            "workspace_id":"ws-1", "session_id":"",
            "base":{"kind":"uncommitted"}, "paths":[]
        }),
    );
    command(
        "read_diff_review",
        json!({
            "workspace_id":"ws-1", "session_id":"",
            "base":{"kind":"base_ref","reference":"refs/heads/main"},
            "path":"src/lib.rs"
        }),
    );

    let decoded: WorkspaceDiffRequest = serde_json::from_value(json!({
        "workspace_id":"ws-1", "session_id":"", "base":{"kind":"uncommitted"}
    }))
    .expect("空会话必须可解析");
    assert!(decoded.session_id.is_empty());
    assert!(decoded.paths.is_empty());

    // 空串不得变成默认值：省略 `session_id` 仍必须解析失败。
    assert!(
        serde_json::from_value::<WorkspaceDiffRequest>(json!({
            "workspace_id":"ws-1", "base":{"kind":"uncommitted"}
        }))
        .is_err(),
        "session_id 仍是必填字段"
    );
    assert!(
        serde_json::from_value::<ReadDiffReviewRequest>(json!({
            "workspace_id":"ws-1", "base":{"kind":"uncommitted"}, "path":"src/lib.rs"
        }))
        .is_err(),
        "session_id 仍是必填字段"
    );

    // 结果把空串原样回填，供客户端做响应关联。
    result(
        "workspace_diff",
        json!({
            "workspace_id":"ws-1", "session_id":"",
            "base":{"kind":"uncommitted"},
            "from":{
                "baseline":null, "tree_oid":BASE_TREE, "commit_oid":BASE_COMMIT,
                "coverage":null, "omissions":[], "state":"unavailable", "untracked_paths":0
            },
            "to":{
                "baseline":null, "tree_oid":null, "commit_oid":null,
                "coverage":null, "omissions":[], "state":"unavailable", "untracked_paths":0
            },
            "coverage":{"tracked_paths":0,"untracked_paths":0,"omitted_paths":0,"manifest_digest":null},
            "omissions":[], "incomplete_reason":null, "files":[]
        }),
    );
    result(
        "diff_review",
        json!({
            "workspace_id":"ws-1", "session_id":"",
            "base":{"kind":"uncommitted"},
            "path":"src/lib.rs", "previous_path":null, "kind":"unchanged", "binary":false,
            "patch":null, "patch_bytes":0, "truncated":false, "skip_reason":"unchanged",
            "base_commit_oid":BASE_COMMIT, "base_tree_oid":BASE_TREE,
            "head_commit_oid":null, "head_tree_oid":null, "observed_at":TIME
        }),
    );
    // 既有非空请求与结果线缆形态继续有效（同一测试证明两种取值共存）。
    command(
        "read_diff_review",
        json!({
            "workspace_id":"ws-1", "session_id":"sess-1",
            "base":{"kind":"checkpoint","checkpoint_id":"cp-1"}, "path":"src/lib.rs"
        }),
    );
}

#[test]
fn existing_shapes_and_version_are_untouched() {
    assert_eq!(PROTOCOL_VERSION, 1);
    // 既有 CompareCheckpoints 形状一字未改。
    assert_wire::<RpcCommand>(json!({
        "method":"compare_checkpoints",
        "params":{
            "workspace_id":"ws-1","session_id":"sess-1",
            "from":{"kind":"authorized_base_tree","tree_oid":BASE_TREE},
            "to":{"kind":"checkpoint","checkpoint_id":"cp-1"}
        }
    }));
    assert_wire::<RpcResponse>(
        json!({"request_id":"old","ok":true,"result":{"kind":"ack"},"error":null}),
    );
}

// ---------------------------------------------------------------------------
// Issue #322：工作区注册写入口（open_workspace / forget_workspace）
// ---------------------------------------------------------------------------

#[test]
fn workspace_registry_commands_are_additive_v1() {
    assert_eq!(PROTOCOL_VERSION, 1, "本 Issue 是 v1 加法，不得提升协议版本");
    assert_eq!(
        DaemonFeature::from_token("workspace_registry"),
        Some(DaemonFeature::WorkspaceRegistry)
    );
    // 未知令牌仍必须返回 None（旧客户端遇到新能力时只是忽略）。
    assert_eq!(DaemonFeature::from_token("not_a_feature"), None);
    assert_eq!(
        DaemonFeature::WorkspaceRegistry.token(),
        "workspace_registry"
    );

    // 缺省关闭：默认集合里新能力位不可用（fail-closed 前提）。
    assert!(!DaemonFeatureSet::default().is_enabled(DaemonFeature::WorkspaceRegistry));

    // 旧客户端视图：只声明既有四项时新能力位仍关闭，且没有任何未知令牌。
    let legacy = DaemonFeatureSet::from_features([
        DaemonFeature::ManagedScripts,
        DaemonFeature::Schedules,
        DaemonFeature::Heartbeats,
        DaemonFeature::ControlledPty,
    ]);
    assert!(!legacy.is_enabled(DaemonFeature::WorkspaceRegistry));
    assert!(legacy.unknown_tokens().is_empty());

    // 旧客户端读到含新令牌的声明时不报错：未知语义只保留原文，不参与判定。
    let mixed: DaemonFeatureSet = serde_json::from_str(
        r#"{"declared":["managed_scripts","workspace_registry","future_capability"]}"#,
    )
    .expect("含新令牌的能力声明必须可解析");
    assert!(mixed.is_enabled(DaemonFeature::ManagedScripts));
    assert!(mixed.is_enabled(DaemonFeature::WorkspaceRegistry));
    assert_eq!(mixed.unknown_tokens(), vec!["future_capability"]);
    let roundtrip: DaemonFeatureSet =
        serde_json::from_str(&serde_json::to_string(&mixed).expect("序列化能力声明"))
            .expect("反序列化能力声明");
    assert_eq!(roundtrip, mixed, "未知令牌必须原样保留");
}

#[test]
fn open_and_forget_workspace_wire_shapes() {
    // label 可省略：解析时缺失即 None（旧构造器不必填该字段）。
    let decoded: RpcCommand =
        serde_json::from_value(json!({"method":"open_workspace","params":{"path":"F:/repo"}}))
            .expect("省略 label 必须可解析");
    assert_eq!(
        decoded,
        RpcCommand::OpenWorkspace {
            path: "F:/repo".to_owned(),
            label: None,
        }
    );
    // 重编码后的规范形状：可选字段显式写 null（与既有可选字段同风格）。
    command("open_workspace", json!({"path":"F:/repo","label":null}));
    command(
        "open_workspace",
        json!({"path":"F:/repo","label":"我的仓库"}),
    );
    command("forget_workspace", json!({"workspace_id":"workspace:abc"}));

    let opened = json!({
        "workspace_id":"workspace:abc",
        "project_id":"project:def",
        "project_name":"repo",
        "display_path":"~/repo",
        "branch":"main",
        "isolation":{"kind":"local"},
        "agent_id":"agy",
        "model_id":"group/gpt-6.2-astra",
        "bucket":"done",
        "summary":"",
        "diff_stat":"",
        "label":null,
        "archived":false,
        "needs_recovery":false,
        "recovery_reason":null,
        "updated_at":TIME
    });
    assert_wire::<RpcResponse>(json!({
        "request_id":"r-1","ok":true,
        "result":{"kind":"workspace_opened","data":opened},
        "error":null
    }));

    // 分支读取失败的降级形状：空分支 + needs_recovery + 可执行原因。
    let degraded = json!({
        "workspace_id":"workspace:abc",
        "project_id":"project:def",
        "project_name":"repo",
        "display_path":"~/repo",
        "branch":"",
        "isolation":{"kind":"local"},
        "agent_id":"agy",
        "model_id":"group/gpt-6.2-astra",
        "bucket":"done",
        "summary":"",
        "diff_stat":"",
        "label":"我的仓库",
        "archived":false,
        "needs_recovery":true,
        "recovery_reason":"无法读取当前分支：无法读取分支引用文件",
        "updated_at":TIME
    });
    assert_wire::<WorkspaceSummary>(degraded);

    // 单元变体 `Ack` 不携带 `data` 键。
    assert_wire::<RpcResponse>(json!({
        "request_id":"r-2","ok":true,"result":{"kind":"ack"},"error":null
    }));
}

/// R2 阻断 7：`ServerHello.capabilities` **整个字段缺席**（不是 `null`）时必须仍可解码，
/// 且语义是「能力未知 / 不可用」。
///
/// 这是一条显式回归：不依赖 `#[serde(default)]` 的隐含保证，直接把字段从线上帧里删掉验证。
#[test]
fn server_hello_without_capabilities_field_decodes_as_unavailable() {
    let hello = ServerHello {
        daemon_version: "0.1.0".to_owned(),
        daemon_fingerprint: "fp".to_owned(),
        protocol_version: PROTOCOL_VERSION,
        magpie_detected: false,
        capabilities: Some(DaemonFeatureSet::from_features([
            DaemonFeature::WorkspaceRegistry,
        ])),
        snapshot_seq: Some(7),
        latest_seq: 7,
        snapshot: StateSnapshot::default(),
    };
    let mut value = serde_json::to_value(&hello).expect("握手帧应可序列化");
    let object = value.as_object_mut().expect("握手帧应为对象");
    assert!(
        object.remove("capabilities").is_some(),
        "夹具必须先真的删掉该字段（而不是置为 null）"
    );

    let legacy: ServerHello =
        serde_json::from_value(value).expect("旧版守护进程的握手帧（字段缺席）必须可解码");
    assert!(
        legacy.capabilities.is_none(),
        "字段缺席必须解码为 None（= 能力不可用）"
    );
    assert_eq!(legacy.latest_seq, 7);

    // `null` 也是兼容形态（部分旧实现会显式发 null）。
    let nulled: ServerHello = serde_json::from_value(json!({
        "daemon_version":"0.1.0",
        "daemon_fingerprint":"fp",
        "protocol_version":PROTOCOL_VERSION,
        "magpie_detected":false,
        "capabilities":null,
        "snapshot_seq":null,
        "latest_seq":0,
        "snapshot":serde_json::to_value(StateSnapshot::default()).expect("快照")
    }))
    .expect("capabilities=null 必须可解码");
    assert!(nulled.capabilities.is_none());
}

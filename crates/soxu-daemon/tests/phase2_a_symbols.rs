//! Phase 2-A：工作区只读符号索引（`#` 补全数据面）回归。

use chrono::Utc;
use soxu_daemon::{DaemonState, FeatureGate};
use soxu_protocol::{
    ActionableError, DaemonFeature, ErrorCode, ProjectSummary, RpcCommand, RpcRequest,
    RpcResultData, WorkspaceBucket, WorkspaceIsolation, WorkspaceSummary, WorkspaceSymbolKind,
    WorkspaceSymbolsRequest,
};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;

const WORKSPACE_ID: &str = "wks_phase2a_symbols";
const PROJECT_ID: &str = "project:phase2a_symbols";

fn git_ok(repo: &Path, args: &[&str]) -> String {
    let program = soxu_git::GitProbe::discover()
        .expect("本机 Git")
        .program()
        .to_path_buf();
    let output = std::process::Command::new(program)
        .current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args(args)
        .output()
        .expect("运行夹具 Git");
    assert!(
        output.status.success(),
        "{args:?} 失败：{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

struct Fixture {
    _dir: TempDir,
    repo: PathBuf,
    state: Arc<DaemonState>,
}

impl Fixture {
    fn new(features: FeatureGate) -> Self {
        let dir = TempDir::new().expect("夹具目录");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("src")).expect("建立源目录");
        std::fs::create_dir_all(repo.join("web")).expect("建立前端目录");
        git_ok(&repo, &["init", "--initial-branch=main"]);
        git_ok(&repo, &["config", "user.name", "Fixture"]);
        git_ok(&repo, &["config", "user.email", "fixture@soxu.invalid"]);
        std::fs::write(
            repo.join("src/lib.rs"),
            "pub struct Config {\n    limit: usize,\n}\n\
             pub enum Mode {\n    Fast,\n}\n\
             pub trait Runner {\n    fn run(&self);\n}\n\
             pub const LIMIT: usize = 10;\n\
             pub mod inner {\n    pub fn nested() {}\n}\n\
             impl Config {\n    pub fn parse_config(&self) {}\n}\n\
             pub async fn top_level() {}\n",
        )
        .expect("写入 Rust 夹具");
        std::fs::write(
            repo.join("web/app.ts"),
            "export interface Options { enabled: boolean }\n\
             export class App {\n  run() {}\n}\n\
             export function render() {}\n",
        )
        .expect("写入 TS 夹具");
        std::fs::write(repo.join("src/.env.rs"), "pub fn secret_symbol() {}\n")
            .expect("写入敏感路径夹具");
        std::fs::write(
            repo.join("src/big.rs"),
            format!(
                "pub fn oversized_symbol() {{}}\n// {}\n",
                "x".repeat(600 * 1024)
            ),
        )
        .expect("写入超限夹具");
        git_ok(&repo, &["add", "--", "."]);
        git_ok(&repo, &["commit", "-m", "fixture"]);
        std::fs::write(repo.join("untracked.rs"), "pub fn hidden_untracked() {}\n")
            .expect("写入未跟踪夹具");

        let state = Arc::new(
            DaemonState::open_with_environment(
                None,
                "http://127.0.0.1:0",
                false,
                soxu_magpie::EnvironmentMode::StandaloneNative,
            )
            .expect("打开守护进程")
            .with_feature_gate(features)
            .expect("注入能力位"),
        );
        state
            .upsert_project(ProjectSummary {
                project_id: PROJECT_ID.to_owned(),
                name: "符号夹具".to_owned(),
                display_path: "~/symbols".to_owned(),
                root_path: repo.to_string_lossy().into_owned(),
                is_git_repo: true,
                default_branch: Some("main".to_owned()),
                aggregated_bucket: WorkspaceBucket::Done,
                workspace_count: 1,
            })
            .expect("登记项目");
        state
            .upsert_workspace(WorkspaceSummary {
                workspace_id: WORKSPACE_ID.to_owned(),
                project_id: PROJECT_ID.to_owned(),
                project_name: "符号夹具".to_owned(),
                display_path: repo.to_string_lossy().into_owned(),
                branch: "main".to_owned(),
                isolation: WorkspaceIsolation::Local,
                agent_id: "codex".to_owned(),
                model_id: "codex-default".to_owned(),
                bucket: WorkspaceBucket::Done,
                summary: String::new(),
                diff_stat: String::new(),
                label: None,
                archived: false,
                needs_recovery: false,
                recovery_reason: None,
                updated_at: Utc::now(),
            })
            .expect("登记工作区");
        Self {
            _dir: dir,
            repo,
            state,
        }
    }

    fn symbols(
        &self,
        query: Option<&str>,
        limit: Option<u32>,
    ) -> Result<RpcResultData, ActionableError> {
        let response = self.state.handle_rpc(RpcRequest {
            request_id: "fixture".to_owned(),
            command: RpcCommand::ListWorkspaceSymbols(WorkspaceSymbolsRequest {
                workspace_id: WORKSPACE_ID.to_owned(),
                query: query.map(str::to_owned),
                limit,
            }),
        });
        if response.ok {
            Ok(response.result.expect("结果"))
        } else {
            Err(response.error.expect("错误"))
        }
    }
}

#[test]
fn scans_tracked_files_extracts_symbols_and_skips_sensitive_or_untracked() {
    let fixture = Fixture::new(FeatureGate::from_features([
        DaemonFeature::WorkspaceSymbols,
    ]));
    let before_head = std::fs::read(fixture.repo.join(".git/HEAD")).expect("读取 HEAD");
    let RpcResultData::WorkspaceSymbols(result) =
        fixture.symbols(Some("PARSE"), Some(20)).expect("符号检索")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(result.workspace_id, WORKSPACE_ID);
    let parse = result
        .symbols
        .iter()
        .find(|symbol| symbol.name == "parse_config")
        .expect("大小写不敏感命中方法");
    assert_eq!(parse.kind, WorkspaceSymbolKind::Method);
    assert_eq!(parse.path, "src/lib.rs");
    assert_eq!(parse.container.as_deref(), Some("Config"));
    assert!(parse.line >= 10);

    let RpcResultData::WorkspaceSymbols(all) = fixture.symbols(None, Some(200)).expect("全量符号")
    else {
        panic!("结果类型错误");
    };
    let names: Vec<&str> = all
        .symbols
        .iter()
        .map(|symbol| symbol.name.as_str())
        .collect();
    for expected in [
        "Config",
        "Mode",
        "Runner",
        "LIMIT",
        "inner",
        "nested",
        "parse_config",
        "top_level",
        "Options",
        "App",
        "run",
        "render",
    ] {
        assert!(names.contains(&expected), "缺少符号 {expected}: {names:?}");
    }
    assert!(
        !names.contains(&"secret_symbol"),
        "敏感路径 .env.rs 必须跳过"
    );
    assert!(
        !names.contains(&"hidden_untracked"),
        "未跟踪文件不得进入符号索引"
    );
    assert!(
        !names.contains(&"oversized_symbol"),
        "超过单文件字节上限的文件必须跳过"
    );
    assert!(all.limited, "存在超限文件时必须标记 limited");
    for symbol in &all.symbols {
        assert!(!symbol.path.starts_with('/'));
        assert!(!symbol.path.contains('\\'));
        assert!(!symbol.path.contains(':'));
        assert!(
            !symbol
                .path
                .split('/')
                .any(|part| part == ".." || part == ".")
        );
        assert!(!symbol.name.contains("private"));
    }
    assert!(
        all.symbols
            .iter()
            .any(|symbol| symbol.name == "Config" && symbol.kind == WorkspaceSymbolKind::Struct)
    );
    assert!(
        all.symbols
            .iter()
            .any(|symbol| symbol.name == "App" && symbol.kind == WorkspaceSymbolKind::Class)
    );
    assert!(
        all.symbols
            .iter()
            .any(|symbol| symbol.name == "Options" && symbol.kind == WorkspaceSymbolKind::Interface)
    );
    assert!(
        all.symbols
            .iter()
            .any(|symbol| symbol.name == "run" && symbol.kind == WorkspaceSymbolKind::Method)
    );
    assert_eq!(
        std::fs::read(fixture.repo.join(".git/HEAD")).expect("读取 HEAD"),
        before_head,
        "符号检索必须完全只读"
    );
}

#[test]
fn result_limit_marks_limited_and_invalid_requests_are_actionable() {
    let fixture = Fixture::new(FeatureGate::from_features([
        DaemonFeature::WorkspaceSymbols,
    ]));
    let RpcResultData::WorkspaceSymbols(result) =
        fixture.symbols(None, Some(2)).expect("有界符号检索")
    else {
        panic!("结果类型错误");
    };
    assert_eq!(result.symbols.len(), 2);
    assert!(result.limited, "截断结果必须标记 limited");

    let RpcResultData::WorkspaceSymbols(filtered) = fixture
        .symbols(Some("definitely_no_such_symbol"), None)
        .expect("空结果检索")
    else {
        panic!("结果类型错误");
    };
    assert!(filtered.symbols.is_empty());

    assert_eq!(
        fixture
            .symbols(None, Some(0))
            .expect_err("limit=0 必须拒绝")
            .code,
        ErrorCode::ValidationFailed
    );

    // 未知工作区 → NotFound，且不派生任何读取。
    let response = fixture.state.handle_rpc(RpcRequest {
        request_id: "unknown".to_owned(),
        command: RpcCommand::ListWorkspaceSymbols(WorkspaceSymbolsRequest {
            workspace_id: "wks_missing".to_owned(),
            query: None,
            limit: None,
        }),
    });
    assert_eq!(response.error.expect("错误").code, ErrorCode::NotFound);
}

#[test]
fn disabled_capability_rejects_before_reading_workspace() {
    let fixture = Fixture::new(FeatureGate::disabled());
    let error = fixture
        .symbols(Some("parse"), None)
        .expect_err("未声明能力位必须拒绝");
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert!(error.summary_zh.contains("workspace_symbols"));
}

#[test]
fn skips_tracked_paths_with_backslash_or_control_chars_before_reading() {
    let fixture = Fixture::new(FeatureGate::from_features([
        DaemonFeature::WorkspaceSymbols,
    ]));

    // 控制字符路径：Windows 与 Unix 都能创建并被 Git 追踪。
    let control_name = format!("bad{}.rs", '\u{7f}');
    std::fs::write(
        fixture.repo.join(&control_name),
        "pub fn control_path_symbol() {}\n",
    )
    .expect("写入控制字符路径夹具");
    git_ok(&fixture.repo, &["add", "--", &control_name]);
    git_ok(&fixture.repo, &["commit", "-m", "add control path fixture"]);

    // 反斜杠索引条目：磁盘上按平台可读取到同内容，但协议符号路径必须拒绝它。
    #[cfg(windows)]
    {
        std::fs::create_dir_all(fixture.repo.join("bad")).expect("建立夹具目录");
        std::fs::write(
            fixture.repo.join("bad").join("name.rs"),
            "pub fn backslash_path_symbol() {}\n",
        )
        .expect("写入反斜杠路径夹具");
    }
    #[cfg(not(windows))]
    {
        std::fs::write(
            fixture.repo.join("bad\\name.rs"),
            "pub fn backslash_path_symbol() {}\n",
        )
        .expect("写入反斜杠路径夹具");
    }
    let blob_source = if cfg!(windows) {
        "bad/name.rs"
    } else {
        "bad\\name.rs"
    };
    let blob = git_ok(&fixture.repo, &["hash-object", "-w", "--", blob_source]);
    git_ok(
        &fixture.repo,
        &[
            "-c",
            "core.protectNTFS=false",
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{blob},bad\\name.rs"),
        ],
    );

    let RpcResultData::WorkspaceSymbols(result) = fixture
        .symbols(None, Some(200))
        .expect("非法路径必须提前跳过，不得使整次 RPC 失败")
    else {
        panic!("结果类型错误");
    };
    assert!(result.symbols.iter().any(|symbol| symbol.name == "Config"));
    assert!(
        !result
            .symbols
            .iter()
            .any(|symbol| symbol.name == "control_path_symbol"),
        "含控制字符路径的符号不得进入结果：{:?}",
        result.symbols
    );
    assert!(
        !result
            .symbols
            .iter()
            .any(|symbol| symbol.name == "backslash_path_symbol"),
        "含反斜杠路径的符号不得进入结果：{:?}",
        result.symbols
    );
    serde_json::to_value(&result).expect("符号结果必须可按协议序列化");

    for query in ["control_path_symbol", "backslash_path_symbol"] {
        let RpcResultData::WorkspaceSymbols(filtered) = fixture
            .symbols(Some(query), None)
            .expect("定向查询同样不得因非法路径失败")
        else {
            panic!("结果类型错误");
        };
        assert!(
            filtered.symbols.is_empty(),
            "{query}: {:?}",
            filtered.symbols
        );
    }
}

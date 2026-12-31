//! Phase 2-A：剩余后端偏好生效回归（共享 Cargo 目标目录、命令默认超时、
//! 默认基准分支与 Worktree 位置策略）。

use chrono::Utc;
use soxu_daemon::pty::{PtyBackend, PtyChild, PtyControl, PtyHost, PtySpawnSpec};
use soxu_daemon::scripts::{FeatureGate as ScriptGate, ScriptService};
use soxu_daemon::state::{WorktreeAdmissionRequest, WorktreeCreationRequest};
use soxu_daemon::{DaemonState, FeatureGate};
use soxu_protocol::{
    ActionableError, DaemonFeature, ErrorCode, InspectScriptRequest, ManagedScriptEntry,
    OpenPtyRequest, ProjectSummary, PtyEnvPolicy, PtyExitStatus, PtySize, PtyWorkdirPolicy,
    RpcCommand, RpcRequest, RpcResultData, RunScriptRequest, ScriptCommand, ScriptCommandResult,
    ScriptId, ScriptRunState, ScriptUserArguments, SoxuPreferences, WorkspaceBucket,
    WorkspaceIsolation, WorkspaceSummary, WorktreeLocationMode,
};
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn strip_verbatim(path: PathBuf) -> PathBuf {
    let rendered = path.to_string_lossy();
    PathBuf::from(rendered.strip_prefix(r"\\?\").unwrap_or(&rendered))
}

const WORKSPACE_ID: &str = "wks_phase2a_prefs";
const PROJECT_ID: &str = "project:phase2a_prefs";

fn stub_program() -> String {
    let current = std::env::current_exe().expect("当前测试二进制");
    if soxu_protocol::ScriptProgram::try_from(current.to_string_lossy().into_owned()).is_ok()
        && current.is_file()
    {
        return current.to_string_lossy().into_owned();
    }
    let dir = std::env::temp_dir().join("soxu-phase2a-prefs-stub");
    std::fs::create_dir_all(&dir).expect("桩目录");
    let target = dir.join(if cfg!(windows) {
        "soxu-phase2a-prefs-stub.exe"
    } else {
        "soxu-phase2a-prefs-stub"
    });
    std::fs::copy(&current, &target).expect("复制桩");
    target.to_string_lossy().into_owned()
}

fn entry(script_id: &str, helper: &str) -> ManagedScriptEntry {
    let raw = serde_json::json!({
        "script_id": script_id,
        "display_name": "偏好回归脚本",
        "program": stub_program(),
        "argument_policy": {
            "fixed_arguments": [
                "--exact", helper, "--ignored", "--nocapture"
            ],
            "accepts_user_arguments": false,
            "max_user_arguments": 0,
            "max_user_argument_bytes": 4096
        },
        "workdir": { "kind": "workspace_root" },
        "risk": "low"
    });
    serde_json::from_value(raw).expect("脚本条目")
}

fn write_manifest(root: &Path, entries: &[ManagedScriptEntry]) {
    let raw = serde_json::json!({ "scripts": entries });
    std::fs::write(
        root.join("paseo.json"),
        serde_json::to_vec_pretty(&raw).expect("序列化清单"),
    )
    .expect("写入清单");
}

/// 受控子进程桩：把 CARGO_TARGET_DIR 写入当前工作目录的 target-env.txt。
#[test]
#[ignore = "受控子进程桩：仅由父测试经当前二进制重新执行"]
fn stub_write_target_env() {
    let value = std::env::var("CARGO_TARGET_DIR").unwrap_or_default();
    std::fs::write("target-env.txt", value).expect("写入环境观测文件");
}

/// 受控子进程桩：长时间挂起，用于验证默认超时预算。
#[test]
#[ignore = "受控子进程桩：仅由父测试经当前二进制重新执行"]
fn stub_idle_for_timeout() {
    std::thread::sleep(Duration::from_secs(60));
}

#[tokio::test]
async fn shared_cargo_target_preference_injects_controlled_directory_and_respects_toggle() {
    let dir = TempDir::new().expect("夹具目录");
    let root = dir.path().join("workspace");
    std::fs::create_dir_all(&root).expect("工作区目录");
    write_manifest(&root, &[entry("write-env", "stub_write_target_env")]);
    let data_dir = dir.path().join("data");
    let state = Arc::new(
        DaemonState::open(Some(&data_dir), "http://127.0.0.1:0", false)
            .expect("打开守护进程")
            .with_feature_gate(FeatureGate::from_features([DaemonFeature::ManagedScripts]))
            .expect("能力位"),
    );
    state
        .upsert_project(ProjectSummary {
            project_id: PROJECT_ID.to_owned(),
            name: "偏好夹具".to_owned(),
            display_path: "~/.phase2a".to_owned(),
            root_path: root.to_string_lossy().into_owned(),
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
            project_name: "偏好夹具".to_owned(),
            display_path: root.to_string_lossy().into_owned(),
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

    let run_script = || async {
        let response = state.handle_rpc(RpcRequest {
            request_id: "run".to_owned(),
            command: RpcCommand::RunScript(RunScriptRequest {
                workspace_id: WORKSPACE_ID.to_owned(),
                script_id: ScriptId::try_from("write-env".to_owned()).expect("脚本标识"),
                user_arguments: ScriptUserArguments::default(),
                idempotency_key: None,
                approval_id: None,
            }),
        });
        assert!(response.ok, "脚本启动失败：{:?}", response.error);
        let RpcResultData::ManagedScript(ScriptCommandResult::Accepted(accepted)) =
            response.result.expect("结果")
        else {
            panic!("结果类型错误");
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let response = state.handle_rpc(RpcRequest {
                request_id: "inspect".to_owned(),
                command: RpcCommand::InspectScript(InspectScriptRequest {
                    run_id: accepted.run_id.clone(),
                }),
            });
            if let Some(RpcResultData::ManagedScript(ScriptCommandResult::Snapshot(snapshot))) =
                response.result
                && matches!(
                    snapshot.state,
                    ScriptRunState::Exited | ScriptRunState::Failed | ScriptRunState::Cancelled
                )
            {
                assert_eq!(snapshot.state, ScriptRunState::Exited, "{snapshot:?}");
                break;
            }
            assert!(Instant::now() < deadline, "脚本未在限期内收敛");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };

    // 默认偏好 shared_cargo_target = true：注入工作区受控根内的共享目录。
    run_script().await;
    let injected = std::fs::read_to_string(root.join("target-env.txt")).expect("读取注入值");
    let expected = strip_verbatim(
        root.canonicalize()
            .expect("规范工作区根")
            .join(".soxu")
            .join("cargo-target"),
    );
    assert_eq!(PathBuf::from(&injected), expected);
    assert!(expected.starts_with(strip_verbatim(root.canonicalize().expect("规范根"))));

    // 关闭偏好后不再注入（本测试进程未显式设置 CARGO_TARGET_DIR 时）。
    if std::env::var_os("CARGO_TARGET_DIR").is_none() {
        let current = state.snapshot().expect("快照").preferences;
        let disabled = SoxuPreferences {
            shared_cargo_target: false,
            ..current
        };
        assert!(
            state
                .handle_rpc(RpcRequest {
                    request_id: "prefs".to_owned(),
                    command: RpcCommand::UpdatePreferences(disabled),
                })
                .ok
        );
        run_script().await;
        assert_eq!(
            std::fs::read_to_string(root.join("target-env.txt")).expect("读取关闭后的值"),
            ""
        );
    }
}

#[tokio::test]
async fn command_timeout_preference_applies_as_default_for_one_off_scripts() {
    let dir = TempDir::new().expect("夹具目录");
    write_manifest(dir.path(), &[entry("idle", "stub_idle_for_timeout")]);
    let service = ScriptService::new(
        ScriptGate::from_features([DaemonFeature::ManagedScripts]),
        Arc::new(soxu_daemon::NullScriptEventSink),
    );
    service
        .runner()
        .configure_defaults(Some(Duration::from_secs(1)), None);
    let accepted = match service
        .handle(
            Some(dir.path()),
            ScriptCommand::Run(RunScriptRequest {
                workspace_id: "wks_timeout".to_owned(),
                script_id: ScriptId::try_from("idle".to_owned()).expect("标识"),
                user_arguments: ScriptUserArguments::default(),
                idempotency_key: None,
                approval_id: None,
            }),
        )
        .expect("脚本启动")
    {
        ScriptCommandResult::Accepted(snapshot) => snapshot,
        other => panic!("结果类型错误：{other:?}"),
    };
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let snapshot = service
            .runner()
            .inspect(&accepted.run_id)
            .expect("查询运行");
        if matches!(
            snapshot.state,
            ScriptRunState::Exited | ScriptRunState::Failed | ScriptRunState::Cancelled
        ) {
            assert_eq!(
                snapshot.state,
                ScriptRunState::Cancelled,
                "默认超时预算应终止一次性脚本：{snapshot:?}"
            );
            return;
        }
        assert!(Instant::now() < deadline, "默认超时未在限期内生效");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

struct CapturingBackend {
    captured: Arc<Mutex<Vec<(String, String)>>>,
}

struct NullControl {
    polls: AtomicU32,
}

impl PtyControl for NullControl {
    fn resize(&self, _size: PtySize) -> Result<(), ActionableError> {
        Ok(())
    }
    fn terminate(&self) -> Result<(), ActionableError> {
        Ok(())
    }
    fn try_wait(&self) -> Result<Option<PtyExitStatus>, ActionableError> {
        let previous = self.polls.fetch_add(1, Ordering::AcqRel);
        Ok((previous > 0).then_some(PtyExitStatus {
            exit_code: Some(0),
            exit_signal: None,
        }))
    }
}

struct NullWriter;
impl Write for NullWriter {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        Ok(buffer.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl PtyBackend for CapturingBackend {
    fn spawn(&self, spec: &PtySpawnSpec) -> Result<PtyChild, ActionableError> {
        *self.captured.lock().expect("捕获锁") = spec.environment.clone();
        Ok(PtyChild {
            reader: Box::new(Cursor::new(Vec::<u8>::new())),
            writer: Box::new(NullWriter),
            control: Arc::new(NullControl {
                polls: AtomicU32::new(0),
            }),
        })
    }
}

#[test]
fn controlled_pty_injects_shared_cargo_target_under_workspace_root() {
    let dir = TempDir::new().expect("夹具目录");
    let captured = Arc::new(Mutex::new(Vec::new()));
    let host = PtyHost::new(
        FeatureGate::from_features([DaemonFeature::ControlledPty]),
        Arc::new(soxu_daemon::NullPtyEventSink),
        Arc::new(CapturingBackend {
            captured: Arc::clone(&captured),
        }),
    );
    host.set_shared_cargo_target_enabled(true);
    let request = OpenPtyRequest {
        workspace_id: WORKSPACE_ID.to_owned(),
        size: PtySize::new(80, 24).expect("尺寸"),
        workdir: PtyWorkdirPolicy::WorkspaceRoot,
        env_policy: PtyEnvPolicy::default(),
    };
    let _session = host.open(dir.path(), request).expect("打开 PTY");
    let environment = captured.lock().expect("捕获锁").clone();
    let (_, value) = environment
        .iter()
        .find(|(key, _)| key == "CARGO_TARGET_DIR")
        .unwrap_or_else(|| panic!("默认应注入共享 Cargo 目标目录：{environment:?}"));
    assert_eq!(
        PathBuf::from(value),
        strip_verbatim(
            dir.path()
                .canonicalize()
                .expect("规范根")
                .join(".soxu")
                .join("cargo-target")
        )
    );
}

#[tokio::test]
async fn default_branch_and_worktree_location_preferences_drive_resolution() {
    let dir = TempDir::new().expect("夹具目录");
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).expect("仓库目录");
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&data_dir).expect("数据目录");
    let state =
        DaemonState::open(Some(&data_dir), "http://127.0.0.1:0", false).expect("打开守护进程");
    assert_eq!(
        state.default_branch_preference(None).expect("默认分支"),
        "origin/main"
    );
    let sibling = state.worktree_container_root(&repo).expect("兄弟容器");
    assert_eq!(sibling, dir.path());
    let target = state
        .resolve_worktree_target(&repo, "wt-1")
        .expect("合法目标");
    assert_eq!(target, dir.path().join("wt-1"));
    assert_eq!(
        state
            .resolve_worktree_target(&repo, "../escape")
            .expect_err("逃逸目标必须拒绝")
            .code,
        ErrorCode::ValidationFailed
    );

    let current = state.snapshot().expect("快照").preferences;
    let updated = SoxuPreferences {
        default_branch: "refs/heads/main".to_owned(),
        worktree_location: WorktreeLocationMode::Central,
        ..current
    };
    assert!(
        state
            .handle_rpc(RpcRequest {
                request_id: "prefs".to_owned(),
                command: RpcCommand::UpdatePreferences(updated),
            })
            .ok
    );
    assert_eq!(
        state
            .default_branch_preference(Some("develop"))
            .expect("默认分支"),
        "refs/heads/main"
    );
    assert_eq!(
        state.worktree_container_root(&repo).expect("中心容器"),
        data_dir.join("worktrees")
    );

    // 非法偏好回退项目默认分支。
    let current = state.snapshot().expect("快照").preferences;
    let invalid = SoxuPreferences {
        default_branch: "--upload-pack=evil".to_owned(),
        ..current
    };
    assert!(
        state
            .handle_rpc(RpcRequest {
                request_id: "prefs-invalid".to_owned(),
                command: RpcCommand::UpdatePreferences(invalid),
            })
            .ok
    );
    assert_eq!(
        state
            .default_branch_preference(Some("develop"))
            .expect("回退分支"),
        "develop"
    );

    // 真实仓库：偏好分支存在时解析其提交，不存在时回退 HEAD。
    let program = soxu_git::GitProbe::discover()
        .expect("本机 Git")
        .program()
        .to_path_buf();
    let git = |args: &[&str]| {
        let output = std::process::Command::new(&program)
            .current_dir(&repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .args(args)
            .output()
            .expect("Git");
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    git(&["init", "--initial-branch=main"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@soxu.invalid"]);
    std::fs::write(repo.join("file.txt"), b"data\n").expect("写入文件");
    git(&["add", "--", "."]);
    git(&["commit", "-m", "fixture"]);
    let head = git(&["rev-parse", "HEAD"]);
    let current = state.snapshot().expect("快照").preferences;
    let valid = SoxuPreferences {
        default_branch: "main".to_owned(),
        ..current
    };
    assert!(
        state
            .handle_rpc(RpcRequest {
                request_id: "prefs-valid".to_owned(),
                command: RpcCommand::UpdatePreferences(valid),
            })
            .ok
    );
    let probe = soxu_git::GitProbe::discover().expect("GitProbe");
    assert_eq!(
        state
            .resolve_default_branch_oid(&probe, &repo, None)
            .await
            .expect("解析 main"),
        head
    );
    let current = state.snapshot().expect("快照").preferences;
    let missing = SoxuPreferences {
        default_branch: "refs/heads/missing-branch".to_owned(),
        ..current
    };
    assert!(
        state
            .handle_rpc(RpcRequest {
                request_id: "prefs-missing".to_owned(),
                command: RpcCommand::UpdatePreferences(missing),
            })
            .ok
    );
    assert_eq!(
        state
            .resolve_default_branch_oid(&probe, &repo, Some("bad ref"))
            .await
            .expect("回退 HEAD"),
        head
    );
}

fn preferences_workspace_template(project_id: &str, root: &Path) -> WorkspaceSummary {
    WorkspaceSummary {
        workspace_id: String::new(),
        project_id: project_id.to_owned(),
        project_name: "偏好夹具".to_owned(),
        display_path: root.to_string_lossy().into_owned(),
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
    }
}

fn create_directory_link(target: &Path, link: &Path) {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).expect("创建目录符号链接");
    }
    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_dir(target, link).is_err() {
            let status = std::process::Command::new("cmd")
                .arg("/C")
                .arg("mklink")
                .arg("/J")
                .arg(link)
                .arg(target)
                .status()
                .expect("调用目录联接工具");
            assert!(status.success(), "创建目录联接失败");
        }
    }
}

fn is_directory_link(path: &Path) -> bool {
    let metadata = std::fs::symlink_metadata(path).expect("读取目标元数据");
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn update_preferences(state: &DaemonState, update: impl FnOnce(&mut SoxuPreferences)) {
    let current = state.snapshot().expect("读取偏好快照").preferences;
    let mut next = current;
    update(&mut next);
    assert!(
        state
            .handle_rpc(RpcRequest {
                request_id: "prefs-worktree".to_owned(),
                command: RpcCommand::UpdatePreferences(next),
            })
            .ok
    );
}

#[tokio::test]
async fn production_worktree_creation_uses_preferences_and_rejects_unsafe_targets() {
    let dir = TempDir::new().expect("夹具目录");
    let repo = dir.path().join("repo");
    std::fs::create_dir_all(&repo).expect("仓库目录");
    let data_dir = dir.path().join("data");
    std::fs::create_dir_all(&data_dir).expect("数据目录");
    let registration = dir.path().join("registration");
    std::fs::create_dir_all(&registration).expect("注册目录");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&registration, std::fs::Permissions::from_mode(0o700))
            .expect("私有注册目录");
    }
    let state =
        DaemonState::open(Some(&data_dir), "http://127.0.0.1:0", false).expect("打开守护进程");
    state
        .upsert_project(ProjectSummary {
            project_id: PROJECT_ID.to_owned(),
            name: "偏好夹具".to_owned(),
            display_path: "~/.phase2a-worktree".to_owned(),
            root_path: repo.to_string_lossy().into_owned(),
            is_git_repo: true,
            default_branch: Some("main".to_owned()),
            aggregated_bucket: WorkspaceBucket::Done,
            workspace_count: 0,
        })
        .expect("登记项目");

    let program = soxu_git::GitProbe::discover()
        .expect("本机 Git")
        .program()
        .to_path_buf();
    let git = |args: &[&str]| {
        let output = std::process::Command::new(&program)
            .current_dir(&repo)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .args(args)
            .output()
            .expect("Git");
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    git(&["init", "--initial-branch=main"]);
    git(&["config", "user.name", "Fixture"]);
    git(&["config", "user.email", "fixture@soxu.invalid"]);
    let probe = soxu_git::GitProbe::discover().expect("GitProbe");

    // 真实默认分支解析：空仓库没有任何候选提交时必须 NotFound 且零副作用。
    let error = state
        .create_worktree(
            &probe,
            &WorktreeCreationRequest {
                state_root: &registration,
                request_id: "created-empty",
                project_id: PROJECT_ID,
                target_name: "wt-empty",
                branch_ref: "refs/heads/soxu/wt-empty",
                environment_mode: soxu_magpie::EnvironmentMode::StandaloneNative,
                magpie_config_dir: None,
            },
            preferences_workspace_template(PROJECT_ID, &repo),
        )
        .await
        .expect_err("空仓库不得创建 Worktree");
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(!registration.join("intents").exists());
    assert!(!data_dir.join("worktrees").exists());

    std::fs::write(repo.join("file.txt"), b"data\n").expect("写入文件");
    git(&["add", "--", "."]);
    git(&["commit", "-m", "fixture"]);

    // 项目不符、归档或请求身份冲突必须先于 Git 注册与容器创建拒绝。
    for (project_id, archived, workspace_id) in [
        ("another-project", false, ""),
        (PROJECT_ID, true, ""),
        (PROJECT_ID, false, "worktree:another-request"),
    ] {
        let mut workspace = preferences_workspace_template(project_id, &repo);
        workspace.archived = archived;
        workspace.workspace_id = workspace_id.to_owned();
        let error = state
            .create_worktree(
                &probe,
                &WorktreeCreationRequest {
                    state_root: &registration,
                    request_id: "identity-conflict",
                    project_id: PROJECT_ID,
                    target_name: "identity-conflict",
                    branch_ref: "refs/heads/soxu/identity-conflict",
                    environment_mode: soxu_magpie::EnvironmentMode::StandaloneNative,
                    magpie_config_dir: None,
                },
                workspace,
            )
            .await
            .expect_err("身份冲突必须拒绝");
        assert_eq!(error.code, ErrorCode::ValidationFailed);
        assert!(!registration.join("intents").exists());
        assert!(!data_dir.join("worktrees").exists());
        assert!(!dir.path().join("identity-conflict").exists());
        assert!(
            !git(&["branch", "--list", "soxu/identity-conflict"]).contains("identity-conflict")
        );
        assert!(state.snapshot().expect("快照").workspaces.is_empty());
    }

    // 目标容器内已有 symlink/reparse point 时必须在任何 Git 写入前拒绝。
    let outside = dir.path().join("outside");
    std::fs::create_dir_all(&outside).expect("外部目录");
    let central_container = data_dir.join("worktrees");
    std::fs::create_dir_all(&central_container).expect("中心容器");
    let central_target = central_container.join("wt-link");
    create_directory_link(&outside, &central_target);
    update_preferences(&state, |prefs| {
        prefs.default_branch = "main".to_owned();
        prefs.worktree_location = WorktreeLocationMode::Central;
    });
    let error = state
        .create_worktree(
            &probe,
            &WorktreeCreationRequest {
                state_root: &registration,
                request_id: "created-central",
                project_id: PROJECT_ID,
                target_name: "wt-link",
                branch_ref: "refs/heads/soxu/wt-link",
                environment_mode: soxu_magpie::EnvironmentMode::StandaloneNative,
                magpie_config_dir: None,
            },
            preferences_workspace_template(PROJECT_ID, &repo),
        )
        .await
        .expect_err("目标为目录链接必须拒绝");
    assert_eq!(error.code, ErrorCode::ValidationFailed);
    assert!(error.summary_zh.contains("符号链接") || error.summary_zh.contains("重解析点"));
    assert!(is_directory_link(&central_target), "拒绝不得移除原链接目标");
    let admission_error = state
        .admit_worktree(
            &probe,
            &WorktreeAdmissionRequest {
                state_root: &registration,
                request_id: "admit-link",
                target: &central_target,
                environment_mode: soxu_magpie::EnvironmentMode::StandaloneNative,
                magpie_config_dir: None,
            },
            preferences_workspace_template(PROJECT_ID, &repo),
        )
        .await
        .expect_err("准入入口同样必须拒绝目录链接目标");
    assert!(
        admission_error
            .downcast_ref::<ActionableError>()
            .is_some_and(|error| error.code == ErrorCode::ValidationFailed)
    );
    assert!(
        state.snapshot().expect("读取快照").workspaces.is_empty(),
        "拒绝不得登记工作区"
    );
    let refs = std::process::Command::new(&program)
        .current_dir(&repo)
        .args(["show-ref", "--verify", "refs/heads/soxu/wt-link"])
        .output()
        .expect("查询分支");
    assert!(!refs.status.success(), "拒绝时不得创建分支");
    assert!(!registration.join("intents").exists());

    // Sibling 模式按偏好容器装配目标并同样拒绝链接目标。
    let sibling_target = dir.path().join("wt-sibling");
    create_directory_link(&outside, &sibling_target);
    update_preferences(&state, |prefs| {
        prefs.worktree_location = WorktreeLocationMode::Sibling;
    });
    let error = state
        .create_worktree(
            &probe,
            &WorktreeCreationRequest {
                state_root: &registration,
                request_id: "created-sibling",
                project_id: PROJECT_ID,
                target_name: "wt-sibling",
                branch_ref: "refs/heads/soxu/wt-sibling",
                environment_mode: soxu_magpie::EnvironmentMode::StandaloneNative,
                magpie_config_dir: None,
            },
            preferences_workspace_template(PROJECT_ID, &repo),
        )
        .await
        .expect_err("Sibling 模式链接目标必须拒绝");
    assert_eq!(error.code, ErrorCode::ValidationFailed);
    assert!(!registration.join("intents").exists());

    // 目标名逃逸与非法分支引用在写入前拒绝。
    let escape = state
        .create_worktree(
            &probe,
            &WorktreeCreationRequest {
                state_root: &registration,
                request_id: "created-escape",
                project_id: PROJECT_ID,
                target_name: "../escape",
                branch_ref: "refs/heads/soxu/escape",
                environment_mode: soxu_magpie::EnvironmentMode::StandaloneNative,
                magpie_config_dir: None,
            },
            preferences_workspace_template(PROJECT_ID, &repo),
        )
        .await
        .expect_err("逃逸目标拒绝");
    assert_eq!(escape.code, ErrorCode::ValidationFailed);
    let bad_branch = state
        .create_worktree(
            &probe,
            &WorktreeCreationRequest {
                state_root: &registration,
                request_id: "created-branch",
                project_id: PROJECT_ID,
                target_name: "wt-branch",
                branch_ref: "main",
                environment_mode: soxu_magpie::EnvironmentMode::StandaloneNative,
                magpie_config_dir: None,
            },
            preferences_workspace_template(PROJECT_ID, &repo),
        )
        .await
        .expect_err("非法分支引用拒绝");
    assert_eq!(bad_branch.code, ErrorCode::ValidationFailed);
    assert!(!registration.join("intents").exists());
}

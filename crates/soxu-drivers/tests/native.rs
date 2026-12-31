use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use soxu_drivers::{
    Control, ControlSupport, DriverError, DriverEvent, NativeCliKind, NativeDriver, Outcome,
    Persistence, RunRequest, RunTarget, RunningTurn, SessionMode, UsageScope, discover_history,
};

const PROMPT: &str = "-n \"引号\" & | < > ^ ; %PATH% !test! $(false) `literal`\n第二行\\";
const PROVIDER_PROMPT: &str = "Repeat the fixture marker SOXU_ALPHA.";
const SESSION: &str = "aabbccdd-1234-4234-8234-aabbccddeeff";

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "Soxu fixture {} {timestamp} {}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("create isolated fixture");
        // 原生夹具以 `getcwd()` 的物理路径校对工作目录，Unix 上系统临时目录可能是
        // 别名，测试根须取自真实路径；Windows 保留原路径以满足 Node cwd 契约。
        #[cfg(unix)]
        let path = path.canonicalize().expect("canonicalize isolated fixture");
        Self(path)
    }

    fn dir(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(&path).expect("create child fixture");
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let root = std::env::temp_dir().canonicalize();
        if let (Ok(root), Ok(path)) = (root, self.0.canonicalize())
            && path.parent() == Some(root.as_path())
            && path.file_name() == self.0.file_name()
        {
            let _ = fs::remove_dir_all(path);
        }
    }
}

fn node() -> Option<PathBuf> {
    std::env::var_os("SOXU_TEST_NODE")
        .map(PathBuf::from)
        .or_else(|| {
            let path = std::env::var_os("PATH")?;
            let name = if cfg!(windows) { "node.exe" } else { "node" };
            std::env::split_paths(&path)
                .filter(|dir| dir.is_absolute())
                .map(|dir| dir.join(name))
                .find(|file| file.is_file())
        })
}

fn fixture(
    scratch: &Scratch,
    kind: NativeCliKind,
    label: &str,
    mode: &str,
    cwd: &Path,
) -> NativeDriver {
    let script = scratch.0.join("native stream fixture.cjs");
    fs::write(&script, include_bytes!("fixtures/stream.cjs")).expect("install test fixture");
    NativeDriver::with_program(
        kind,
        node().expect("Node is required for native process tests; set SOXU_TEST_NODE"),
        [script.into_os_string()],
    )
    .expect("native entry")
    .with_env("SOXU_FIXTURE_KIND", Some(label.into()))
    .with_env("SOXU_FIXTURE_MODE", Some(mode.into()))
    .with_env("SOXU_FIXTURE_PROMPT", Some(PROMPT.into()))
    .with_env("SOXU_FIXTURE_CWD", Some(cwd.as_os_str().to_owned()))
}

async fn event(turn: &mut RunningTurn) -> Option<DriverEvent> {
    tokio::time::timeout(Duration::from_secs(12), turn.next_event())
        .await
        .expect("event deadline")
}

async fn collect(mut turn: RunningTurn) -> Vec<DriverEvent> {
    let mut events = Vec::new();
    while let Some(next) = event(&mut turn).await {
        events.push(next);
    }
    events
}

#[tokio::test]
#[cfg(any(windows, unix))]
async fn antigravity_cancel_and_drop_reap_the_hook_process_tree() {
    let scratch = Scratch::new();
    let node = node().expect("Node is required for the process tree fixture");
    let script = scratch.0.join("antigravity process tree.cjs");
    fs::write(
        &script,
        include_bytes!("fixtures/antigravity-process-tree.cjs"),
    )
    .expect("写入进程树夹具");
    for drop_turn in [false, true] {
        let pid_file = scratch.0.join(format!("pids-{drop_turn}"));
        let mut driver = NativeDriver::with_program(
            NativeCliKind::Antigravity,
            node.clone(),
            [script.as_os_str().to_owned()],
        )
        .expect("配置进程树夹具")
        .without_inherited_env()
        .with_env(
            "SOXU_TEST_TREE_PIDS",
            Some(pid_file.clone().into_os_string()),
        );
        if let Some(system_root) = std::env::var_os("SystemRoot") {
            driver = driver.with_env("SystemRoot", Some(system_root));
        }
        let mut turn = driver
            .start(RunRequest::new(
                RunTarget::QuickChat(scratch.0.clone()),
                "tree",
            ))
            .expect("启动进程树夹具");
        assert!(matches!(event(&mut turn).await, Some(DriverEvent::Text(_))));
        let pids = fs::read_to_string(&pid_file).expect("读取进程树 PID");
        if drop_turn {
            drop(turn);
        } else {
            turn.control().cancel();
            assert_eq!(
                event(&mut turn).await,
                Some(DriverEvent::Finished(Outcome::Cancelled))
            );
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
        loop {
            let check = tokio::process::Command::new(&node)
                .arg(&script)
                .arg("check")
                .args(pids.split_whitespace())
                .stdin(std::process::Stdio::null())
                .output()
                .await
                .expect("执行进程存活探针");
            if check.status.success() {
                break;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "进程树回收超时：{}",
                String::from_utf8_lossy(&check.stderr)
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

#[tokio::test]
async fn codex_streams_both_targets_and_preserves_unknown_telemetry() {
    let scratch = Scratch::new();
    let quick = scratch.dir("quick chat");
    let local = scratch.dir("local project");
    for target in [RunTarget::QuickChat(quick), RunTarget::Directory(local)] {
        let driver = fixture(
            &scratch,
            NativeCliKind::Codex,
            "codex",
            "ok",
            target.directory(),
        );
        let mut request = RunRequest::new(target, PROMPT);
        request.persistence = Persistence::Ephemeral;
        let events = collect(driver.start(request).expect("spawn Codex fixture")).await;
        assert!(events.contains(&DriverEvent::Text(PROMPT.into())));
        assert!(events.contains(&DriverEvent::MalformedOutput));
        assert_eq!(
            events.last(),
            Some(&DriverEvent::Finished(Outcome::Succeeded))
        );
        let result = events
            .iter()
            .find_map(|event| match event {
                DriverEvent::Usage {
                    scope: UsageScope::Turn,
                    telemetry,
                    ..
                } => Some(telemetry),
                _ => None,
            })
            .expect("native usage");
        assert_eq!(result.total_tokens, Some(13));
        assert_eq!(result.cache_hit_pct, Some(20.0));
        assert_eq!(result.used_context_tokens, None);
        assert_eq!(result.api_cost_usd, None);
    }
}

#[tokio::test]
async fn other_stdout_formats_and_argv_pass_through_directly() {
    let scratch = Scratch::new();
    let cwd = scratch.dir("project with spaces & metadata");
    for (kind, label) in [
        (NativeCliKind::ClaudeCode, "claude"),
        (NativeCliKind::QwenCode, "qwen"),
        (NativeCliKind::OpenCode, "opencode"),
        (NativeCliKind::Antigravity, "agy"),
        (NativeCliKind::Copilot, "copilot"),
    ] {
        let driver = fixture(&scratch, kind, label, "ok", &cwd);
        let events = collect(
            driver
                .start(RunRequest::new(RunTarget::Directory(cwd.clone()), PROMPT))
                .expect("spawn"),
        )
        .await;
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, DriverEvent::Text(_)))
                .count(),
            1,
            "{kind:?}"
        );
        assert!(
            events.contains(&DriverEvent::Text(PROMPT.into())),
            "{kind:?}"
        );
        assert_eq!(
            events.last(),
            Some(&DriverEvent::Finished(Outcome::Succeeded)),
            "{kind:?}"
        );
    }
}

#[tokio::test]
async fn codex_resume_and_fork_identifiers_are_separate_arguments() {
    let scratch = Scratch::new();
    let cwd = scratch.dir("historical workspace");
    for (session, flag) in [
        (SessionMode::Resume(SESSION.into()), "resume"),
        (SessionMode::Fork(SESSION.into()), "fork"),
    ] {
        let driver = fixture(&scratch, NativeCliKind::Codex, "codex", "ok", &cwd)
            .with_env("SOXU_FIXTURE_SESSION", Some(flag.into()));
        let mut request = RunRequest::new(RunTarget::Directory(cwd.clone()), PROMPT);
        request.session = session;
        let events = collect(driver.start(request).expect("spawn")).await;
        assert_eq!(
            events.last(),
            Some(&DriverEvent::Finished(Outcome::Succeeded))
        );
    }
}

#[tokio::test]
async fn codex_handles_failure_truncation_and_oversized_records() {
    let scratch = Scratch::new();
    let cwd = scratch.dir("fault fixture");
    for (mode, outcome) in [
        ("fail", Outcome::ProcessFailed { code: Some(7) }),
        ("truncated", Outcome::Incomplete),
        ("overflow", Outcome::Succeeded),
    ] {
        let driver = fixture(&scratch, NativeCliKind::Codex, "codex", mode, &cwd);
        let events = collect(
            driver
                .start(RunRequest::new(RunTarget::QuickChat(cwd.clone()), PROMPT))
                .expect("spawn"),
        )
        .await;
        assert_eq!(events.last(), Some(&DriverEvent::Finished(outcome)));
        if mode == "fail" {
            assert!(events.contains(&DriverEvent::NativeError));
        } else {
            assert!(events.contains(&DriverEvent::MalformedOutput));
        }
        assert!(!format!("{events:?}").contains("private diagnostic"));
    }
}

#[tokio::test]
async fn codex_interrupt_is_process_control_and_queue_is_deferred() {
    let scratch = Scratch::new();
    let cwd = scratch.dir("hold");
    let driver = fixture(&scratch, NativeCliKind::Codex, "codex", "hold", &cwd);
    let mut turn = driver
        .start(RunRequest::new(RunTarget::QuickChat(cwd), PROMPT))
        .expect("spawn");
    while event(&mut turn).await.expect("start") != DriverEvent::TurnStarted {}
    let control = turn.control();
    assert_eq!(
        control
            .send(1, Control::Queue(PROMPT.into()))
            .expect("state"),
        ControlSupport::DeferredToCaller
    );
    assert_eq!(
        control
            .send(2, Control::Steer(PROMPT.into()))
            .expect("state"),
        ControlSupport::Unavailable
    );
    assert_eq!(
        control.send(3, Control::Interrupt).expect("state"),
        ControlSupport::Process
    );
    assert_eq!(
        collect(turn).await.last(),
        Some(&DriverEvent::Finished(Outcome::Cancelled))
    );
}

#[tokio::test]
async fn pi_acknowledges_native_controls_including_abort_after_settled() {
    let scratch = Scratch::new();
    let cwd = scratch.dir("pi project");
    let driver = fixture(&scratch, NativeCliKind::Pi, "pi", "ok", &cwd);
    let file = cwd.join("prior session with spaces & metadata.jsonl");
    let mut request = RunRequest::new(RunTarget::Directory(cwd), PROMPT);
    request.session = SessionMode::Fork(file.into_os_string());
    let mut turn = driver.start(request).expect("spawn");
    while event(&mut turn).await.expect("start") != DriverEvent::TurnStarted {}
    let control = turn.control();
    assert!(control.is_active());
    for (id, command) in [
        (1, Control::Queue(PROMPT.into())),
        (2, Control::Steer(PROMPT.into())),
        (3, Control::Interrupt),
    ] {
        assert_eq!(
            control.send(id, command).expect("native control"),
            ControlSupport::Native
        );
    }
    let events = collect(turn).await;
    assert!(!control.is_active());
    for id in 1..=3 {
        assert!(events.contains(&DriverEvent::ControlAck { id, accepted: true }));
    }
    assert!(events.iter().any(|event| matches!(
        event,
        DriverEvent::Usage { scope: UsageScope::Context, telemetry, .. }
            if telemetry.used_context_tokens == Some(123)
    )));
    assert_eq!(
        events.last(),
        Some(&DriverEvent::Finished(Outcome::Cancelled))
    );
}

#[tokio::test]
#[ignore = "需要本机 Codex 和 loopback 连接"]
async fn real_codex_quick_chat_directory_resume_and_fork() {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, BufReader};

    let scratch = Scratch::new();
    let home = scratch.dir("isolated codex home");
    let quick = scratch.dir("quick chat");
    let local = scratch.dir("local project");
    fs::write(local.join("fixture.txt"), "local project fixture").expect("local file");
    let script = scratch.0.join("loopback provider.cjs");
    let requests = scratch.0.join("provider request stages.log");
    fs::write(&requests, "").expect("initialize provider stages");
    fs::write(&script, include_bytes!("fixtures/provider.cjs")).expect("provider fixture");
    let mut provider = tokio::process::Command::new(node().expect("Node"))
        .arg(script)
        .env("SOXU_FIXTURE_PROMPT", PROVIDER_PROMPT)
        .env("SOXU_FIXTURE_REQUEST_LOG", &requests)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("start loopback provider");
    let mut output = BufReader::new(provider.stdout.take().expect("provider stdout")).lines();
    let port: u16 = tokio::time::timeout(Duration::from_secs(8), output.next_line())
        .await
        .expect("provider deadline")
        .expect("port output")
        .expect("port")
        .parse()
        .expect("loopback port");
    fs::write(
        home.join("config.toml"),
        format!(
            r#"model = "soxu-fixture"
model_provider = "fixture"

[model_providers.fixture]
name = "Soxu loopback fixture"
base_url = "http://127.0.0.1:{port}/v1"
wire_api = "responses"
request_max_retries = 0
stream_max_retries = 0
"#
        ),
    )
    .expect("write isolated config");
    let driver = match std::env::var_os("SOXU_TEST_CODEX") {
        Some(path) => NativeDriver::with_program(NativeCliKind::Codex, path.into(), []),
        None => NativeDriver::discover(NativeCliKind::Codex),
    }
    .expect("installed Codex")
    .with_env("CODEX_HOME", Some(home.clone().into_os_string()))
    .with_env("HTTP_PROXY", None)
    .with_env("HTTPS_PROXY", None)
    .with_env("ALL_PROXY", None)
    .with_env("NO_PROXY", Some("127.0.0.1,localhost".into()))
    .with_env("CODEX_CLI_DISABLE_UPDATE_CHECK", Some("1".into()));
    let version = tokio::time::timeout(
        Duration::from_secs(20),
        tokio::process::Command::new(driver.program())
            .arg("--version")
            .current_dir(&quick)
            .env("CODEX_HOME", &home)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .expect("Codex version deadline")
    .expect("Codex executable");
    assert!(
        version.status.success(),
        "Codex executable={:?}",
        driver.program()
    );
    let version = String::from_utf8_lossy(&version.stdout);
    assert!(version.starts_with("codex-cli "));
    eprintln!(
        "Codex executable={:?}, version={}, isolated_home={}, provider=ready",
        driver.program(),
        version.trim(),
        home.join("config.toml").is_file()
    );

    let mut request = RunRequest::new(RunTarget::QuickChat(quick), PROVIDER_PROMPT);
    request.persistence = Persistence::Ephemeral;
    assert_codex_turn(
        collect_codex_loopback(
            driver.start(request).expect("quick chat"),
            "QuickChat",
            &requests,
        )
        .await,
        "SOXU_NEW",
    );
    let sessions = home.join("sessions");
    assert!(
        discover_history(NativeCliKind::Codex, &sessions)
            .expect("quick history")
            .entries
            .is_empty()
    );

    let target = RunTarget::Directory(local);
    let events = collect_codex_loopback(
        driver
            .start(RunRequest::new(target.clone(), PROVIDER_PROMPT))
            .expect("local chat"),
        "Directory",
        &requests,
    )
    .await;
    let original = assert_codex_turn(events, "SOXU_NEW");
    let history = discover_history(NativeCliKind::Codex, &sessions).expect("local history");
    let entry = history
        .entries
        .iter()
        .find(|entry| entry.id == original)
        .expect("native rollout");
    let mut request = RunRequest::new(target.clone(), format!("resume {PROVIDER_PROMPT}"));
    request.session = entry.resume();
    let events =
        collect_codex_loopback(driver.start(request).expect("resume"), "Resume", &requests).await;
    assert_eq!(assert_codex_turn(events, "SOXU_RESUMED"), original);

    let mut request = RunRequest::new(target, format!("fork {PROVIDER_PROMPT}"));
    request.session = entry.fork().expect("fork mode");
    let events =
        collect_codex_loopback(driver.start(request).expect("fork"), "Fork", &requests).await;
    assert_ne!(assert_codex_turn(events, "SOXU_FORKED"), original);
    assert_eq!(
        discover_history(NativeCliKind::Codex, &sessions)
            .expect("forked history")
            .entries
            .len(),
        2
    );
    let request_log = fs::read_to_string(&requests).expect("request stages");
    assert_eq!(
        request_log
            .lines()
            .filter(|line| *line == "responses_post")
            .count(),
        4,
        "{request_log}"
    );
    assert_eq!(
        request_log
            .lines()
            .filter(|line| *line == "SOXU_NEW")
            .count(),
        2,
        "{request_log}"
    );
    assert!(request_log.contains("SOXU_RESUMED\n") && request_log.contains("SOXU_FORKED\n"));
    eprintln!("loopback provider accepted four /responses requests and verified parent history");
    provider.kill().await.expect("reap loopback fixture");
}

async fn collect_codex_loopback(
    mut turn: RunningTurn,
    stage: &str,
    requests: &Path,
) -> Vec<DriverEvent> {
    let mut events = Vec::new();
    let result = tokio::time::timeout(Duration::from_secs(45), async {
        while let Some(event) = turn.next_event().await {
            events.push(event);
        }
    })
    .await;
    if result.is_err() {
        turn.control().cancel();
        let phases = events
            .iter()
            .map(std::mem::discriminant)
            .collect::<Vec<_>>();
        panic!(
            "{stage} deadline; event kinds={phases:?}; provider stages={:?}",
            fs::read_to_string(requests)
        );
    }
    assert_eq!(
        events.last(),
        Some(&DriverEvent::Finished(Outcome::Succeeded)),
        "{stage}; provider stages={:?}",
        fs::read_to_string(requests)
    );
    events
}

fn assert_codex_turn(events: Vec<DriverEvent>, expected: &str) -> String {
    assert_eq!(
        events.last(),
        Some(&DriverEvent::Finished(Outcome::Succeeded)),
        "{events:?}"
    );
    assert!(events.contains(&DriverEvent::TurnStarted));
    assert!(events.contains(&DriverEvent::Text(expected.into())));
    let usage = events
        .iter()
        .find_map(|event| match event {
            DriverEvent::Usage {
                scope: UsageScope::Turn,
                telemetry,
                ..
            } => Some(telemetry),
            _ => None,
        })
        .expect("native turn usage");
    assert!(
        usage.input_tokens.is_some() && usage.output_tokens.is_some(),
        "expected={expected}, usage={usage:?}"
    );
    events
        .into_iter()
        .find_map(|event| match event {
            DriverEvent::Session { id } => Some(id),
            _ => None,
        })
        .expect("native session ID")
}

#[tokio::test]
#[ignore = "需要已登录的本机 Codex 和推理网络"]
async fn signed_in_codex_streams_both_targets() {
    let scratch = Scratch::new();
    let quick = scratch.dir("quick chat");
    let local = scratch.dir("local project");
    fs::write(local.join("fixture.txt"), "local project fixture").expect("local file");
    let driver = NativeDriver::discover(NativeCliKind::Codex)
        .expect("installed Codex")
        .with_env("CODEX_CLI_DISABLE_UPDATE_CHECK", Some("1".into()));
    for target in [RunTarget::QuickChat(quick), RunTarget::Directory(local)] {
        let mut request =
            RunRequest::new(target, "Reply with exactly SOXU_SMOKE_OK. Use no tools.");
        request.persistence = Persistence::Ephemeral;
        let turn = driver.start(request).expect("start installed Codex");
        let mut turn = turn;
        let (mut session, mut started, mut text, mut usage) = (false, false, false, false);
        let mut outcome = None;
        tokio::time::timeout(Duration::from_secs(45), async {
            while let Some(event) = turn.next_event().await {
                match event {
                    DriverEvent::Session { .. } => session = true,
                    DriverEvent::TurnStarted => started = true,
                    DriverEvent::Text(answer) => text |= answer.trim() == "SOXU_SMOKE_OK",
                    DriverEvent::Usage {
                        scope: UsageScope::Turn,
                        telemetry,
                        ..
                    } => {
                        usage |=
                            telemetry.input_tokens.is_some() && telemetry.output_tokens.is_some();
                    }
                    DriverEvent::Finished(result) => outcome = Some(result),
                    _ => {}
                }
            }
        })
        .await
        .expect("signed-in Codex deadline");
        assert_eq!(
            outcome,
            Some(Outcome::Succeeded),
            "session={session}, started={started}, usage={usage}"
        );
        assert!(
            session && started && text && usage,
            "session={session}, started={started}, expected_text={text}, usage={usage}"
        );
    }
}

#[test]
fn unsupported_modes_and_argument_injection_are_rejected_before_spawn() {
    let scratch = Scratch::new();
    let cwd = scratch.dir("project");
    let path = scratch.0.join("unused.exe");
    let driver = NativeDriver::with_program(NativeCliKind::Copilot, path, []).expect("configured");
    let mut request = RunRequest::new(RunTarget::Directory(cwd.clone()), PROMPT);
    request.session = SessionMode::Fork(SESSION.into());
    assert!(matches!(
        driver.start(request),
        Err(DriverError::Unsupported("fork"))
    ));
    let mut request = RunRequest::new(RunTarget::Directory(cwd.clone()), PROMPT);
    request.session = SessionMode::Resume("--allow-all".into());
    assert!(matches!(
        driver.start(request),
        Err(DriverError::InvalidRequest("session id"))
    ));
    let mut request = RunRequest::new(RunTarget::Directory(cwd), PROMPT);
    request.persistence = Persistence::Ephemeral;
    assert!(matches!(
        driver.start(request),
        Err(DriverError::Unsupported("ephemeral"))
    ));
}

#[cfg(windows)]
#[test]
fn script_shims_are_rejected() {
    let scratch = Scratch::new();
    for name in ["pi.cmd", "copilot.ps1", "qwen.bat"] {
        assert!(matches!(
            NativeDriver::with_program(NativeCliKind::Pi, scratch.0.join(name), []),
            Err(DriverError::ScriptShim)
        ));
    }
}

#[test]
fn history_is_read_only_and_uses_verified_native_session_identity() {
    use NativeCliKind::{ClaudeCode, Codex, Copilot, OpenCode, Pi, QwenCode};
    let scratch = Scratch::new();
    let cases = [
        (
            Codex,
            "sessions/2026/11",
            format!("rollout-{SESSION}.jsonl"),
            serde_json::json!({"type":"session_meta","payload":{"id":SESSION}}),
        ),
        (
            Pi,
            "pi workspace",
            "old session.jsonl".into(),
            serde_json::json!({"type":"session","id":SESSION}),
        ),
        (
            ClaudeCode,
            "claude project",
            format!("{SESSION}.jsonl"),
            serde_json::json!({"type":"user","sessionId":SESSION}),
        ),
        (
            QwenCode,
            "qwen project/chats",
            format!("{SESSION}.jsonl"),
            serde_json::json!({"type":"user","uuid":"message","sessionId":SESSION}),
        ),
        (
            Copilot,
            SESSION,
            "events.jsonl".into(),
            serde_json::json!({"type":"session.start","data":{"sessionId":SESSION}}),
        ),
    ];
    for (kind, dir, file, payload) in cases {
        let root = scratch.dir(kind.binary_name());
        let dir = root.join(dir);
        fs::create_dir_all(&dir).expect("session path");
        let path = dir.join(file);
        let history = format!("malformed\n{payload}\n");
        fs::write(&path, &history).expect("session fixture");
        let result = discover_history(kind, &root).expect("read-only history");
        assert_eq!(result.entries.len(), 1, "{kind:?}");
        assert_eq!(result.entries[0].id, SESSION);
        assert_eq!(result.entries[0].fork().is_some(), kind != Copilot);
        let expected = if kind == Pi {
            path.as_os_str().to_owned()
        } else {
            OsString::from(SESSION)
        };
        assert_eq!(result.entries[0].resume(), SessionMode::Resume(expected));
        assert_eq!(fs::read_to_string(&path).expect("read fixture"), history);
    }
    assert_eq!(
        discover_history(OpenCode, &scratch.0)
            .expect_err("unavailable")
            .kind(),
        std::io::ErrorKind::Unsupported
    );
}

// ---------------------------------------------------------------------------
// 驱动域 Job 全覆盖（#240 P2c）
// ---------------------------------------------------------------------------

/// 夹具记录的两个 PID：父进程（夹具自身）与它派生后立即放手的孙进程。
#[cfg(windows)]
fn read_pids(path: &Path) -> Vec<u32> {
    fs::read_to_string(path)
        .expect("读取夹具 PID")
        .split_whitespace()
        .map(|pid| pid.parse().expect("PID"))
        .collect()
}

/// 用夹具的 `check` 子命令核对 PID 是否仍可观测；返回「仍存活的个数」。
///
/// 退出码为负数表示探针本身没跑起来，必须与「全部消失」区分开。
#[cfg(windows)]
async fn alive_count(node: &Path, script: &Path, pids: &[u32]) -> i32 {
    let output = tokio::process::Command::new(node)
        .arg(script)
        .arg("check")
        .args(pids.iter().map(u32::to_string))
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .expect("执行存活探针");
    output.status.code().unwrap_or(-1)
}

/// 有界等待给定 PID 全部不可观测。
#[cfg(windows)]
async fn wait_until_all_gone(node: &Path, script: &Path, pids: &[u32], kind: NativeCliKind) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let alive = alive_count(node, script, pids).await;
        assert!(alive >= 0, "{kind:?} 存活探针未能执行");
        if alive == 0 {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{kind:?} 回合结束后仍有 {alive} 个遗留后代存活：{pids:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// 7 类 `NativeCliKind` 的 Windows Job 路径全覆盖。
///
/// 判据：夹具父进程**正常结束**，并留下一个仍在运行的孙进程。只有真的把子进程放进
/// `KILL_ON_JOB_CLOSE` 容器，孙进程才会在回合结束后由内核终止；无容器的旧路径下它必然
/// 存活（见下方的 off 对照用例）。`taskkill` 的退出码在这个判据里完全不参与。
///
/// 证据口径：**夹具，不是真实 CLI 已验证**。本用例证明的是 7 类适配器共用同一段派生
/// 路径都被容器覆盖，不声称任何真实 CLI 的内存分配、插件或登录态行为已跑过。
#[cfg(windows)]
#[tokio::test]
async fn every_native_kind_holds_its_spawn_in_a_job_and_reaps_leftover_descendants() {
    let scratch = Scratch::new();
    let node = node().expect("Node is required for the process tree fixture");
    let script = scratch.0.join("driver job tree.cjs");
    fs::write(&script, include_bytes!("fixtures/driver-job-tree.cjs")).expect("写入 Job 夹具");
    let cwd = scratch.dir("job tree project");
    for (kind, label) in [
        (NativeCliKind::Codex, "codex"),
        (NativeCliKind::Pi, "pi"),
        (NativeCliKind::ClaudeCode, "claude"),
        (NativeCliKind::QwenCode, "qwen"),
        (NativeCliKind::Copilot, "copilot"),
        (NativeCliKind::OpenCode, "opencode"),
        (NativeCliKind::Antigravity, "agy"),
    ] {
        let pid_file = scratch.0.join(format!("pids-{label}"));
        let driver =
            NativeDriver::with_program(kind, node.clone(), [script.as_os_str().to_owned()])
                .expect("配置 Job 夹具")
                .with_env("SOXU_FIXTURE_KIND", Some(label.into()))
                .with_env("SOXU_FIXTURE_PROMPT", Some(PROMPT.into()))
                .with_env(
                    "SOXU_TEST_TREE_PIDS",
                    Some(pid_file.clone().into_os_string()),
                );
        let events = collect(
            driver
                .start(RunRequest::new(RunTarget::QuickChat(cwd.clone()), PROMPT))
                .expect("spawn"),
        )
        .await;
        assert_eq!(
            events.last(),
            Some(&DriverEvent::Finished(Outcome::Succeeded)),
            "{kind:?} 必须正常结束"
        );
        let pids = read_pids(&pid_file);
        assert_eq!(pids.len(), 2, "{kind:?} 夹具必须记录父/孙两个 PID");
        wait_until_all_gone(&node, &script, &[pids[1]], kind).await;
    }
}

/// `SOXU_TREE_JOB=off` 对照：容器被关闭时遗留孙进程必然存活，只拿到 E0/降级原因。
///
/// 该用例必须在**独立测试进程**里跑：`std::env::set_var` 在 edition 2024 下是 `unsafe`，
/// 而工作区 `unsafe_code = "forbid"`。因此用同一个测试可执行文件以环境变量复跑自身，
/// 让 `tree_job_enabled()` 真的去读环境，而不是伪造一个布尔开关。
#[cfg(windows)]
#[test]
fn native_driver_job_off_leaves_leftover_descendants_and_reports_e0() {
    const NAME: &str = "native_driver_job_off_leaves_leftover_descendants_and_reports_e0";
    if std::env::var_os("SOXU_TEST_TREE_JOB_OFF_CHILD").is_none() {
        let exe = std::env::current_exe().expect("定位当前测试可执行文件");
        let status = std::process::Command::new(exe)
            .args(["--exact", NAME, "--nocapture"])
            .env("SOXU_TEST_TREE_JOB_OFF_CHILD", "1")
            .env("SOXU_TREE_JOB", "off")
            .status()
            .expect("启动 Job-off 子进程");
        assert!(status.success(), "Job-off 子用例必须以 0 退出");
        return;
    }
    assert!(
        !soxu_core::process_job::tree_job_enabled(),
        "SOXU_TREE_JOB=off 必须关闭驱动域 Job"
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("Job-off 运行时");
    runtime.block_on(job_off_leaves_descendants());
}

/// off 分支的实体：7 类适配器都不得建立容器，遗留后代必须仍然存活。
#[cfg(windows)]
async fn job_off_leaves_descendants() {
    let scratch = Scratch::new();
    let node = node().expect("Node is required for the process tree fixture");
    let script = scratch.0.join("driver job tree.cjs");
    fs::write(&script, include_bytes!("fixtures/driver-job-tree.cjs")).expect("写入 Job 夹具");
    let cwd = scratch.dir("job off project");
    for (kind, label) in [
        (NativeCliKind::Codex, "codex"),
        (NativeCliKind::Pi, "pi"),
        (NativeCliKind::ClaudeCode, "claude"),
        (NativeCliKind::QwenCode, "qwen"),
        (NativeCliKind::Copilot, "copilot"),
        (NativeCliKind::OpenCode, "opencode"),
        (NativeCliKind::Antigravity, "agy"),
    ] {
        let pid_file = scratch.0.join(format!("off-pids-{label}"));
        let driver =
            NativeDriver::with_program(kind, node.clone(), [script.as_os_str().to_owned()])
                .expect("配置 Job 夹具")
                .with_env("SOXU_FIXTURE_KIND", Some(label.into()))
                .with_env("SOXU_FIXTURE_PROMPT", Some(PROMPT.into()))
                .with_env(
                    "SOXU_TEST_TREE_PIDS",
                    Some(pid_file.clone().into_os_string()),
                );
        let events = collect(
            driver
                .start(RunRequest::new(RunTarget::QuickChat(cwd.clone()), PROMPT))
                .expect("spawn"),
        )
        .await;
        assert_eq!(
            events.last(),
            Some(&DriverEvent::Finished(Outcome::Succeeded)),
            "{kind:?} 必须正常结束"
        );
        let pids = read_pids(&pid_file);
        assert_eq!(pids.len(), 2, "{kind:?} 夹具必须记录父/孙两个 PID");
        // 没有容器：孙进程必须仍然可观测（这正是「不得伪报 E3」的可观测依据）。
        assert_eq!(
            alive_count(&node, &script, &[pids[1]]).await,
            1,
            "{kind:?} 关闭 Job 后遗留后代必须仍存活，否则说明容器并未按开关关闭"
        );
        // 用例自己收尾，避免把 7 个长命进程留给后续用例。
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pids[1].to_string(), "/F"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        wait_until_all_gone(&node, &script, &[pids[1]], kind).await;
    }
}

/// 真实原生 CLI 冒烟：Job 接线不得改变真实 CLI 的回合语义。
///
/// `#[ignore]`：需要本机已安装且已登录的原生 CLI 与网络。缺失的类别逐个打印并跳过，
/// 成功数与安装数分开报告——不把「没装」写成「已验证」。
#[ignore = "需要本机已安装且已登录的原生 CLI 与网络"]
#[cfg(windows)]
#[tokio::test]
async fn real_native_clis_complete_a_turn_inside_the_job() {
    let scratch = Scratch::new();
    let cwd = scratch.dir("real cli smoke");
    let prompt = "Reply with exactly SOXU_JOB_SMOKE_OK. Use no tools.";
    let mut installed = 0;
    let mut succeeded = 0;
    for kind in [
        NativeCliKind::Codex,
        NativeCliKind::Pi,
        NativeCliKind::ClaudeCode,
        NativeCliKind::QwenCode,
        NativeCliKind::Copilot,
        NativeCliKind::OpenCode,
        NativeCliKind::Antigravity,
    ] {
        let driver = match NativeDriver::discover(kind) {
            Ok(driver) => driver,
            Err(error) => {
                eprintln!("{kind:?} 未找到可用原生入口（{error}），跳过");
                continue;
            }
        };
        installed += 1;
        let program = driver.program().to_path_buf();
        let turn = match driver.start(RunRequest::new(RunTarget::QuickChat(cwd.clone()), prompt)) {
            Ok(turn) => turn,
            Err(error) => {
                eprintln!("{kind:?} 无法启动（{error}），跳过：{}", program.display());
                continue;
            }
        };
        let mut turn = turn;
        let mut outcome = None;
        let finished = tokio::time::timeout(Duration::from_secs(120), async {
            while let Some(event) = turn.next_event().await {
                if let DriverEvent::Finished(result) = event {
                    outcome = Some(result);
                }
            }
        })
        .await
        .is_ok();
        if !finished {
            turn.control().cancel();
        }
        match outcome {
            Some(Outcome::Succeeded) => {
                succeeded += 1;
                eprintln!("{kind:?} 在 Job 内完成一个真实回合：{}", program.display());
            }
            other => eprintln!("{kind:?} 未完成（{other:?}）：{}", program.display()),
        }
    }
    eprintln!("真实 CLI 冒烟：安装 {installed} 类，成功 {succeeded} 类");
    assert!(
        installed < 2 || succeeded >= 2,
        "至少 2 类真实 CLI 可用时，必须至少有 2 类在 Job 内完成回合（安装 {installed}，成功 {succeeded}）"
    );
}

/// 取消 / 停止路径：回合进行中被取消时，7 类适配器的遗留后代必须不再可观测。
///
/// 本用例覆盖的是 **`TurnControl::cancel()` → 终止** 路径；上一条用例覆盖的是
/// 「回合正常结束 → 容器句柄释放」路径。两者不可互相替代。
///
/// 证据边界（必须如实读）：测试能观测到的只有「后代 PID 不再可观测」。
/// `ProcessTreeReaper::terminate` 产出的报告（Job `active_processes`、快照复核结论、
/// `degraded_reason`）目前只写进 `tracing::debug!`，`soxu-drivers` 未把它暴露给调用方，
/// 本用例也不注入 tracing 订阅器（那需要新增 dev-dependency）。因此这里**不**声称
/// 「Job 计数为 0 且快照 `AllGone`」这一完整 E3 证据；它只作为实现内部结论由
/// 结构化日志承载，需要时由 daemon 侧日志核对。
#[cfg(windows)]
#[tokio::test]
async fn cancel_reaps_leftover_descendants_for_every_native_kind() {
    let scratch = Scratch::new();
    let node = node().expect("Node is required for the process tree fixture");
    let script = scratch.0.join("driver job tree.cjs");
    fs::write(&script, include_bytes!("fixtures/driver-job-tree.cjs")).expect("写入 Job 夹具");
    let cwd = scratch.dir("job cancel project");
    for (kind, label) in [
        (NativeCliKind::Codex, "codex"),
        (NativeCliKind::Pi, "pi"),
        (NativeCliKind::ClaudeCode, "claude"),
        (NativeCliKind::QwenCode, "qwen"),
        (NativeCliKind::Copilot, "copilot"),
        (NativeCliKind::OpenCode, "opencode"),
        (NativeCliKind::Antigravity, "agy"),
    ] {
        let pid_file = scratch.0.join(format!("cancel-pids-{label}"));
        let driver =
            NativeDriver::with_program(kind, node.clone(), [script.as_os_str().to_owned()])
                .expect("配置 Job 夹具")
                .with_env("SOXU_FIXTURE_KIND", Some(label.into()))
                .with_env("SOXU_FIXTURE_PROMPT", Some(PROMPT.into()))
                // `hold`：回合发起后不收尾，只能靠取消结束——否则测到的就是「正常结束」路径。
                .with_env("SOXU_FIXTURE_MODE", Some("hold".into()))
                .with_env(
                    "SOXU_TEST_TREE_PIDS",
                    Some(pid_file.clone().into_os_string()),
                );
        let mut turn = driver
            .start(RunRequest::new(RunTarget::QuickChat(cwd.clone()), PROMPT))
            .expect("spawn");
        let pids = wait_for_pids(&pid_file, kind).await;
        assert_eq!(pids.len(), 2, "{kind:?} 夹具必须记录父/孙两个 PID");
        assert_eq!(
            alive_count(&node, &script, &pids).await,
            2,
            "{kind:?} 取消前父子进程都必须在运行"
        );
        turn.control().cancel();
        let outcome = wait_for_finish(&mut turn, kind).await;
        assert_eq!(
            outcome,
            Outcome::Cancelled,
            "{kind:?} 取消后本轮必须是 Cancelled"
        );
        wait_until_all_gone(&node, &script, &[pids[1]], kind).await;
    }
}

/// 有界等待夹具写出两个 PID。
#[cfg(windows)]
async fn wait_for_pids(pid_file: &Path, kind: NativeCliKind) -> Vec<u32> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(text) = fs::read_to_string(pid_file) {
            let pids: Vec<u32> = text
                .split_whitespace()
                .filter_map(|pid| pid.parse().ok())
                .collect();
            if pids.len() == 2 {
                return pids;
            }
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{kind:?} 夹具未在 20s 内派生长命后代"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// 有界等待本轮终态。
#[cfg(windows)]
async fn wait_for_finish(turn: &mut RunningTurn, kind: NativeCliKind) -> Outcome {
    let bounded = tokio::time::timeout(Duration::from_secs(30), async {
        while let Some(event) = turn.next_event().await {
            if let DriverEvent::Finished(outcome) = event {
                return Some(outcome);
            }
        }
        None
    })
    .await;
    match bounded {
        Ok(Some(outcome)) => outcome,
        Ok(None) => panic!("{kind:?} 取消后事件流结束但没有终态"),
        Err(_) => panic!("{kind:?} 取消后 30s 内没有终态"),
    }
}

#[cfg(windows)]
#[test]
fn static_scoop_resolution_preserves_argv_and_rejects_invalid_shims() {
    use soxu_drivers::{resolve_executable, resolve_executable_in_path};
    let scratch = Scratch::new();
    let bin = scratch.dir("shims");
    let installed = scratch.dir("installed with spaces").join("actual.exe");
    fs::write(&installed, b"fixture").expect("真实目标夹具");
    let wrapper = bin.join("codex.exe");
    fs::write(&wrapper, b"not executed").expect("shim 夹具");
    let path = std::env::join_paths([&bin]).expect("构造 PATH");
    for target in [
        format!("\"{}\"", installed.display()),
        installed.display().to_string(),
        "../installed with spaces/actual.exe".to_owned(),
    ] {
        fs::write(
            wrapper.with_extension("shim"),
            format!("path = {target}\r\nargs = --flag \"two words\"\r\n"),
        )
        .expect("写入 shim");
        let result = resolve_executable_in_path("codex", Some(&path)).expect("解析 Scoop");
        assert_eq!(
            result.program(),
            installed.canonicalize().expect("规范化目标")
        );
        assert_eq!(
            result.prefix(),
            [OsString::from("--flag"), OsString::from("two words")]
        );
        assert_eq!(
            resolve_executable(&wrapper).expect("显式 EXE 同样解包"),
            result
        );
    }
    for invalid in [
        "path = missing.exe",
        "path = unknown.cmd",
        "path = codex.exe",
        "path = %PATH%/actual.exe",
        "path = actual.exe\npath = other.exe",
    ] {
        fs::write(wrapper.with_extension("shim"), invalid).expect("错误 shim");
        assert!(matches!(
            resolve_executable(&wrapper),
            Err(DriverError::ScriptShim | DriverError::BinaryNotFound)
        ));
    }
}

#[cfg(windows)]
#[test]
fn static_resolution_rejects_shell_names_in_direct_and_wrapped_entries() {
    use soxu_drivers::{resolve_executable, resolve_executable_in_path};

    let scratch = Scratch::new();
    let bin = scratch.dir("bin");
    let path = std::env::join_paths([&bin]).expect("构造 PATH");
    let outer = bin.join("outer.exe");
    let inner = bin.join("inner.exe");
    for wrapper in [&outer, &inner] {
        fs::write(wrapper, b"fixture").expect("创建 shim 文件夹具");
    }
    fs::write(outer.with_extension("shim"), "path = inner.exe").expect("外层 shim");

    for name in [
        "tool.exe",
        "CMD.EXE",
        "powershell.exe",
        "pwsh.exe",
        "wscript.exe",
        "cscript.exe",
        "MSHTA.EXE",
        "rundll32.exe",
        "regsvr32.exe",
        "bash.exe",
        "sh.exe",
    ] {
        let target = bin.join(name);
        fs::write(&target, b"fixture").expect("创建同形目标夹具");
        fs::write(inner.with_extension("shim"), format!("path = {name}")).expect("内层 shim");
        fs::write(bin.join("wrapped.cmd"), format!(r#""%~dp0{name}" %*"#))
            .expect("合法尾参的 CMD 包装器");

        for (entry, result) in [
            ("EXE", resolve_executable(&target)),
            ("shim", resolve_executable(&outer)),
            ("CMD", resolve_executable_in_path("wrapped", Some(&path))),
        ] {
            if name == "tool.exe" {
                let resolved = result.expect("同形原生入口应放行");
                assert_eq!(resolved.program(), target.canonicalize().expect("目标"));
                assert!(resolved.prefix().is_empty());
            } else {
                assert!(
                    matches!(result, Err(DriverError::ScriptShim)),
                    "{entry}: {name}"
                );
            }
        }
    }
}

#[cfg(windows)]
#[test]
fn static_cmd_resolution_supports_npm_pnpm_and_exe_without_running_batch() {
    use soxu_drivers::resolve_executable_in_path;
    let scratch = Scratch::new();
    let bin = scratch.dir("bin");
    let node = scratch.dir("node");
    let actual = node.join("node.exe");
    fs::write(&actual, b"fixture").expect("Node 夹具");
    let shims = scratch.dir("node-shim");
    fs::write(shims.join("node.exe"), b"shim").expect("Node shim");
    fs::write(
        shims.join("node.shim"),
        format!("path = \"{}\"", actual.display()),
    )
    .expect("静态 Node 目标");
    let path = std::env::join_paths([&bin, &shims]).expect("构造 PATH");
    for (name, body, entry) in [
        (
            "pi",
            r#"@echo off
node "%~dp0entry with space.js" %*"#,
            "entry with space.js",
        ),
        (
            "copilot",
            r#"@SETLOCAL
@IF EXIST "%~dp0\node.exe" (
  "%~dp0\node.exe" "%~dp0\entry.mjs" %*
) ELSE (
  node %~dp0\entry.mjs %*
)"#,
            "entry.mjs",
        ),
        (
            "qwen",
            r#"@ECHO off
GOTO start
:find_dp0
SET dp0=%~dp0
EXIT /b
:start
SETLOCAL
CALL :find_dp0
IF EXIST "%dp0%\node.exe" (
  SET "_prog=%dp0%\node.exe"
) ELSE (
  SET "_prog=node"
  SET PATHEXT=%PATHEXT:;.JS;=;%
)
endLocal & goto #_undefined_# 2>NUL || title %COMSPEC% & "%_prog%" "%dp0%\entry.cjs" %*"#,
            "entry.cjs",
        ),
    ] {
        fs::write(bin.join(entry), b"fixture").expect("JS 入口");
        fs::write(bin.join(format!("{name}.cmd")), body).expect("CMD 包装器");
        let resolved = resolve_executable_in_path(name, Some(&path)).expect("静态解析 CMD");
        assert_eq!(
            resolved.program(),
            actual.canonicalize().expect("真实 Node")
        );
        assert_eq!(
            resolved.prefix(),
            [bin.join(entry)
                .canonicalize()
                .expect("静态 JS 目标")
                .into_os_string()]
        );
    }
    fs::write(bin.join("real.exe"), b"fixture").expect("原生目标");
    fs::write(
        bin.join("agy.cmd"),
        r#"@echo off
"%~dp0real.exe" %*"#,
    )
    .expect("EXE 包装器");
    let resolved = resolve_executable_in_path("agy", Some(&path)).expect("EXE 解包");
    assert_eq!(
        resolved.program(),
        bin.join("real.exe").canonicalize().expect("真实目标")
    );
    assert!(resolved.prefix().is_empty());
    for invalid in [
        r#"node "%~dp0missing.js" %*"#,
        r#"node "%~dp0real.exe" %*"#,
        r#"node "%~dp0entry.cjs" %* & echo unexpected"#,
        r#"echo "%~dp0entry.cjs""#,
    ] {
        fs::write(bin.join("pi.cmd"), invalid).expect("无效包装器");
        assert!(matches!(
            resolve_executable_in_path("pi", Some(&path)),
            Err(DriverError::ScriptShim | DriverError::BinaryNotFound)
        ));
    }
    fs::write(bin.join("pi.cmd"), r#"node "%~dp0entry.cjs" %*"#).expect("本地 Node 包装器");
    fs::write(bin.join("node.exe"), b"local").expect("同目录 Node");
    let local = resolve_executable_in_path("pi", Some(&path)).expect("本地 Node 优先");
    assert_eq!(
        local.program(),
        bin.join("node.exe").canonicalize().expect("同目录 Node")
    );
}

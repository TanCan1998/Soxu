//! 本地守护进程自启：仅由连接 worker 在 TCP 拒绝连接后调用。

use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use soxu_protocol::DaemonFeature;

use super::DaemonEndpoint;
use crate::i18n::{LocalizedSource, MsgKey};

const BIN_ENV: &str = "SOXU_DAEMON_BIN";
const FEATURES_ENV: &str = "SOXU_DAEMON_FEATURES";
const DISABLE_ENV: &str = "SOXU_NO_AUTOSTART_DAEMON";
const BIN_NAME: &str = if cfg!(windows) {
    "soxu-daemon.exe"
} else {
    "soxu-daemon"
};
const STARTUP_RETRIES: u8 = 10;
const STARTUP_DELAY: Duration = Duration::from_millis(200);

fn allowed(
    desktop: bool,
    testing: bool,
    preview: bool,
    endpoint: &DaemonEndpoint,
    disabled: Option<&OsStr>,
) -> bool {
    desktop && !testing && !preview && endpoint.is_loopback() && disabled.is_none()
}

/// 注入候选路径而非全局环境，测试不污染其他进程或并行测试。
fn locate(
    explicit: Option<&Path>,
    desktop_exe: Option<&Path>,
    path: Option<&OsStr>,
) -> Result<PathBuf, LocalizedSource> {
    let valid = |path: &Path| path.is_absolute() && path.is_file();
    if let Some(explicit) = explicit.filter(|path| valid(path)) {
        return Ok(explicit.to_path_buf());
    }
    if let Some(sibling) = desktop_exe
        .and_then(Path::parent)
        .map(|dir| dir.join(BIN_NAME))
        .filter(|path| valid(path))
    {
        return Ok(sibling);
    }
    if let Some(binary) = path
        .into_iter()
        .flat_map(std::env::split_paths)
        .map(|dir| dir.join(BIN_NAME))
        .find(|path| valid(path))
    {
        return Ok(binary);
    }
    Err(LocalizedSource::new(
        MsgKey::DaemonAutostartMissing.as_str(),
    ))
}

fn default_features() -> OsString {
    DaemonFeature::ALL
        .into_iter()
        .map(DaemonFeature::token)
        .collect::<Vec<_>>()
        .join(",")
        .into()
}

/// `Some` 表示用户明确配置，留给子进程原样继承（包括空值）。
fn configure_features(command: &mut Command, explicit: Option<OsString>) {
    if explicit.is_none() {
        command.env(FEATURES_ENV, default_features());
    }
}

fn log_file() -> Option<File> {
    let dir = std::env::var_os("SOXU_DATA_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(crate::preferences::offline_data_dir)?;
    std::fs::create_dir_all(&dir).ok()?;
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("daemon-autostart.log"))
        .ok()
}

fn launch(endpoint: &DaemonEndpoint) -> Result<Child, LocalizedSource> {
    let explicit = std::env::var_os(BIN_ENV).map(PathBuf::from);
    let exe = std::env::current_exe().ok();
    let path = std::env::var_os("PATH");
    let binary = locate(explicit.as_deref(), exe.as_deref(), path.as_deref())?;
    let mut command = Command::new(binary);
    command
        .arg("--listen")
        .arg(endpoint.addr())
        .stdin(Stdio::null());
    configure_features(&mut command, std::env::var_os(FEATURES_ENV));
    if let Some(log) = log_file() {
        command.stdout(log.try_clone().map_or_else(|_| Stdio::null(), Stdio::from));
        command.stderr(Stdio::from(log));
    } else {
        command.stdout(Stdio::null()).stderr(Stdio::null());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.spawn().map_err(|error| {
        LocalizedSource::new(MsgKey::DaemonAutostartSpawnFailed.as_str())
            .with_raw("error", error.to_string())
    })
}

/// 每个断连周期至多派生一次；保留子进程句柄以避免显式重试时重复派生仍在启动的进程。
pub(super) struct Autostart {
    enabled: bool,
    attempted: bool,
    child: Option<Child>,
    remaining: u8,
    short_attempts: u32,
    notice: Option<LocalizedSource>,
}

impl Autostart {
    pub(super) fn new(desktop: bool, endpoint: &DaemonEndpoint) -> Self {
        Self {
            enabled: allowed(
                desktop,
                cfg!(test),
                false,
                endpoint,
                std::env::var_os(DISABLE_ENV).as_deref(),
            ),
            attempted: false,
            child: None,
            remaining: 0,
            short_attempts: 0,
            notice: None,
        }
    }

    /// 仅在真实握手成功或用户显式要求重连时重置断连周期。
    pub(super) fn reset(&mut self) {
        self.attempted = false;
        self.remaining = 0;
        self.short_attempts = 0;
        self.notice = None;
    }

    /// TCP 拒绝连接才尝试启动；不处理鉴权、协议拒绝或超时，避免抢占已有监听者。
    pub(super) fn on_refused(&mut self, endpoint: &DaemonEndpoint) {
        self.on_refused_with(|| launch(endpoint));
    }

    fn on_refused_with(&mut self, launch: impl FnOnce() -> Result<Child, LocalizedSource>) {
        if !self.enabled {
            return;
        }
        if let Some(child) = &mut self.child {
            match child.try_wait() {
                Ok(None) => {
                    if !self.attempted {
                        self.attempted = true;
                        self.remaining = STARTUP_RETRIES;
                        self.notice = Some(LocalizedSource::new(
                            MsgKey::DaemonAutostartWaiting.as_str(),
                        ));
                    }
                    return;
                }
                Ok(Some(_)) => {
                    self.child = None;
                    self.remaining = 0;
                    self.notice =
                        Some(LocalizedSource::new(MsgKey::DaemonAutostartExited.as_str()));
                }
                Err(error) => {
                    self.remaining = 0;
                    self.notice = Some(
                        LocalizedSource::new(MsgKey::DaemonAutostartSpawnFailed.as_str())
                            .with_raw("error", error.to_string()),
                    );
                    return;
                }
            }
        }
        if self.attempted {
            return;
        }
        self.attempted = true;
        match launch() {
            Ok(child) => {
                self.child = Some(child);
                self.remaining = STARTUP_RETRIES;
                self.notice = Some(LocalizedSource::new(
                    MsgKey::DaemonAutostartWaiting.as_str(),
                ));
            }
            Err(reason) => self.notice = Some(reason),
        }
    }

    pub(super) fn notice(&self) -> Option<LocalizedSource> {
        // 短启动窗口耗尽后回到真实连接错误，而不是永久显示「正在启动」。
        self.notice
            .as_ref()
            .filter(|source| {
                self.remaining > 0 || source.key != MsgKey::DaemonAutostartWaiting.as_str()
            })
            .cloned()
    }

    pub(super) fn short_attempts(&self) -> u32 {
        self.short_attempts
    }

    pub(super) fn retry_delay(&mut self) -> Option<Duration> {
        if self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        self.short_attempts += 1;
        Some(STARTUP_DELAY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_rejects_tests_preview_remote_and_any_disable_value() {
        let local = DaemonEndpoint::local();
        let ipv6 = DaemonEndpoint::parse("[::1]:7698").expect("IPv6");
        let remote = DaemonEndpoint::parse("192.0.2.1:7698").expect("远端地址");
        assert!(allowed(true, false, false, &local, None));
        assert!(allowed(true, false, false, &ipv6, None));
        assert!(!allowed(false, false, false, &local, None));
        assert!(!allowed(true, true, false, &local, None));
        assert!(!allowed(true, false, true, &local, None));
        assert!(!allowed(true, false, false, &remote, None));
        for token in ["1", "true", " YES ", "on", "", " ", "0", "arbitrary"] {
            assert!(!allowed(
                true,
                false,
                false,
                &local,
                Some(OsStr::new(token))
            ));
        }
        assert!(!Autostart::new(true, &local).enabled);
    }

    #[test]
    fn binary_priority_and_localized_missing_error() {
        let root = tempfile::tempdir().expect("隔离目录");
        let sibling_dir = root.path().join("sibling");
        let path_dir = root.path().join("path");
        std::fs::create_dir(&sibling_dir).expect("同目录");
        std::fs::create_dir(&path_dir).expect("PATH 目录");
        let explicit = root.path().join("custom-daemon");
        let exe = sibling_dir.join("soxu-desktop");
        let sibling = sibling_dir.join(BIN_NAME);
        let path_bin = path_dir.join(BIN_NAME);
        let path = std::env::join_paths([&path_dir]).expect("夹具 PATH");
        let err = locate(Some(&explicit), Some(&exe), Some(&path)).expect_err("缺少二进制");
        assert_eq!(err.key, MsgKey::DaemonAutostartMissing.as_str());
        assert!(err.render().contains("soxu-daemon"));
        File::create(&path_bin).expect("PATH 夹具");
        assert_eq!(
            locate(Some(Path::new("relative")), Some(&exe), Some(&path)),
            Ok(path_bin)
        );
        File::create(&sibling).expect("同目录夹具");
        assert_eq!(
            locate(Some(&explicit), Some(&exe), Some(&path)),
            Ok(sibling)
        );
        File::create(&explicit).expect("显式路径夹具");
        assert_eq!(
            locate(Some(&explicit), Some(&exe), Some(&path)),
            Ok(explicit)
        );
    }

    #[test]
    fn missing_binary_attempt_is_stable_until_explicit_reset() {
        let mut state = Autostart::new(false, &DaemonEndpoint::local());
        state.enabled = true;
        let mut attempts = 0;
        let mut fail = || {
            attempts += 1;
            Err(locate(None, None, None).expect_err("夹具无二进制"))
        };
        state.on_refused_with(&mut fail);
        state.on_refused_with(&mut fail);
        assert_eq!(
            state.notice().expect("缺文件原因").key,
            MsgKey::DaemonAutostartMissing.as_str()
        );
        assert_eq!(state.retry_delay(), None);
        state.reset();
        state.on_refused_with(fail);
        assert_eq!(attempts, 2);
    }

    #[test]
    fn default_features_are_complete_and_explicit_value_is_preserved() {
        let expected = "managed_scripts,schedules,heartbeats,controlled_pty,workspace_diff,workspace_file_tree,workspace_registry,environment_diagnostics,native_history_listing";
        let mut command = Command::new(BIN_NAME);
        configure_features(&mut command, None);
        assert_eq!(command.get_envs().collect::<Vec<_>>(), [(OsStr::new(FEATURES_ENV), Some(OsStr::new(expected)))]);
        for value in ["", "  ", " schedules "] {
            let mut command = Command::new(BIN_NAME);
            configure_features(&mut command, Some(value.into()));
            assert!(command.get_envs().next().is_none(), "显式值必须原样继承：{value:?}");
        }
    }
}

//! 分别启动测试子进程，验证生产壳层构造器真正读取了上次落盘的主题。
use gpui::{TestAppContext, px, size};
use soxu_desktop::{
    preview::PreviewTimeline,
    shell::WorkbenchShell,
    ui::{WorkbenchAction, views::WorkbenchHost},
};
use soxu_ui::ThemeMode;
use std::{path::Path, process::Command};

#[gpui::test]
fn child_window(cx: &mut TestAppContext) {
    let Ok(stage) = std::env::var("SOXU_TEST_PREF_STAGE") else {
        return;
    };
    cx.update(|app| {
        soxu_ui::init(app);
        if stage != "empty" {
            app.set_global(PreviewTimeline(Default::default()));
        }
    });
    let handle = cx.open_window(size(px(800.), px(480.)), WorkbenchShell::new);
    handle
        .update(cx, |shell, win, cx| {
            if stage == "read" {
                assert_eq!(shell.workbench_state().theme, ThemeMode::Light);
                return;
            }
            let mode = if stage == "first" {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            };
            shell.dispatch_workbench(WorkbenchAction::SetTheme(mode), win, cx);
            assert_eq!(shell.workbench_state().theme, mode);
            if stage == "blocked" {
                let toast = shell.workbench_state().toasts.latest().expect("写失败原因");
                assert_eq!(toast.level, soxu_desktop::ui::state::ToastLevel::Danger);
                let message = format!("{} {:?}", toast.title, toast.detail);
                assert!(message.contains("AlreadyExists") || message.contains("NotADirectory"));
                assert!(!message.contains("private-path-marker"));
            }
        })
        .expect("工作台");
}

#[test]
fn isolated_preferences_across_processes() {
    let dir = std::env::temp_dir().join(format!(
        "soxu-g1a-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    std::fs::create_dir(&dir).expect("独立目录");
    let profile = dir.join("mock-profile");
    let root = dir.join("explicit");
    let run = |stage: &str, explicit: Option<&Path>, local: &Path| {
        let mut cmd = Command::new(std::env::current_exe().expect("测试程序"));
        cmd.args(["--exact", "child_window", "--nocapture"])
            .env("SOXU_TEST_PREF_STAGE", stage)
            .env_remove("SOXU_PREVIEW_APPDATA")
            .env("LOCALAPPDATA", local)
            .env("TEMP", &dir)
            .env("TMP", &dir)
            .env("HOME", &profile)
            .env("XDG_DATA_HOME", local)
            .env("SOXU_DAEMON_ADDR", "invalid");
        if let Some(path) = explicit {
            cmd.env("SOXU_PREVIEW_APPDATA", path);
        }
        let result = cmd.output().expect("子进程");
        assert!(
            result.status.success(),
            "{stage}: {} {}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed"));
    };
    let persisted = |base: &Path| -> soxu_protocol::ThemeMode {
        let bytes = std::fs::read(base.join("Soxu/preferences.json")).expect("偏好文件必须存在");
        serde_json::from_slice::<soxu_protocol::SoxuPreferences>(&bytes)
            .expect("完整偏好")
            .theme_mode
    };
    run("first", Some(&root), &profile);
    assert_eq!(persisted(&root), soxu_protocol::ThemeMode::Dark);
    run("overwrite", Some(&root), &profile);
    run("read", Some(&root), &profile);
    run("memory", None, &profile);
    assert!(!profile.join("Soxu/preferences.json").exists());
    let blocked = dir.join("private-path-marker");
    std::fs::write(&blocked, b"occupied").expect("真实不可写父路径");
    run("blocked", Some(&blocked), &profile);
    if cfg!(windows) {
        let legacy = dir.join("soxu-preview-r5/appdata");
        run("first", None, &legacy);
        assert_eq!(persisted(&legacy), soxu_protocol::ThemeMode::Dark);
        run("empty", None, &legacy);
        assert_eq!(persisted(&legacy), soxu_protocol::ThemeMode::Light);
    }
    std::fs::remove_dir_all(dir).expect("只回收本用例夹具");
}

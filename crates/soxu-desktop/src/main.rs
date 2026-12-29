//! Soxu GPUI 桌面工作台入口（M4-W2B 壳层底座）。
//!
//! 职责边界（任务书 Soxu#124）：
//! - 挂载 GPUI App 与主窗口：标题/尺寸/最小尺寸按 `design-system/soxu/MASTER.md`；
//! - 发布全局主题状态（`ThemeState`），支持明暗切换与跟随系统；
//! - 进程退出码与日志行为保持 `soxu doctor` 等现有用例不受影响。
//!
//! 业务视图（对话流、输入舱、审阅栏等）在 M5 落地；本阶段窗口内容为
//! [`soxu_desktop::shell::WorkbenchShell`] 四栏自适应骨架 + 占位面板。

use soxu_desktop::i18n::wave_f1_text as copy;

use std::{ffi::OsStr, path::PathBuf};

use gpui::{
    App, Bounds, Context, TitlebarOptions, Window, WindowBounds, WindowOptions, point, prelude::*,
    px, size,
};
use soxu_protocol::PROTOCOL_VERSION;

use soxu_desktop::layout::compute_default_window_bounds;
use soxu_desktop::preferences;
use soxu_desktop::preview::{PreviewTimeline, load_fixture, parse_preview_fixture_args};
use soxu_desktop::shell::WorkbenchShell;
use soxu_ui::{SoxuAssets, frame_probe, window_background_appearance};

/// 主窗口默认逻辑尺寸（宽 × 高，px）。
///
/// M4 阶段按四栏工作台的最小舒适形态取值；待 M5 视图落地后再按
/// `pages/01-desktop-workbench.md` 的持久化窗口布局需求校准。
const DEFAULT_WINDOW_WIDTH: f32 = 1120.0;
const DEFAULT_WINDOW_HEIGHT: f32 = 720.0;

/// 主窗口最小逻辑尺寸：低于 400px 宽将触发超紧凑断点（`layout.breakpointUltraCompact`），
/// 允许压到 `ultra_compact` 可用下限；高度保底避免状态栏与输入舱重叠。
const MIN_WINDOW_WIDTH: f32 = 360.0;
const MIN_WINDOW_HEIGHT: f32 = 480.0;

/// 主窗口标题：`Soxu` 为专有品牌名，不作翻译且不加任何状态徽标（MASTER 品牌纪律）。
const WINDOW_TITLE: &str = "Soxu";

fn main() {
    let fixture_path = match parse_preview_fixture_args(std::env::args_os().skip(1)) {
        Ok(path) => path,
        Err(error) => {
            eprintln!("soxu-desktop: {error}");
            std::process::exit(2);
        }
    };
    let preview = match fixture_path.map(|path| load_fixture(&path).map(PreviewTimeline)) {
        Some(Ok(preview)) => Some(preview),
        Some(Err(error)) => {
            eprintln!("soxu-desktop: {error}");
            std::process::exit(2);
        }
        None => None,
    };
    run(preview);
}

fn frame_log_destination(value: Option<&OsStr>) -> Option<frame_probe::Destination> {
    let value = value?;
    if let Some(flag) = value.to_str().map(str::trim) {
        if flag.is_empty()
            || ["0", "off", "false", "no"]
                .iter()
                .any(|disabled| flag.eq_ignore_ascii_case(disabled))
        {
            return None;
        }
        if ["1", "on", "true", "yes"]
            .iter()
            .any(|enabled| flag.eq_ignore_ascii_case(enabled))
        {
            return Some(frame_probe::Destination::Stderr);
        }
    }
    // 路径不是开关：保留原始 OS 字符串（包括非 UTF-8 以及首尾空格）。
    Some(frame_probe::Destination::File(PathBuf::from(value)))
}

fn run(preview: Option<PreviewTimeline>) {
    // 日志行为与 CLI 侧一致：env-filter 由 `SOXU_LOG`/RUST_LOG 控制，缺省 info。
    // 初始化失败不 panic——桌面壳层的日志缺失不应破坏 doctor 等用例的退出码语义。
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .try_init();

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        protocol = PROTOCOL_VERSION,
        message = copy::shell::STARTUP.text()
    );

    let frame_log = frame_log_destination(std::env::var_os("SOXU_FRAME_LOG").as_deref());
    // 启动前加载离线偏好：无偏好文件时回落默认（表面材质 Mica Alt），
    // 让窗口首帧即带上正确的 DWM 背景外观与主题色板，避免先纯黑再切材质的闪烁。
    let preview_mode = preview.is_some();
    let data_dir = preferences::startup_data_dir(preview_mode);
    let startup_preferences = preferences::load_startup_preferences(data_dir);
    let background_appearance = window_background_appearance(preferences::ui_material(
        startup_preferences.surface_material,
    ));
    gpui_platform::application()
        .with_assets(SoxuAssets)
        .run(move |cx: &mut App| {
            soxu_ui::init(cx);
            cx.set_global(preferences::startup_theme(
                &startup_preferences,
                cx.window_appearance(),
            ));
            frame_probe::init(frame_log);
            soxu_desktop::composer::init_autocomplete_keys(cx);
            if let Some(preview) = preview.clone() {
                cx.set_global(preview);
            }
            // 窗口边界（Issue #316 D6）：按当前活动显示器的可见区（扣除任务栏/坞）
            // 以 90% / 88% 为偏好尺寸并居中钳制；无显示器信息时退回居中默认值。
            let bounds = match cx.primary_display() {
                Some(display) => compute_default_window_bounds(
                    display.visible_bounds(),
                    DEFAULT_WINDOW_WIDTH,
                    DEFAULT_WINDOW_HEIGHT,
                    MIN_WINDOW_WIDTH,
                    MIN_WINDOW_HEIGHT,
                ),
                None => Bounds::centered(
                    None,
                    size(px(DEFAULT_WINDOW_WIDTH), px(DEFAULT_WINDOW_HEIGHT)),
                    cx,
                ),
            };
            let window_create_failed = copy::shell::WINDOW_CREATE_FAILED.text();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some(WINDOW_TITLE.into()),
                        // Windows 上透明标题栏以延续自绘 48px Titlebar（MASTER sizing.titlebarHeight）。
                        appears_transparent: cfg!(any(target_os = "windows", target_os = "macos")),
                        traffic_light_position: cfg!(target_os = "macos")
                            .then(|| point(px(16.0), px(17.0))),
                    }),
                    window_min_size: Some(size(px(MIN_WINDOW_WIDTH), px(MIN_WINDOW_HEIGHT))),
                    window_background: background_appearance,
                    ..Default::default()
                },
                |window: &mut Window, cx: &mut App| {
                    window.set_rem_size(px(soxu_ui::theme::tokens::typography::FONT_UI_SIZE_PX));
                    window
                        .observe_window_appearance(|window, cx| {
                            cx.update_global::<soxu_ui::ThemeState, _>(|state, _| {
                                state.set_system_appearance(window.appearance());
                            });
                        })
                        .detach();
                    cx.new(|cx: &mut Context<WorkbenchShell>| WorkbenchShell::new(window, cx))
                },
            )
            .expect(window_create_failed);

            cx.activate(true);
        });
}

/// 供 `FocusLayer` 枚举与窗口几何常量的编译期完整性检查。
///
/// 常量断言只接受字面量消息，因此守卫本身无文案；对应解释见集中词典
/// [`copy::shell::FOCUS_STACK_GUARD`] 与 [`copy::shell::NARROW_VIEWPORT_GUARD`]。
const _: () = {
    assert!(soxu_desktop::focus::FocusLayer::COUNT == 7);
    // 窗口几何常量与设计令牌断点的一致性（编译期守卫）：
    // 最小宽必须落入 `ultra_compact` 断点以下且不低于规范最窄 320px 视口；
    // 默认宽必须达到 `wide` 断点以呈现四栏；高度必须容纳 Titlebar + Statusbar。
    assert!(MIN_WINDOW_WIDTH < soxu_desktop::tokens::layout::BREAKPOINT_ULTRA_COMPACT_PX);
    assert!(MIN_WINDOW_WIDTH >= 320.0);
    assert!(DEFAULT_WINDOW_WIDTH >= soxu_desktop::tokens::layout::BREAKPOINT_WIDE_PX);
    assert!(
        DEFAULT_WINDOW_HEIGHT
            > soxu_desktop::tokens::sizing::TITLEBAR_HEIGHT_PX
                + soxu_desktop::tokens::sizing::STATUSBAR_HEIGHT_PX
    );
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_log_is_off_unless_explicitly_requested() {
        assert_eq!(frame_log_destination(None), None);
        for flag in ["", " \t", "0", "OFF", " False ", "no"] {
            assert_eq!(frame_log_destination(Some(OsStr::new(flag))), None);
        }
    }

    #[test]
    fn frame_log_accepts_stderr_flags_or_preserves_the_path() {
        for flag in ["1", "On", " true ", "YES"] {
            assert_eq!(
                frame_log_destination(Some(OsStr::new(flag))),
                Some(frame_probe::Destination::Stderr)
            );
        }
        let path = OsStr::new("采样目录/另一份帧记录.tsv");
        assert_eq!(
            frame_log_destination(Some(path)),
            Some(frame_probe::Destination::File(PathBuf::from(path)))
        );
    }
}

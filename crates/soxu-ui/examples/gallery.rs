//! Soxu 组件库的原生交互示例。运行 `cargo run -p soxu-ui --example gallery`。

use std::{ffi::OsStr, path::PathBuf};

use gpui::{
    App, AppContext as _, BorrowAppContext as _, Bounds, Context, Div, Entity,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement as _, Styled as _, Subscription, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, point, prelude::FluentBuilder as _, size,
};
use soxu_ui::{
    Icon, Palette, SoxuAssets, ThemeMode, ThemeState,
    components::{Card, IconButton, Segmented, Switch},
    frame_probe, px,
    scrollbar::ScrollArea,
    sp,
    theme::{
        state,
        tokens::{spacing, typography},
    },
};

#[path = "gallery/advanced.rs"]
mod advanced;
#[path = "gallery/basics.rs"]
mod basics;
#[path = "gallery/forms.rs"]
mod forms;
#[cfg(test)]
#[path = "gallery/tests.rs"]
mod tests;
#[path = "gallery/wave_a2.rs"]
mod wave_a2;

const NARROW_WIDTH: f32 = 320.0;
const REGULAR_WIDTH: f32 = 840.0;
/// 过滤分段文案；数量是唯一真相源，示例测试用它换算点击落点。
pub const GALLERY_GROUPS: [&str; GALLERY_GROUP_COUNT] = [
    "全部",
    "按钮与指示器",
    "表单与输入",
    "布局与高级",
    "图标与 Markdown",
];
/// 过滤分段数（示例测试与工具栏共用，避免硬编码漂移）。
pub const GALLERY_GROUP_COUNT: usize = 5;
const LONG_LABEL: &str = "这是用于检验窄宽下截断的超长中文示例，包含 ASCII 与 mixedCase123";

fn main() {
    let probe = frame_destination(std::env::var_os("SOXU_FRAME_LOG").as_deref());
    let probe_enabled = probe.is_some();
    gpui_platform::application()
        .with_assets(SoxuAssets)
        .run(move |cx| {
            cx.set_quit_mode(gpui::QuitMode::LastWindowClosed);
            soxu_ui::init(cx);
            frame_probe::init(probe);
            let bounds = Bounds::centered(None, size(px(960.0), px(760.0)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(NARROW_WIDTH), px(400.0))),
                titlebar: Some(TitlebarOptions {
                    title: Some("Soxu · 组件 Gallery".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            match cx.open_window(options, |window, cx| {
                window
                    .observe_window_appearance(|window, cx| {
                        cx.update_global::<ThemeState, _>(|theme, _| {
                            theme.set_system_appearance(window.appearance());
                        });
                    })
                    .detach();
                cx.new(|cx| Gallery::new(window, cx, probe_enabled))
            }) {
                Ok(_) => cx.activate(true),
                Err(error) => {
                    eprintln!("Soxu Gallery 无法打开窗口：{error}");
                    std::process::exit(1);
                }
            }
        });
}

fn frame_destination(value: Option<&OsStr>) -> Option<frame_probe::Destination> {
    let value = value?;
    if let Some(flag) = value.to_str().map(str::trim) {
        if flag.is_empty()
            || ["0", "off", "false", "no"]
                .iter()
                .any(|name| flag.eq_ignore_ascii_case(name))
        {
            return None;
        }
        if ["1", "on", "true", "yes"]
            .iter()
            .any(|name| flag.eq_ignore_ascii_case(name))
        {
            return Some(frame_probe::Destination::Stderr);
        }
    }
    Some(frame_probe::Destination::File(PathBuf::from(value)))
}

struct Gallery {
    filter: usize,
    narrow: bool,
    reduce_preview: bool,
    probe_enabled: bool,
    scroll: ScrollHandle,
    basics: Entity<basics::Basics>,
    forms: forms::Forms,
    advanced: advanced::Advanced,
    wave: wave_a2::WaveA2,
    _theme: Subscription,
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>, probe_enabled: bool) -> Self {
        window.set_rem_size(px(typography::FONT_UI_SIZE_PX));
        Self {
            filter: 0,
            narrow: false,
            reduce_preview: false,
            probe_enabled,
            scroll: ScrollHandle::new(),
            basics: cx.new(|cx| basics::Basics::new(window, cx)),
            forms: forms::Forms::new(window, cx),
            advanced: advanced::Advanced::new(cx),
            wave: wave_a2::WaveA2::new(cx),
            _theme: cx.observe_global::<ThemeState>(|_, cx| cx.notify()),
        }
    }

    fn select_group(&mut self, filter: usize, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            self.forms.dropdown_open = false;
            self.forms.recording = false;
            self.scroll.set_offset(point(px(0.0), px(0.0)));
            cx.notify();
        }
    }

    fn toolbar(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let palette = state::current(cx).palette();
        let directory_width =
            (window.viewport_size().width - px(2.0 * spacing::SPACE_4_PX)).min(px(400.0));
        let next_theme = if palette.is_dark {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        };
        let (theme_icon, theme_label) = if palette.is_dark {
            (Icon::Sun, "切换到浅色主题")
        } else {
            (Icon::Moon, "切换到深色主题")
        };
        column(spacing::SPACE_2_PX)
            .flex_shrink_0()
            .px(sp(spacing::SPACE_4_PX))
            .py(sp(spacing::SPACE_3_PX))
            .bg(palette.surface_sidebar)
            .border_b_1()
            .border_color(palette.border_subtle)
            .child(
                row()
                    .justify_between()
                    .child(
                        div()
                            .text_size(sp(typography::TEXT_DISPLAY_PX))
                            .child("Soxu 组件 Gallery"),
                    )
                    .child(hover_tip(
                        "theme-tip",
                        "切换浅色和深色主题",
                        example(
                            "gallery-theme",
                            IconButton::new("theme-toggle", theme_icon, theme_label)
                                .on_click(move |_, cx| state::set_preference(next_theme, cx)),
                        ),
                    )),
            )
            .child(
                example(
                    "gallery-filter",
                    Segmented::new(
                        "gallery-filter",
                        GALLERY_GROUPS,
                        self.filter,
                        directory_width,
                    )
                    .on_change(change(cx, Self::select_group)),
                )
                .w(directory_width),
            )
            .child(
                row()
                    .child(example(
                        "gallery-width",
                        Segmented::new(
                            "gallery-width",
                            ["常规宽", "320px 预览"],
                            usize::from(self.narrow),
                            px(180.0),
                        )
                        .on_change(change(cx, |this, index, _| this.narrow = index == 1)),
                    ))
                    .child(
                        row()
                            .child(example(
                                "gallery-reduce-motion",
                                Switch::new(
                                    "reduce-motion-preview",
                                    "模拟减弱动效",
                                    self.reduce_preview,
                                )
                                .on_toggle(change(
                                    cx,
                                    |this, value, cx| {
                                        this.reduce_preview = value;
                                        this.basics.update(cx, |basics, cx| {
                                            basics.set_reduce_preview(value, cx)
                                        });
                                    },
                                )),
                            ))
                            .child("模拟减弱动效"),
                    ),
            )
            .child(
                row()
                    .text_size(sp(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child(if cx.reduce_motion() {
                        "GPUI 减弱动效标志（OS 未接入）· 已开启"
                    } else {
                        "GPUI 减弱动效标志（OS 未接入）· 已关闭"
                    })
                    .child("用「模拟减弱动效」预览降级"),
            )
            .child(caption(
                palette,
                if self.probe_enabled {
                    "SOXU_FRAME_LOG · 已启用 · 仅采样根视图参与重绘的交互帧"
                } else {
                    "SOXU_FRAME_LOG · 已关闭 · 仅采样根视图参与重绘的交互帧"
                },
            ))
            .child(caption(
                palette,
                "静止时原生 Pulse 动画不触发根视图重绘，TSV 不代表原生 Present FPS。",
            ))
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        soxu_ui::a11y::sync(window);
        frame_probe::frame_started();
        let palette = state::current(cx).palette();
        let max_width = if self.narrow {
            NARROW_WIDTH
        } else {
            REGULAR_WIDTH
        };
        let card_content_width = ((window.viewport_size().width - px(2.0 * spacing::SPACE_4_PX))
            .min(px(max_width))
            - px(2.0 * spacing::SPACE_4_PX + 2.0))
        .max(px(0.0));
        let sections = column(spacing::SPACE_6_PX)
            .debug_selector(|| "gallery-preview".into())
            .w_full()
            .max_w(px(max_width))
            .text_size(sp(typography::TEXT_BODY_PX))
            .mx_auto()
            .when(matches!(self.filter, 0 | 1), |layout| {
                layout.child(basics::BasicsLayout::new(
                    self.basics.clone(),
                    card_content_width,
                ))
            })
            .when(matches!(self.filter, 0 | 2), |layout| {
                layout.child(self.render_forms(card_content_width, window, cx))
            })
            .when(matches!(self.filter, 0 | 3), |layout| {
                layout.child(self.render_advanced(window, cx))
            })
            .when(matches!(self.filter, 0 | 4), |layout| {
                layout.child(self.wave.render(window, cx))
            });
        let scroll_content = div()
            .id("gallery-page-scroll")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .p(sp(spacing::SPACE_4_PX))
            .child(sections);

        column(0.0)
            .relative()
            .size_full()
            .bg(palette.surface_canvas)
            .text_color(palette.text_primary)
            .text_size(sp(typography::TEXT_BODY_PX))
            .child(self.toolbar(window, cx))
            .child(ScrollArea::new("gallery-page", scroll_content).track(&self.scroll))
            .child(self.render_dialog(cx))
            .children(frame_probe::marker())
    }
}

fn column(gap: f32) -> Div {
    div().flex().flex_col().min_h_0().min_w_0().gap(sp(gap))
}

fn row() -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .min_w_0()
        .gap(sp(spacing::SPACE_2_PX))
}

fn section(id: &'static str, title: &'static str, body: impl IntoElement) -> Div {
    column(spacing::SPACE_2_PX)
        .debug_selector(move || id.into())
        .child(div().text_size(sp(typography::TEXT_TITLE_PX)).child(title))
        .child(body)
}

fn panel(id: &'static str, title: &'static str, body: impl IntoElement) -> Card {
    Card::new(id).child(column(spacing::SPACE_3_PX).child(title).child(body))
}

fn example(id: &'static str, child: impl IntoElement) -> Div {
    div()
        .min_w_0()
        .debug_selector(move || id.into())
        .child(child)
}

fn change<T: 'static, V>(
    cx: &Context<T>,
    handler: impl Fn(&mut T, V, &mut Context<T>) + 'static,
) -> impl Fn(V, &mut Window, &mut App) + 'static {
    let view = cx.weak_entity();
    move |value, _, cx| {
        let _ = view.update(cx, |view, cx| {
            handler(view, value, cx);
            cx.notify();
        });
    }
}

fn action<T: 'static>(
    cx: &Context<T>,
    handler: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let view = cx.weak_entity();
    move |window, cx| {
        let _ = view.update(cx, |view, cx| {
            handler(view, window, cx);
            cx.notify();
        });
    }
}

struct Tip(SharedString);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        soxu_ui::components::Tooltip::new(self.0.clone())
    }
}

fn hover_tip(id: &'static str, label: &'static str, child: impl IntoElement) -> impl IntoElement {
    div()
        .id(id)
        .tooltip(move |_, cx| cx.new(|_| Tip(label.into())).into())
        .child(child)
}

fn sample_label(window: &Window, max_width: gpui::Pixels, font_size: f32) -> SharedString {
    // 控件接收纯文字，由 Gallery 根据预览宽度预先整形混排标签。
    window
        .text_system()
        .line_wrapper(gpui::font(typography::FONT_SANS), px(font_size))
        .truncate_line(
            LONG_LABEL.into(),
            max_width,
            "…",
            &[],
            gpui::TruncateFrom::End,
        )
        .0
}

fn secondary_k() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘ K"
    } else {
        "Ctrl + K"
    }
}

fn caption(palette: Palette, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(sp(typography::TEXT_CAPTION_PX))
        .text_color(palette.text_secondary)
        .child(text.into())
}

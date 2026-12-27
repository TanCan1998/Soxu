//! `Terminal` 页签渲染：工具栏、等宽输出区与门控空态。

use gpui::{Context, Div, Hsla, SharedString, div, prelude::*, px};
use soxu_ui::{a11y::A11yExt, measure::PrepaintMeasure, scrollbar::ScrollArea};

use crate::i18n::MsgKey;
use crate::i18n::right_panel_text as copy;
use crate::right_panel::terminal::state::PtySessionView;
use crate::right_panel::terminal::vt::{self, TermColor};
use crate::right_panel::{PanelHost, RightPanelEmpty, RightPanelState, ScrollSet, widgets};
use crate::theme::gpui_colors::{Palette, solid_hsla};
use crate::theme::tokens::color::{dark, light};
use crate::tokens::{sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 终端文案走三语真相源强类型键（缺失时回落 key 本身，保证界面不空白）。
fn terminal_msg(key: MsgKey) -> SharedString {
    SharedString::from(crate::i18n::tr(key.as_str()))
}

/// Terminal 工具栏：状态 + 重连/清屏/复制/粘贴/关闭（单窗格，无分屏按钮）。
pub(crate) fn terminal_toolbar<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    let view = state.terminal.active();
    let status = view.map_or(copy::TERM_STATUS_IDLE, |view| view.state.label());
    let running = view.is_some_and(PtySessionView::is_running);
    let bar = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(sizing::TABBAR_HEIGHT_PX))
        .px(px(spacing::SPACE_3_PX))
        .bg(palette.surface_sidebar)
        .border_b_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .child(
            div()
                .flex_none()
                .text_color(if running {
                    palette.semantic_success
                } else {
                    palette.text_tertiary
                })
                .child(status.to_owned()),
        )
        .child(div().flex_1().min_w_0())
        .child(widgets::toolbar_chip(
            "term-reconnect",
            copy::TERM_ACTION_RECONNECT,
            false,
            palette,
            WorkbenchAction::RetryTerminal,
            cx,
        ));
    // 四个操作始终渲染：未运行时是**真实的禁用态**，而不是消失的按钮。
    bar.child(widgets::toolbar_chip_state(
        "term-clear",
        copy::TERM_ACTION_CLEAR,
        false,
        running,
        palette,
        Some(WorkbenchAction::ClearTerminal),
        cx,
    ))
    .child(widgets::toolbar_chip_state(
        "term-copy",
        copy::COMMON_COPY,
        false,
        running,
        palette,
        Some(WorkbenchAction::CopyTerminal),
        cx,
    ))
    .child(widgets::toolbar_chip_state(
        "term-paste",
        copy::TERM_ACTION_PASTE,
        false,
        running,
        palette,
        Some(WorkbenchAction::PasteTerminal),
        cx,
    ))
    .child(widgets::toolbar_chip_state(
        "term-close",
        copy::COMMON_CLOSE,
        false,
        running,
        palette,
        Some(WorkbenchAction::CloseTerminal),
        cx,
    ))
}

/// ANSI 16 色使用当前主题的令牌，默认色由前景和背景分别处理。
fn term_ansi_color(color: TermColor, palette: &Palette) -> Option<Hsla> {
    let (dark_token, light_token) = match color {
        TermColor::Default => return None,
        TermColor::Black => (dark::ANSI_BLACK, light::ANSI_BLACK),
        TermColor::Red => (dark::ANSI_RED, light::ANSI_RED),
        TermColor::Green => (dark::ANSI_GREEN, light::ANSI_GREEN),
        TermColor::Yellow => (dark::ANSI_YELLOW, light::ANSI_YELLOW),
        TermColor::Blue => (dark::ANSI_BLUE, light::ANSI_BLUE),
        TermColor::Magenta => (dark::ANSI_MAGENTA, light::ANSI_MAGENTA),
        TermColor::Cyan => (dark::ANSI_CYAN, light::ANSI_CYAN),
        TermColor::White => (dark::ANSI_WHITE, light::ANSI_WHITE),
        TermColor::BrightBlack => (dark::ANSI_BRIGHT_BLACK, light::ANSI_BRIGHT_BLACK),
        TermColor::BrightRed => (dark::ANSI_BRIGHT_RED, light::ANSI_BRIGHT_RED),
        TermColor::BrightGreen => (dark::ANSI_BRIGHT_GREEN, light::ANSI_BRIGHT_GREEN),
        TermColor::BrightYellow => (dark::ANSI_BRIGHT_YELLOW, light::ANSI_BRIGHT_YELLOW),
        TermColor::BrightBlue => (dark::ANSI_BRIGHT_BLUE, light::ANSI_BRIGHT_BLUE),
        TermColor::BrightMagenta => (dark::ANSI_BRIGHT_MAGENTA, light::ANSI_BRIGHT_MAGENTA),
        TermColor::BrightCyan => (dark::ANSI_BRIGHT_CYAN, light::ANSI_BRIGHT_CYAN),
        TermColor::BrightWhite => (dark::ANSI_BRIGHT_WHITE, light::ANSI_BRIGHT_WHITE),
    };
    Some(solid_hsla(if palette.is_dark {
        dark_token
    } else {
        light_token
    }))
}

fn term_bg_color(color: TermColor, palette: &Palette) -> Hsla {
    term_ansi_color(color, palette).unwrap_or(palette.surface_terminal)
}

fn relative_luminance(color: Hsla) -> f32 {
    let rgb = color.to_rgb();
    let channel = |value: f32| {
        if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb.r) + 0.7152 * channel(rgb.g) + 0.0722 * channel(rgb.b)
}

fn contrast_ratio(left: f32, right: f32) -> f32 {
    (left.max(right) + 0.05) / (left.min(right) + 0.05)
}

/// 只对显式底色上的默认前景做对比度修正，不改写应用指定的 ANSI 前景色。
fn term_color(color: TermColor, background: Option<Hsla>, palette: &Palette) -> Hsla {
    if let Some(color) = term_ansi_color(color, palette) {
        return color;
    }
    let Some(background) = background else {
        return palette.text_code;
    };
    let background = relative_luminance(background);
    if contrast_ratio(relative_luminance(palette.text_code), background) >= 4.5 {
        return palette.text_code;
    }
    let dark_text = solid_hsla(dark::SURFACE_TERMINAL);
    let light_text = solid_hsla(dark::ANSI_BRIGHT_WHITE);
    if contrast_ratio(relative_luminance(dark_text), background)
        >= contrast_ratio(relative_luminance(light_text), background)
    {
        dark_text
    } else {
        light_text
    }
}

#[cfg(test)]
pub(crate) type TerminalTextLayout = (
    String,
    String,
    f32,
    gpui::Bounds<gpui::Pixels>,
    gpui::Bounds<gpui::Pixels>,
);

#[cfg(test)]
thread_local! {
    static TERMINAL_TEXT_LAYOUTS: std::cell::RefCell<Vec<TerminalTextLayout>> = const { std::cell::RefCell::new(Vec::new()) };
    static TERMINAL_MEASURED_AREAS: std::cell::RefCell<Vec<(f32, f32, f32)>> = const { std::cell::RefCell::new(Vec::new()) };
    static TERMINAL_TEXT_FEATURES: std::cell::RefCell<Vec<(String, gpui::FontFeatures)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn terminal_text_features() -> Vec<(String, gpui::FontFeatures)> {
    TERMINAL_TEXT_FEATURES.with_borrow(Clone::clone)
}

#[cfg(test)]
pub(crate) fn terminal_text_layouts() -> Vec<TerminalTextLayout> {
    TERMINAL_TEXT_LAYOUTS.with_borrow(Clone::clone)
}

#[cfg(test)]
pub(crate) fn terminal_measured_areas() -> Vec<(f32, f32, f32)> {
    TERMINAL_MEASURED_AREAS.with_borrow(Clone::clone)
}

/// Terminal 页签内容区：等宽主题令牌表面 + 追加输出（单窗格）。
pub(crate) fn terminal_body<V: PanelHost>(
    state: &RightPanelState,
    palette: &Palette,
    scrolls: &ScrollSet<'_>,
    terminal_focus: &gpui::FocusHandle,
    cx: &mut Context<V>,
) -> Div {
    let Some(view) = state.terminal.active() else {
        let empty = RightPanelEmpty {
            title: copy::TERM_EMPTY_TITLE.to_owned(),
            description: copy::TERM_EMPTY_DESC.to_owned(),
            is_error: false,
            remediation: Some(copy::TERM_EMPTY_HINT.to_owned()),
        };
        return div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(spacing::SPACE_3_PX))
            .child(widgets::empty_card(&empty, palette, None, cx));
    };

    // 终端表面跟随当前主题令牌（`surface_terminal` 在深浅主题各自由令牌定义），
    // 禁止硬编码深色背景。
    let fonts = soxu_ui::theme::typography::current(cx);
    let code_family = fonts.effective_code_family();
    let code_size = px(fonts.code_size_px);
    let line_min_height = px(fonts.code_size_px * super::LINE_HEIGHT_RATIO);
    #[cfg(test)]
    let code_family_for_test = code_family.clone();
    #[cfg(test)]
    let code_size_for_test = fonts.code_size_px;
    let mut body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(palette.surface_terminal)
        .px(px(spacing::SPACE_2_PX))
        .py(px(spacing::SPACE_1_5_PX))
        .font_family(code_family)
        .font_features(fonts.code_font_features());

    if view.is_running() {
        body = body.child(
            div()
                .debug_selector(|| "terminal-focus-hint".into())
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_secondary)
                .child(terminal_msg(MsgKey::ShellTerminalFocusHint)),
        );
    }
    if let Some(notice) = &view.notice {
        body = body.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.semantic_warning)
                .child(notice.clone()),
        );
    }
    if let Some((summary, remediation)) = view.state.message() {
        body = body.child(
            div()
                .flex()
                .flex_col()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.semantic_danger)
                .child(summary.to_owned())
                .child(
                    div()
                        .text_color(palette.text_tertiary)
                        .child(remediation.unwrap_or_default().to_owned()),
                ),
        );
    }
    if view.buffer.truncated {
        body = body.child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(copy::term_buffer_truncated(view.buffer.dropped_bytes)),
        );
    }

    let running = view.is_running();
    let focus = terminal_focus.clone().tab_stop(running);
    let mut output = div()
        .id("terminal-output-scroll")
        .debug_selector(|| "terminal-output-scroll".into())
        .a11y(
            gpui::Role::Log,
            terminal_msg(MsgKey::ShellTerminalOutputAria),
        )
        .track_focus(&focus)
        .tab_index(0)
        .tab_stop(view.is_running())
        .border_1()
        .border_color(gpui::transparent_black())
        .focus_visible(|style| style.border_color(palette.border_focus_ring))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        // 自动跟随最新输出：句柄由壳层持有，输出增长时滚到底。
        .track_scroll(&scrolls.terminal.handle)
        // 可滚动区域会吞掉点击事件，这里显式把焦点交回右栏，保证按键能进 PTY。
        .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
            if running {
                focus.focus(window, cx);
                cx.stop_propagation();
            }
        });
    #[cfg(test)]
    TERMINAL_TEXT_LAYOUTS.with_borrow_mut(Vec::clear);
    #[cfg(test)]
    TERMINAL_TEXT_FEATURES.with_borrow_mut(Vec::clear);
    #[cfg(test)]
    TERMINAL_MEASURED_AREAS.with_borrow_mut(Vec::clear);
    for (index, line) in vt::render_lines(view.buffer.text()).into_iter().enumerate() {
        let text: String = line.iter().map(|span| span.text.as_str()).collect();
        let selector = format!("terminal-line:{text}");
        let mut row = div()
            .id(("terminal-output-line", index))
            .debug_selector(move || selector)
            .role(gpui::Role::Label)
            .aria_label(text)
            .flex()
            .flex_row()
            .min_h(line_min_height)
            .w_full();
        for span in line {
            let background = span.bg.map(|color| term_bg_color(color, palette));
            let glyphs = gpui::StyledText::new(span.text);
            #[cfg(test)]
            let layout = glyphs.layout().clone();
            let text = div()
                .text_size(code_size)
                .text_color(term_color(span.color, background, palette))
                .when_some(background, |text, color| text.bg(color))
                .when(span.underline, |text| text.underline())
                .when(span.bold, |text| text.font_weight(gpui::FontWeight::BOLD))
                .child(glyphs);
            #[cfg(test)]
            let family = code_family_for_test.clone();
            #[cfg(test)]
            let text = text.child(PrepaintMeasure::new(move |_, window, _| {
                let bounds = layout.bounds();
                TERMINAL_TEXT_FEATURES.with_borrow_mut(|spans| {
                    spans.push((layout.text(), window.text_style().font_features));
                });
                TERMINAL_TEXT_LAYOUTS.with_borrow_mut(|spans| {
                    spans.push((
                        layout.text(),
                        family.to_string(),
                        code_size_for_test,
                        bounds,
                        window.content_mask().bounds,
                    ));
                });
            }));
            row = row.child(text);
        }
        output = output.child(row);
    }
    // 尺寸变化即换算列×行（去抖在状态层）：372px 宽的抽屉不会被当成 80 列。
    let weak = cx.weak_entity();
    let measured = PrepaintMeasure::new(
        move |bounds: gpui::Bounds<gpui::Pixels>, window: &mut gpui::Window, cx: &mut gpui::App| {
            let width = bounds.size.width.as_f32();
            let height = bounds.size.height.as_f32();
            if width <= 0.0 || height <= 0.0 {
                return;
            }
            #[cfg(test)]
            TERMINAL_MEASURED_AREAS
                .with_borrow_mut(|areas| areas.push((width, height, code_size_for_test)));
            let _ = weak.update(cx, |this, cx| {
                this.measure_terminal(width, height, window, cx);
            });
        },
    );
    body.child(
        scrolls
            .terminal
            .attach(ScrollArea::new("terminal-area", output).measure(measured)),
    )
}

/// 受控终端尚缺的启动条件。页签本身始终可访问。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TerminalGate {
    /// 尚未选中工作区。
    #[default]
    Workspace,
    /// 守护进程未连接。
    Connection,
    /// 能力位未协商。
    Capability,
    /// 可直接打开。
    Ready,
}

impl TerminalGate {
    /// 门控空态（`Ready` 返回 `None`）。
    pub(crate) fn empty(self) -> Option<RightPanelEmpty> {
        let (description, remediation) = match self {
            Self::Workspace => (copy::TERM_GATE_WORKSPACE, copy::TERM_GATE_WORKSPACE_HINT),
            Self::Connection => (copy::TERM_GATE_CONNECTION, copy::TERM_GATE_CONNECTION_HINT),
            Self::Capability => (copy::TERM_GATE_CAPABILITY, copy::TERM_GATE_CAPABILITY_HINT),
            Self::Ready => return None,
        };
        Some(RightPanelEmpty {
            title: copy::TERM_GATE_TITLE.to_owned(),
            description: description.to_owned(),
            is_error: false,
            remediation: Some(remediation.to_owned()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::right_panel::{ListScroll, PanelScroll, RightPanelCommand};

    fn contrast(left: Hsla, right: Hsla) -> f32 {
        contrast_ratio(relative_luminance(left), relative_luminance(right))
    }

    #[test]
    fn terminal_colors_follow_theme_tokens_and_stay_readable() {
        for palette in [Palette::dark(), Palette::light()] {
            let background = palette.surface_terminal;
            let default = term_color(TermColor::Default, None, &palette);
            assert_eq!(default, palette.text_code, "默认前景必须跟随主题 text_code");
            assert!(
                contrast(default, background) >= 7.0,
                "默认前景对比度不足：{palette:?}"
            );
            let tokens = [
                (TermColor::Black, dark::ANSI_BLACK, light::ANSI_BLACK, false),
                (TermColor::Red, dark::ANSI_RED, light::ANSI_RED, true),
                (TermColor::Green, dark::ANSI_GREEN, light::ANSI_GREEN, true),
                (
                    TermColor::Yellow,
                    dark::ANSI_YELLOW,
                    light::ANSI_YELLOW,
                    true,
                ),
                (TermColor::Blue, dark::ANSI_BLUE, light::ANSI_BLUE, true),
                (
                    TermColor::Magenta,
                    dark::ANSI_MAGENTA,
                    light::ANSI_MAGENTA,
                    true,
                ),
                (TermColor::Cyan, dark::ANSI_CYAN, light::ANSI_CYAN, true),
                (TermColor::White, dark::ANSI_WHITE, light::ANSI_WHITE, true),
                (
                    TermColor::BrightBlack,
                    dark::ANSI_BRIGHT_BLACK,
                    light::ANSI_BRIGHT_BLACK,
                    false,
                ),
                (
                    TermColor::BrightRed,
                    dark::ANSI_BRIGHT_RED,
                    light::ANSI_BRIGHT_RED,
                    true,
                ),
                (
                    TermColor::BrightGreen,
                    dark::ANSI_BRIGHT_GREEN,
                    light::ANSI_BRIGHT_GREEN,
                    true,
                ),
                (
                    TermColor::BrightYellow,
                    dark::ANSI_BRIGHT_YELLOW,
                    light::ANSI_BRIGHT_YELLOW,
                    true,
                ),
                (
                    TermColor::BrightBlue,
                    dark::ANSI_BRIGHT_BLUE,
                    light::ANSI_BRIGHT_BLUE,
                    true,
                ),
                (
                    TermColor::BrightMagenta,
                    dark::ANSI_BRIGHT_MAGENTA,
                    light::ANSI_BRIGHT_MAGENTA,
                    true,
                ),
                (
                    TermColor::BrightCyan,
                    dark::ANSI_BRIGHT_CYAN,
                    light::ANSI_BRIGHT_CYAN,
                    true,
                ),
                (
                    TermColor::BrightWhite,
                    dark::ANSI_BRIGHT_WHITE,
                    light::ANSI_BRIGHT_WHITE,
                    true,
                ),
            ];
            for (color, dark_token, light_token, require_readable) in tokens {
                let expected = solid_hsla(if palette.is_dark {
                    dark_token
                } else {
                    light_token
                });
                let actual = term_color(color, None, &palette);
                assert_eq!(actual, expected, "{color:?} 必须映射到当前主题令牌");
                assert_eq!(term_bg_color(color, &palette), expected);
                assert_eq!(term_color(color, Some(expected), &palette), expected);
                let on_background = term_color(TermColor::Default, Some(expected), &palette);
                assert!(
                    contrast(on_background, expected) >= 4.5,
                    "{color:?} 背景上的默认前景对比度不足：{palette:?}"
                );
                if contrast(default, expected) >= 4.5 {
                    assert_eq!(on_background, default);
                }
                if require_readable {
                    let ratio = contrast(actual, background);
                    assert!(
                        ratio >= 4.5,
                        "{color:?} 在 {} 主题对比度不足：{ratio:.2}",
                        if palette.is_dark { "深色" } else { "浅色" }
                    );
                }
            }
        }
    }

    struct TerminalFixture {
        state: RightPanelState,
        palette: Palette,
        focus: gpui::FocusHandle,
        list: ListScroll,
        scroll: PanelScroll,
    }

    impl Render for TerminalFixture {
        fn render(&mut self, _: &mut gpui::Window, cx: &mut Context<Self>) -> impl IntoElement {
            let scrolls = ScrollSet {
                diff_list: &self.list,
                diff_patch: &self.list,
                files: &self.list,
                scripts: &self.scroll,
                terminal: &self.scroll,
            };
            terminal_body(&self.state, &self.palette, &scrolls, &self.focus, cx).size_full()
        }
    }

    impl PanelHost for TerminalFixture {
        fn dispatch_panel(
            &mut self,
            _: WorkbenchAction,
            _: &mut gpui::Window,
            _: &mut Context<Self>,
        ) {
        }

        fn measure_terminal(
            &mut self,
            _: f32,
            _: f32,
            _: &mut gpui::Window,
            _: &mut Context<Self>,
        ) {
        }

        fn send_panel_command(
            &mut self,
            _: RightPanelCommand,
            _: &mut gpui::Window,
            _: &mut Context<Self>,
        ) {
        }
    }

    #[gpui::test]
    fn terminal_sgr_paints_backgrounds_and_underline_in_both_themes(cx: &mut gpui::TestAppContext) {
        let mut state = RightPanelState::default();
        state.terminal.activate("sgr-fixture");
        state
            .terminal
            .active_mut()
            .expect("活动终端")
            .buffer
            .append(0, "\x1b[4;44mUnder\x1b[24mStill\x1b[49mPlain\x1b[107m  ");
        let window = cx.open_window(gpui::size(px(480.0), px(200.0)), |_, cx| TerminalFixture {
            state,
            palette: Palette::dark(),
            focus: cx.focus_handle(),
            list: ListScroll::default(),
            scroll: PanelScroll::default(),
        });
        let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();

        for (palette, blue, white) in [
            (Palette::dark(), dark::ANSI_BLUE, dark::ANSI_BRIGHT_WHITE),
            (Palette::light(), light::ANSI_BLUE, light::ANSI_BRIGHT_WHITE),
        ] {
            window
                .update(cx, |fixture, _, cx| {
                    fixture.palette = palette;
                    cx.notify();
                })
                .expect("切换测试窗口的终端色板");
            visual.run_until_parked();
            visual.update(|window, _| {
                let quads = window.painted_quads();
                let blue = gpui::solid_background(solid_hsla(blue));
                let white = gpui::solid_background(solid_hsla(white));
                assert_eq!(
                    quads.iter().filter(|quad| quad.background == blue).count(),
                    2
                );
                assert!(
                    quads.iter().any(|quad| {
                        quad.background == white && quad.bounds.size.width > gpui::ScaledPixels(0.0)
                    }),
                    "仅空格组成的行尾色块也必须绘制"
                );
                let underlines = window.painted_underlines();
                assert_eq!(underlines.len(), 1, "SGR 24 后不再绘制下划线");
                assert!(underlines[0].bounds.size.width > gpui::ScaledPixels(0.0));
            });
        }
    }
}

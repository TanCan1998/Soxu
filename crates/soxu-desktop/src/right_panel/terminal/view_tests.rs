use super::*;
use crate::right_panel::{ListScroll, PanelScroll, RightPanelCommand};

type TerminalTextLayout = (
    String,
    String,
    f32,
    gpui::Bounds<gpui::Pixels>,
    gpui::Bounds<gpui::Pixels>,
);

struct SpanProbe {
    layout: TerminalTextLayout,
    font_features: gpui::FontFeatures,
    foreground: Hsla,
}

thread_local! {
    static TERMINAL_SPANS: std::cell::RefCell<Vec<SpanProbe>> = const { std::cell::RefCell::new(Vec::new()) };
    static TERMINAL_MEASURED_AREAS: std::cell::RefCell<Vec<(f32, f32, f32)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(super) fn clear_probes() {
    TERMINAL_SPANS.with_borrow_mut(Vec::clear);
    TERMINAL_MEASURED_AREAS.with_borrow_mut(Vec::clear);
}

pub(super) fn record_span(
    layout: &gpui::TextLayout,
    family: &SharedString,
    font_size: f32,
    window: &gpui::Window,
) {
    let style = window.text_style();
    TERMINAL_SPANS.with_borrow_mut(|spans| {
        spans.push(SpanProbe {
            layout: (
                layout.text(),
                family.to_string(),
                font_size,
                layout.bounds(),
                window.content_mask().bounds,
            ),
            font_features: style.font_features,
            foreground: style.color,
        });
    });
}

pub(super) fn record_measured_area(width: f32, height: f32, font_size: f32) {
    TERMINAL_MEASURED_AREAS.with_borrow_mut(|areas| areas.push((width, height, font_size)));
}

pub(crate) fn terminal_text_features() -> Vec<(String, gpui::FontFeatures)> {
    TERMINAL_SPANS.with_borrow(|spans| {
        spans
            .iter()
            .map(|span| (span.layout.0.clone(), span.font_features.clone()))
            .collect()
    })
}

pub(crate) fn terminal_text_layouts() -> Vec<TerminalTextLayout> {
    TERMINAL_SPANS.with_borrow(|spans| spans.iter().map(|span| span.layout.clone()).collect())
}

pub(crate) fn terminal_measured_areas() -> Vec<(f32, f32, f32)> {
    TERMINAL_MEASURED_AREAS.with_borrow(Clone::clone)
}

fn span_paint(text: &str) -> (gpui::Bounds<gpui::Pixels>, Hsla) {
    TERMINAL_SPANS.with_borrow(|spans| {
        spans
            .iter()
            .find(|span| span.layout.0 == text)
            .map(|span| (span.layout.3, span.foreground))
            .unwrap_or_else(|| panic!("{text:?} 必须完成预绘制"))
    })
}

fn covers_horizontal_span(
    paint: gpui::Bounds<gpui::ScaledPixels>,
    text: gpui::Bounds<gpui::Pixels>,
    scale: f32,
) -> bool {
    (paint.left().0 - text.left().as_f32() * scale).abs() <= 1.0
        && (paint.right().0 - text.right().as_f32() * scale).abs() <= 1.0
}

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
    fn dispatch_panel(&mut self, _: WorkbenchAction, _: &mut gpui::Window, _: &mut Context<Self>) {}

    fn measure_terminal(&mut self, _: f32, _: f32, _: &mut gpui::Window, _: &mut Context<Self>) {}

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

    for (palette, blue, white, on_blue) in [
        (
            Palette::dark(),
            dark::ANSI_BLUE,
            dark::ANSI_BRIGHT_WHITE,
            dark::SURFACE_TERMINAL,
        ),
        (
            Palette::light(),
            light::ANSI_BLUE,
            light::ANSI_BRIGHT_WHITE,
            dark::ANSI_BRIGHT_WHITE,
        ),
    ] {
        let default_foreground = palette.text_code;
        let default_background = palette.surface_terminal;
        window
            .update(cx, |fixture, _, cx| {
                fixture.palette = palette;
                cx.notify();
            })
            .expect("切换测试窗口的终端色板");
        visual.run_until_parked();
        visual.update(|window, _| {
            let quads = window.painted_quads();
            let underlines = window.painted_underlines();
            let scale = window.scale_factor();
            let blue = solid_hsla(blue);
            let on_blue = solid_hsla(on_blue);
            assert!(contrast(default_foreground, blue) < 4.5);
            assert_eq!(underlines.len(), 1, "只有 Under 能绘制下划线");

            for (text, background, foreground, underlined) in [
                ("Under", Some(blue), on_blue, true),
                ("Still", Some(blue), on_blue, false),
                ("Plain", None, default_foreground, false),
            ] {
                let (bounds, actual_foreground) = span_paint(text);
                assert_eq!(actual_foreground, foreground, "{text} 的实际前景色");
                assert!(
                    contrast(actual_foreground, background.unwrap_or(default_background)) >= 4.5
                );
                let backgrounds: Vec<_> = quads
                    .iter()
                    .filter(|quad| covers_horizontal_span(quad.bounds, bounds, scale))
                    .map(|quad| quad.background)
                    .collect();
                assert_eq!(
                    backgrounds.as_slice(),
                    background.map(gpui::solid_background).as_slice(),
                    "{text} 的背景色必须覆盖本段且不能覆盖其他段"
                );
                let underline = underlines
                    .iter()
                    .find(|line| covers_horizontal_span(line.bounds, bounds, scale));
                assert_eq!(
                    underline.map(|line| line.color),
                    underlined.then_some(foreground),
                    "{text} 的下划线必须同宽、同色且归属本段"
                );
            }

            let (trailing_spaces, _) = span_paint("  ");
            let white = gpui::solid_background(solid_hsla(white));
            assert!(
                quads.iter().any(|quad| {
                    quad.background == white
                        && quad.bounds.size.width > gpui::ScaledPixels(0.0)
                        && covers_horizontal_span(quad.bounds, trailing_spaces, scale)
                }),
                "仅空格组成的行尾色块也必须绘制"
            );
        });
    }
}

#[test]
fn extended_colors_map_xterm_palette_and_truecolor() {
    let dark_palette = Palette::dark();
    assert_eq!(
        term_bg_color(TermColor::Indexed(1), &dark_palette),
        solid_hsla(dark::ANSI_RED),
        "0–15 色索引继续跟随主题 ANSI 令牌"
    );
    assert_eq!(
        term_bg_color(TermColor::Indexed(196), &dark_palette),
        solid_hsla(0xff0000),
        "6x6x6 色立方映射"
    );
    assert_eq!(
        term_bg_color(TermColor::Indexed(16 + 36 + 12 + 3), &dark_palette),
        solid_hsla((95 << 16) | (135 << 8) | 175)
    );
    assert_eq!(
        term_bg_color(TermColor::Indexed(232), &dark_palette),
        solid_hsla(0x080808),
        "灰度阶梯映射"
    );
    assert_eq!(
        term_bg_color(TermColor::Rgb24(0x12, 0x34, 0x56), &dark_palette),
        solid_hsla(0x123456)
    );
}

#[gpui::test]
fn terminal_inverse_and_extended_colors_paint_in_window(cx: &mut gpui::TestAppContext) {
    let mut state = RightPanelState::default();
    state.terminal.activate("extended-color-fixture");
    state
        .terminal
        .active_mut()
        .expect("活动终端")
        .buffer
        .append(
            0,
            "\x1b[7;38;2;10;20;30mInv\x1b[27m\x1b[38;2;1;2;3;48;5;196mColor\x1b[4;3;9mStyles",
        );
    let palette = Palette::dark();
    let window = cx.open_window(gpui::size(px(480.0), px(200.0)), |_, cx| TerminalFixture {
        state,
        palette,
        focus: cx.focus_handle(),
        list: ListScroll::default(),
        scroll: PanelScroll::default(),
    });
    let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
    visual.run_until_parked();
    visual.update(|window, _| {
        let quads = window.painted_quads();
        let scale = window.scale_factor();
        let (inv_bounds, inv_foreground) = span_paint("Inv");
        assert_eq!(inv_foreground, palette.surface_terminal);
        let inverse_bg = gpui::solid_background(solid_hsla((10 << 16) | (20 << 8) | 30));
        assert!(quads.iter().any(|quad| {
            quad.background == inverse_bg && covers_horizontal_span(quad.bounds, inv_bounds, scale)
        }));
        let (color_bounds, color_foreground) = span_paint("Color");
        assert_eq!(color_foreground, solid_hsla((1 << 16) | (2 << 8) | 3));
        let indexed_bg = gpui::solid_background(solid_hsla(0xff0000));
        assert!(quads.iter().any(|quad| {
            quad.background == indexed_bg
                && covers_horizontal_span(quad.bounds, color_bounds, scale)
        }));
        assert!(span_paint("Styles").0.size.width > px(0.0));
    });
}

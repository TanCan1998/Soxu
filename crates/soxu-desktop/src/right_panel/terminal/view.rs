//! `Terminal` 页签渲染：工具栏、等宽黑底输出区与门控空态。

use gpui::{Context, Div, Hsla, SharedString, div, prelude::*, px};
use soxu_ui::{a11y::A11yExt, measure::PrepaintMeasure, scrollbar::ScrollArea};

use crate::i18n::right_panel_text as copy;
use crate::i18n::{LOCALE_DEFAULT, MsgKey, lookup};
use crate::right_panel::terminal::state::PtySessionView;
use crate::right_panel::terminal::vt::{self, TermColor};
use crate::right_panel::{PanelHost, RightPanelEmpty, RightPanelState, ScrollSet, widgets};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{sizing, spacing, typography};
use crate::ui::state::WorkbenchAction;

/// 终端行最小高度（`13px` 代码字号的单行盒）。
const TERM_LINE_MIN_HEIGHT_PX: f32 = 16.0;

/// 终端文案走三语真相源强类型键（缺失时回落 key 本身，保证界面不空白）。
fn terminal_msg(key: MsgKey) -> SharedString {
    SharedString::from(lookup(LOCALE_DEFAULT, key).unwrap_or(key.as_str()))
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

/// ANSI 基础色 → 色板（等宽黑底终端）。
fn term_color(color: TermColor) -> Hsla {
    let rgb = match color {
        TermColor::Default => 0xd8d8dc,
        TermColor::Black => 0x1c1c1f,
        TermColor::Red => 0xe06c75,
        TermColor::Green => 0x98c379,
        TermColor::Yellow => 0xe5c07b,
        TermColor::Blue => 0x61afef,
        TermColor::Magenta => 0xc678dd,
        TermColor::Cyan => 0x56b6c2,
        TermColor::White => 0xdcdfe4,
        TermColor::BrightBlack => 0x7f848e,
        TermColor::BrightRed => 0xff7b86,
        TermColor::BrightGreen => 0xb3d68c,
        TermColor::BrightYellow => 0xf0d197,
        TermColor::BrightBlue => 0x7cc4ff,
        TermColor::BrightMagenta => 0xda8ce6,
        TermColor::BrightCyan => 0x7fd3de,
        TermColor::BrightWhite => 0xffffff,
    };
    let red = f32::from(u8::try_from((rgb >> 16) & 0xff).unwrap_or(0xdd)) / 255.0;
    let green = f32::from(u8::try_from((rgb >> 8) & 0xff).unwrap_or(0xdd)) / 255.0;
    let blue = f32::from(u8::try_from(rgb & 0xff).unwrap_or(0xdd)) / 255.0;
    gpui::Rgba {
        r: red,
        g: green,
        b: blue,
        a: 1.0,
    }
    .into()
}

#[cfg(test)]
pub(crate) type TerminalTextLayout = (
    String,
    gpui::Bounds<gpui::Pixels>,
    gpui::Bounds<gpui::Pixels>,
);

#[cfg(test)]
thread_local! {
    static TERMINAL_TEXT_LAYOUTS: std::cell::RefCell<Vec<TerminalTextLayout>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn terminal_text_layouts() -> Vec<TerminalTextLayout> {
    TERMINAL_TEXT_LAYOUTS.with_borrow(Clone::clone)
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
    let mut body = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(palette.surface_terminal)
        .px(px(spacing::SPACE_2_PX))
        .py(px(spacing::SPACE_1_5_PX))
        .font_family(crate::font::FontConfig::default().effective_code_family());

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
            .min_h(px(TERM_LINE_MIN_HEIGHT_PX))
            .w_full();
        for span in line {
            let glyphs = gpui::StyledText::new(span.text);
            #[cfg(test)]
            let layout = glyphs.layout().clone();
            let text = div()
                .text_size(px(typography::TEXT_CODE_PX))
                .text_color(term_color(span.color))
                .when(span.bold, |text| text.font_weight(gpui::FontWeight::BOLD))
                .child(glyphs);
            #[cfg(test)]
            let text = text.child(PrepaintMeasure::new(move |_, window, _| {
                let bounds = layout.bounds();
                TERMINAL_TEXT_LAYOUTS.with_borrow_mut(|spans| {
                    spans.push((layout.text(), bounds, window.content_mask().bounds));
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

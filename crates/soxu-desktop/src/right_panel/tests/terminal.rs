//! 受控 PTY 状态机与 VT 解析回归。

use chrono::Utc;
use soxu_protocol::pty::{
    PtyEvent, PtyExitStatus, PtyInputData, PtyOutputData, PtySessionId, PtySessionState, PtySize,
};
use soxu_protocol::{PtyOutputChunk, PtySessionSnapshot};

use crate::right_panel::terminal::buffer::{
    AppendOutcome, TERMINAL_BUFFER_MAX_BYTES, TerminalBuffer,
};
use crate::right_panel::terminal::keys::{self, size_for_area, size_for_area_with_font};
use crate::right_panel::terminal::state::{PtyState, TerminalState};
use crate::right_panel::terminal::vt::{TermColor, parse_document};

fn pty(id: &str) -> PtySessionId {
    PtySessionId::try_from(id.to_owned()).expect("合法 PTY ID")
}

fn chunk(id: &str, sequence: u64, data: &str) -> PtyOutputChunk {
    PtyOutputChunk {
        pty_id: pty(id),
        sequence,
        data: PtyOutputData::try_from(data.to_owned()).expect("合法输出"),
        end_of_stream: false,
    }
}

fn snapshot(id: &str, state: PtySessionState) -> PtySessionSnapshot {
    PtySessionSnapshot {
        pty_id: pty(id),
        workspace_id: "w1".to_owned(),
        size: PtySize::new(120, 40).expect("合法尺寸"),
        state,
        exit: None,
        created_at: Utc::now(),
        updated_at: Utc::now(),
    }
}

/// SGR 样式跨清屏保留；OSC 标题与未知 CSI 不影响同批普通文本。
#[test]
fn parse_keeps_sgr_and_drops_other_escapes() {
    let document = parse_document(
        "\u{1b}[1;32mgreen\r\n\u{1b}[2J\u{1b}]0;title\u{7}\u{1b}[?25l\u{1b}[r tail\u{1b}[0m plain",
    );
    assert_eq!(document.len(), 2, "换行必须产生两行：{document:?}");
    assert!(document[0].cells.is_empty(), "清屏必须移除旧文本单元");
    assert_eq!(
        document[1].text(),
        " tail plain",
        "OSC 与未知 CSI 不得吞文本"
    );
    assert_eq!(
        document[1].cells[1].color,
        TermColor::Green,
        "清屏不重置前景色"
    );
    assert!(document[1].cells[1].bold, "清屏不重置加粗样式");
    assert_eq!(
        document[1].cells[6].color,
        TermColor::Default,
        "SGR 0 恢复默认色"
    );
    assert!(!document[1].cells[6].bold, "SGR 0 恢复默认字重");
}

/// 亮色与加粗都能映射；背景色不制造假样式。
#[test]
fn parse_maps_bright_and_bold() {
    let document = parse_document("\u{1b}[1;91mX\u{1b}[44mY\u{1b}[22mZ");
    let cells = &document[0].cells;
    assert_eq!(cells[0].color, TermColor::BrightRed);
    assert!(cells[0].bold);
    assert_eq!(cells[1].ch, 'Y');
    assert!(!cells[2].bold, "22 必须关掉加粗");
}

/// 核心回归：PSReadLine 的逐键重绘（`\r` + `ESC[K` + 重写整行）不得累积重复。
#[test]
fn type_does_not_duplicate_on_repaint() {
    let typed = "dir";
    let mut stream = String::new();
    for index in 1..=typed.len() {
        stream.push_str("\r\u{1b}[K");
        stream.push_str(&typed[..index]);
    }
    let document = parse_document(&stream);
    assert_eq!(document.len(), 1, "同一行的重绘不得产生多行");
    assert_eq!(document[0].text(), "dir", "必须是一份 dir，而不是 ddidir");
}

/// `\r` 回到行首后覆写，而不是追加。
#[test]
fn carriage_return_overwrites_line() {
    let document = parse_document("abc\rx");
    assert_eq!(document[0].text(), "xbc");
}

/// 退格把光标左移一列，后续字符覆写该列。
#[test]
fn backspace_moves_cursor() {
    let document = parse_document("ab\u{8}c");
    assert_eq!(document[0].text(), "ac");
    let document = parse_document("ab\u{7f}c");
    assert_eq!(document[0].text(), "ac");
}

/// `ESC[K` 擦光标到行尾；`ESC[2K` 清整行。
#[test]
fn erase_to_end_of_line() {
    let document = parse_document("abcdef\u{1b}[3G\u{1b}[K");
    assert_eq!(document[0].text(), "ab", "定位到第 3 列后擦到行尾");
    let document = parse_document("abcdef\u{1b}[2K");
    assert_eq!(document[0].text(), "", "2K 清整行");
}

/// 缺省与显式 0J 从光标处清到缓冲尾部，并保留光标之前的内容。
#[test]
fn erase_display_to_end_preserves_prefix_and_cursor() {
    for erase in ["\u{1b}[J", "\u{1b}[0J"] {
        let document = parse_document(&format!("above\nabcdef\nbelow\u{1b}[2;3H{erase}"));
        assert_eq!(document.len(), 2, "清屏必须移除当前行之后的行：{erase:?}");
        assert_eq!(document[0].text(), "above", "当前行之前的内容必须保留");
        assert_eq!(document[1].text(), "ab", "必须擦除当前列及其之后的字符");

        let document = parse_document(&format!("above\nabcdef\nbelow\u{1b}[2;3H{erase}X"));
        assert_eq!(document[1].text(), "abX", "清屏后应在原光标列写入");
    }
}

/// 1J 擦除光标及其之前的内容，不得使右侧单元左移。
#[test]
fn erase_display_to_start_preserves_suffix_and_cursor() {
    let input = "above\nabcdef\nbelow\u{1b}[2;3H\u{1b}[1J";
    let document = parse_document(input);
    assert_eq!(document.len(), 3, "清屏不得移动现有行位置");
    assert!(document[0].cells.is_empty(), "上方行必须清空");
    assert_eq!(document[1].text(), "   def", "当前列也必须用空格覆写");
    assert_eq!(document[1].cells.len(), 6, "右侧单元不得左移");
    assert_eq!(document[2].text(), "below", "下方行必须保留");

    let document = parse_document(&format!("{input}X"));
    assert_eq!(document[1].text(), "  Xdef", "写入必须发生在原光标列");
}

/// 线性行模型无独立滚动缓冲，2J 与 3J 均清除所有现有行并重建到光标行。
#[test]
fn erase_display_all_rebuilds_lines_at_cursor() {
    for erase in ["\u{1b}[2J", "\u{1b}[3J"] {
        let input = format!("history\nabcdef\nbelow\u{1b}[2;3H{erase}");
        let document = parse_document(&input);
        assert_eq!(document.len(), 2, "必须重建到原光标行：{erase:?}");
        assert!(
            document.iter().all(|line| line.cells.is_empty()),
            "所有旧行单元必须清空"
        );

        let document = parse_document(&format!("{input}X\nnext"));
        assert_eq!(document.len(), 3, "清屏后换行仍应正常生效");
        assert_eq!(document[1].text(), "  X", "清屏不得改变光标列");
        assert_eq!(document[2].text(), "next", "不得残留原下方行内容");
    }
}

#[test]
fn unknown_erase_display_modes_keep_text() {
    let document = parse_document("abc\u{1b}[4Jd\u{1b}[4294967296Je\u{1b}[?2Jf");
    assert_eq!(document.len(), 1, "未知清屏参数不得改变行数");
    assert_eq!(
        document[0].text(),
        "abcdef",
        "未知或溢出的参数不得擦除或吞掉文本"
    );
}

#[test]
fn invalid_erase_display_parameters_keep_text() {
    assert_eq!(
        parse_document("abc\u{1b}[+2Jd"),
        parse_document("abcd"),
        "带正号的清屏参数不得擦除原文本"
    );
    let prefix = "above\nabcdef\nbelow\u{1b}[2;3H";
    let expected = parse_document(&format!("{prefix}X"));
    for params in [
        "+0", "+1", "+2", "+3", "-2", " 2", "2+", "２", "2:0", "2;+0",
    ] {
        let document = parse_document(&format!("{prefix}\u{1b}[{params}JX"));
        assert_eq!(document, expected, "非法清屏参数不得改变行模型：{params:?}");
    }
    assert!(
        parse_document("\u{1b}[+2J").is_empty(),
        "非法清屏序列不得创建空行"
    );
}

#[test]
fn invalid_erase_line_parameters_keep_text() {
    let expected = parse_document("abcdef\u{1b}[3GX");
    for params in [
        "+0",
        "+1",
        "+2",
        "-2",
        " 2",
        "2+",
        "２",
        "2:0",
        "1;+2",
        "4294967296",
        "9",
    ] {
        let document = parse_document(&format!("abcdef\u{1b}[3G\u{1b}[{params}KX"));
        assert_eq!(
            document, expected,
            "非法或未知擦行参数不得改变行模型：{params:?}"
        );
    }
}

#[test]
fn invalid_cursor_parameters_keep_text_and_position() {
    let prefix = "above\nabcdef\nbelow\u{1b}[2;3H";
    let expected = parse_document(&format!("{prefix}X"));
    for sequence in [
        "+1G",
        "-1A",
        "+1B",
        "+2C",
        "-1D",
        "+3d",
        "+1;2H",
        "1;+2f",
        "2:1G",
        "4294967296G",
    ] {
        let document = parse_document(&format!("{prefix}\u{1b}[{sequence}X"));
        assert_eq!(
            document, expected,
            "非法光标参数不得改变行列位置：{sequence:?}"
        );
    }
}

#[test]
fn invalid_sgr_parameters_keep_text_and_style() {
    let expected = parse_document("\u{1b}[1;32mabcd");
    for params in [
        "+0",
        "+31",
        "-1",
        " 0",
        "０",
        "31:0",
        "31;+22",
        "4294967296",
    ] {
        let document = parse_document(&format!("\u{1b}[1;32mabc\u{1b}[{params}md"));
        assert_eq!(
            document, expected,
            "非法样式参数不得改变文本或样式：{params:?}"
        );
    }
}

#[test]
fn tabs_advance_to_next_eight_column_stop() {
    for (input, expected) in [
        ("\tb", "        b"),
        ("a\tb", "a       b"),
        ("12345678\tb", "12345678        b"),
        ("\t\tb", "                b"),
    ] {
        let document = parse_document(input);
        assert_eq!(document.len(), 1, "制表位不得换行：{input:?}");
        assert_eq!(
            document[0].text(),
            expected,
            "必须推进至下一 8 列边界：{input:?}"
        );
        assert_eq!(
            document[0].cells.len(),
            expected.len(),
            "空缺列必须补齐为单元"
        );
    }
}

#[test]
fn tab_after_carriage_return_preserves_existing_cells() {
    let document = parse_document("abcdefghijk\r\tX");
    assert_eq!(
        document[0].text(),
        "abcdefghXjk",
        "制表位只移动光标，不擦除已存在的文本"
    );
    assert_eq!(document[0].cells.len(), 11, "不得插入单元或截断右侧文本");
}

#[test]
fn tabs_and_erase_display_respect_column_limit() {
    let document = parse_document("old\u{1b}[4096G\t\tX\u{8}Y");
    assert_eq!(document[0].cells.len(), 4096, "制表位不得超过列上限");
    assert_eq!(
        document[0].cells[4095].ch, 'Y',
        "达到上限后丢弃 X，回退一列写入 Y"
    );

    for erase in ["\u{1b}[J", "\u{1b}[1J", "\u{1b}[2J", "\u{1b}[3J"] {
        let document = parse_document(&format!("old\u{1b}[4097G{erase}\tX\u{8}Y"));
        assert_eq!(
            document[0].cells.len(),
            4096,
            "清屏及制表位不得突破列上限：{erase:?}"
        );
        assert_eq!(
            document[0].cells[4095].ch, 'Y',
            "清屏不得改变夹紧后的光标列：{erase:?}"
        );
    }
}

#[test]
fn type_does_not_duplicate_on_repaint_after_erase_display_and_tab() {
    let mut stream = String::from("history\nold prompt\r\u{1b}[2J");
    let typed = "dir";
    for index in 1..=typed.len() {
        stream.push_str("\r\u{1b}[KPS>\t");
        stream.push_str(&typed[..index]);
    }
    let document = parse_document(&stream);
    assert_eq!(document.len(), 2, "逐键重绘不得新增行");
    assert!(document[0].cells.is_empty(), "旧历史必须已清空");
    assert_eq!(
        document[1].text(),
        "PS>     dir",
        "制表位后的逐键重绘不得重复累积"
    );
}

/// 光标定位越界必须夹紧，不 panic、不撑爆内存。
#[test]
fn cursor_goto_clamps() {
    let document = parse_document("\u{1b}[99;99Hx");
    // `ESC[99;99H` 的行号是 99（1-based）→ 下标 98，共 99 行。
    assert_eq!(document.len(), 99, "行号按 1-based 换算补齐");
    assert_eq!(document[98].text().trim(), "x");
    let document = parse_document("\u{1b}[99Gx");
    assert_eq!(document[0].text().trim(), "x");
}

#[test]
fn buffer_dedupes_and_marks_gaps() {
    let mut buffer = TerminalBuffer::default();
    assert_eq!(buffer.append(0, "a"), AppendOutcome::Appended);
    assert_eq!(buffer.append(0, "a"), AppendOutcome::Duplicate);
    assert_eq!(buffer.append(2, "c"), AppendOutcome::Gap);
    assert!(buffer.gap);
    assert!(buffer.text().contains("输出缺口"));
    assert_eq!(buffer.last_sequence, Some(2));
    assert!(buffer.text().ends_with('c'));
}

/// 超限从头部丢弃并标记截断，且不切断多字节字符。
#[test]
fn buffer_truncates_from_head_on_char_boundary() {
    let mut buffer = TerminalBuffer::default();
    let payload = "终".repeat(TERMINAL_BUFFER_MAX_BYTES);
    buffer.append(0, &payload);
    assert!(buffer.truncated);
    assert!(buffer.len() <= TERMINAL_BUFFER_MAX_BYTES);
    assert!(buffer.dropped_bytes > 0);
    assert!(
        buffer.text().chars().all(|ch| ch == '终'),
        "截断必须落在字符边界"
    );
}

/// 超限裁剪优先落在行边界，避免把 ANSI 序列从中间切断。
#[test]
fn buffer_truncation_prefers_line_boundary_for_ansi_lines() {
    let mut buffer = TerminalBuffer::default();
    let first = "\x1b[31mHEAD\x1b[0m\n";
    let second = "b".repeat(TERMINAL_BUFFER_MAX_BYTES - 5);
    buffer.append(0, &format!("{first}{second}"));
    assert!(buffer.truncated);
    assert_eq!(buffer.text(), second);
    assert_eq!(buffer.dropped_bytes, first.len() as u64);
}

/// 会话隔离：两个会话的缓冲互不影响，切换只换视图。
#[test]
fn sessions_keep_their_own_buffers() {
    let mut terminal = TerminalState::default();
    terminal.activate("s1");
    terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
    terminal.apply_output(&chunk("p1", 0, "first"));

    terminal.activate("s2");
    terminal.apply_opened("s2", &snapshot("p2", PtySessionState::Running));
    terminal.apply_output(&chunk("p2", 0, "second"));

    assert_eq!(
        terminal.view("s1").map(|view| view.buffer.text()),
        Some("first")
    );
    assert_eq!(
        terminal.view("s2").map(|view| view.buffer.text()),
        Some("second")
    );

    terminal.activate("s1");
    assert_eq!(
        terminal.active().map(|view| view.buffer.text()),
        Some("first"),
        "切回必须恢复原会话缓冲"
    );
    assert_eq!(terminal.session_keys(), vec!["s1", "s2"]);
}

/// 退出事件落到终态，并带上缺口说明；之后不再接受输入。
#[test]
fn exit_event_is_visible_and_blocks_input() {
    let mut terminal = TerminalState::default();
    terminal.activate("s1");
    terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
    terminal.apply_output(&chunk("p1", 0, "out"));
    terminal.apply_event(&PtyEvent::Exited {
        pty_id: pty("p1"),
        exit: PtyExitStatus {
            exit_code: Some(0),
            exit_signal: None,
        },
        last_sequence: 3,
    });
    let view = terminal.active().expect("应有活动视图");
    assert_eq!(
        view.state,
        PtyState::Exited {
            exit_code: Some(0),
            exit_signal: None
        }
    );
    assert!(!terminal.accepts_input());
    assert!(
        view.notice
            .as_deref()
            .is_some_and(|text| text.contains("缺失")),
        "丢帧必须显式提示"
    );
    let (summary, remediation) = view.state.message().expect("终态必须给说明");
    assert!(!summary.is_empty());
    assert!(remediation.is_some_and(|text| text.contains("重连")));
}

/// 重连保留本地缓冲但不假装能回放服务端历史。
#[test]
fn reconnect_keeps_local_buffer_and_declares_boundary() {
    let mut terminal = TerminalState::default();
    terminal.activate("s1");
    terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
    terminal.apply_output(&chunk("p1", 0, "before"));

    terminal.begin_reconnect("s1");
    let view = terminal.active().expect("活动视图");
    assert_eq!(view.state, PtyState::Opening);
    assert_eq!(view.buffer.text(), "before", "本地缓冲必须保留");
    assert!(view.buffer.last_sequence.is_none(), "新会话序号从头开始");
    assert!(
        view.notice
            .as_deref()
            .is_some_and(|text| text.contains("不提供历史回放")),
        "必须声明无法回放"
    );
}

/// 清屏只清本地显示，并给出说明。
#[test]
fn clear_keeps_session_but_empties_display() {
    let mut terminal = TerminalState::default();
    terminal.activate("s1");
    terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
    terminal.apply_output(&chunk("p1", 0, "noise"));
    terminal.clear("s1");
    let view = terminal.active().expect("活动视图");
    assert!(view.buffer.is_empty());
    assert_eq!(view.state, PtyState::Running, "清屏不得关闭会话");
    assert!(
        view.notice
            .as_deref()
            .is_some_and(|text| text.contains("仅清空本地"))
    );
}

/// 像素 → 列×行：372px 抽屉宽度不会被算成 80 列，且夹紧在协议上限内。
#[test]
fn size_for_area_derives_columns_from_width() {
    let (columns, rows) = size_for_area(372.0, 480.0);
    assert!(columns < 80, "372px 不应被算成 80 列，实际 {columns}");
    assert!(columns >= 40, "也不应过度收缩，实际 {columns}");
    assert!(rows > 10 && rows <= soxu_protocol::pty::PTY_MAX_ROWS);

    let (wide, _) = size_for_area(20_000.0, 480.0);
    assert_eq!(wide, soxu_protocol::pty::PTY_MAX_COLUMNS, "超宽夹紧到上限");
    let (narrow, _) = size_for_area(0.0, 0.0);
    assert_eq!(narrow, 1, "零宽度必须夹紧到 1 列");
}

/// 固定像素区域内字号越大列×行越少，且行高比例与渲染侧统一。
#[test]
fn size_for_area_with_font_scales_monotonically_with_code_size() {
    let (c11, r11) = size_for_area_with_font(600.0, 480.0, 11.0);
    let (c13, r13) = size_for_area_with_font(600.0, 480.0, 13.0);
    let (c17, r17) = size_for_area_with_font(600.0, 480.0, 17.0);
    assert!(
        c11 > c13 && c13 > c17,
        "列数必须随字号递减：{c11},{c13},{c17}"
    );
    assert!(
        r11 > r13 && r13 > r17,
        "行数必须随字号递减：{r11},{r13},{r17}"
    );
    assert!(
        (keys::LINE_HEIGHT_RATIO - 16.0 / 13.0).abs() < 1.0e-6,
        "终端行高比例必须统一为渲染侧 16/13 基准，实际 {}",
        keys::LINE_HEIGHT_RATIO
    );
    let expected_rows = |font: f32| {
        u16::try_from((480.0_f32 / (font * keys::LINE_HEIGHT_RATIO)).floor() as i64)
            .unwrap_or_default()
    };
    assert_eq!(r13, expected_rows(13.0), "13px 行数必须与统一行高比例一致");
    assert_eq!(r13, 30, "480px / 16px 行盒 = 30 行");
    assert_eq!(
        size_for_area(600.0, 480.0),
        size_for_area_with_font(600.0, 480.0, crate::tokens::typography::TEXT_CODE_PX),
        "兼容入口必须委托默认 13px 字号"
    );
}

/// 陈旧 resize 响应被 `request_id` 丢弃；只有当前在途请求能改尺寸。
#[test]
fn stale_resize_response_is_dropped_by_request_token() {
    let mut terminal = TerminalState::default();
    terminal.activate("s1");
    terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));

    terminal.begin_resize("s1", 49, 30);
    terminal.set_resize_token("s1", "desktop-rpc-1".to_owned());
    let mut resized = snapshot("p1", PtySessionState::Running);
    resized.size = PtySize::new(60, 32).expect("合法尺寸");

    assert!(
        !terminal.apply_resized("s1", "desktop-rpc-0", &resized),
        "旧请求 ID 的响应必须丢弃"
    );
    assert_eq!(
        terminal.active().map(|view| (view.columns, view.rows)),
        Some((49, 30)),
        "陈旧响应不得覆盖当前尺寸"
    );
    assert!(terminal.apply_resized("s1", "desktop-rpc-1", &resized));
    assert_eq!(
        terminal.active().map(|view| (view.columns, view.rows)),
        Some((60, 32))
    );
}

/// UI 生成的终端状态/提示带结构化来源，跨语言重渲染；外部原始原因逐字保留。
#[test]
fn terminal_ui_state_and_notices_relocalize_across_locales() {
    use crate::i18n::right_panel_text as copy;
    use crate::i18n::{lookup_str, set_runtime_locale};

    set_runtime_locale("zh-CN");
    let mut terminal = TerminalState::default();
    terminal.activate("s1");
    terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
    terminal.apply_output(&chunk("p1", 0, "out"));
    terminal.apply_event(&PtyEvent::Exited {
        pty_id: pty("p1"),
        exit: PtyExitStatus {
            exit_code: Some(0),
            exit_signal: None,
        },
        last_sequence: 3,
    });
    assert_eq!(
        terminal.active().and_then(|view| view.notice.clone()),
        Some(copy::term_sequence_gap(3, 0))
    );
    set_runtime_locale("en-US");
    terminal.relocalize();
    let view = terminal.active().expect("活动视图");
    let en_gap = copy::term_sequence_gap(3, 0);
    assert_eq!(
        view.notice.as_deref(),
        Some(en_gap.as_str()),
        "en-US 序号缺口提示必须重渲染"
    );
    assert!(
        !view
            .notice
            .as_deref()
            .unwrap_or_default()
            .chars()
            .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}')),
        "en-US 终端提示不得残留中文"
    );

    // Closed 事件：本地关闭态与说明均重渲染。
    terminal.apply_event(&PtyEvent::Closed(snapshot("p1", PtySessionState::Closed)));
    set_runtime_locale("zh-TW");
    terminal.relocalize();
    let view = terminal.active().expect("活动视图");
    assert_eq!(
        view.state.message().map(|(summary, _)| summary),
        Some(lookup_str("zh-TW", "legacy.panel.term_status_closed").expect("繁体关闭状态"))
    );
    assert_eq!(
        view.notice.as_deref(),
        Some(lookup_str("zh-TW", "legacy.panel.term_closed_local_hint").expect("繁体关闭说明"))
    );
    assert!(
        !view.notice.as_deref().unwrap_or_default().contains("本地"),
        "zh-TW 关闭说明不得残留简体"
    );
    assert!(
        view.state
            .message()
            .is_some_and(|(_, remediation)| remediation == Some(copy::TERM_HINT_RECONNECT.text())),
        "关闭态的修复建议必须随当前语言解析"
    );

    // 外部原始关闭原因 / 失败错误不带来源：切换语言后逐字保留。
    terminal.view_mut("s1").expect("活动视图").state = PtyState::Closed {
        reason: "外部关闭原因".to_owned(),
    };
    set_runtime_locale("en-US");
    terminal.relocalize();
    let view = terminal.active().expect("活动视图");
    assert_eq!(
        view.state.message().map(|(summary, _)| summary),
        Some("外部关闭原因")
    );
    terminal.view_mut("s1").expect("活动视图").state = PtyState::Failed {
        summary: "外部失败摘要".to_owned(),
        remediation: "外部建议".to_owned(),
    };
    terminal.relocalize();
    assert_eq!(
        terminal.active().and_then(|view| view.state.message()),
        Some(("外部失败摘要", Some("外部建议")))
    );

    // resize / 清屏 / 重连提示同样就地重渲染。
    terminal.activate("s2");
    terminal.apply_opened("s2", &snapshot("p2", PtySessionState::Running));
    terminal.begin_resize("s2", 49, 30);
    terminal.set_resize_token("s2", "desktop-rpc-9".to_owned());
    assert!(terminal.fail_resize("s2", Some("desktop-rpc-9")));
    set_runtime_locale("zh-CN");
    terminal.relocalize();
    assert_eq!(
        terminal
            .active()
            .and_then(|view| view.resize_notice.as_deref()),
        Some(copy::TERM_RESIZE_FAILED.text())
    );
    set_runtime_locale("zh-TW");
    terminal.relocalize();
    assert_eq!(
        terminal
            .active()
            .and_then(|view| view.resize_notice.as_deref()),
        Some(lookup_str("zh-TW", "legacy.panel.term_resize_failed").expect("繁体 resize 提示"))
    );
    terminal.clear("s2");
    set_runtime_locale("en-US");
    terminal.relocalize();
    assert_eq!(
        terminal.active().and_then(|view| view.notice.as_deref()),
        Some(copy::TERM_CLEARED.text())
    );
    terminal.begin_reconnect("s2");
    set_runtime_locale("zh-TW");
    terminal.relocalize();
    assert_eq!(
        terminal.active().and_then(|view| view.notice.as_deref()),
        Some(copy::TERM_REOPENED_NOTICE.text())
    );
    assert!(
        !copy::TERM_REOPENED_NOTICE.text().contains("历史回放"),
        "zh-TW 重连说明不得残留简体"
    );
    set_runtime_locale("zh-CN");
}

/// resize 失败：保持 Running 与可输入，清掉去抖以便同尺寸重试。
#[test]
fn resize_failure_keeps_terminal_running_and_retryable() {
    let mut terminal = TerminalState::default();
    terminal.activate("s1");
    terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
    terminal.begin_resize("s1", 49, 30);
    terminal.set_resize_token("s1", "desktop-rpc-2".to_owned());

    assert!(terminal.fail_resize("s1", Some("desktop-rpc-2")));
    let view = terminal.active().expect("活动视图");
    assert_eq!(view.state, PtyState::Running, "软失败不得改会话状态");
    assert!(terminal.accepts_input(), "输入必须仍可用");
    assert!(
        view.resize_notice
            .as_deref()
            .is_some_and(|text| text.contains("重试")),
        "必须给出可见的软提示"
    );
    assert_eq!(view.last_sent_size, None, "去抖必须回滚");
    // 同尺寸可再次下发。
    assert_eq!(terminal.begin_resize("s1", 49, 30), Some((49, 30)));
    // 陈旧失败不得改动新状态。
    terminal.set_resize_token("s1", "desktop-rpc-3".to_owned());
    assert!(!terminal.fail_resize("s1", Some("desktop-rpc-2")));
    assert_eq!(
        terminal.active().and_then(|view| view.resize_token.clone()),
        Some("desktop-rpc-3".to_owned())
    );
}

/// 同一尺寸不重复下发；1 列/行的抖动落在死区内也不下发。
#[test]
fn begin_resize_debounces_identical_sizes() {
    let mut terminal = TerminalState::default();
    terminal.activate("s1");
    terminal.apply_opened("s1", &snapshot("p1", PtySessionState::Running));
    assert_eq!(terminal.begin_resize("s1", 49, 30), Some((49, 30)));
    assert_eq!(
        terminal.begin_resize("s1", 49, 30),
        None,
        "同一尺寸不得重复下发"
    );
    assert_eq!(
        terminal.begin_resize("s1", 50, 30),
        None,
        "1 列抖动必须落在死区内（否则滚动条会让 ConPTY 反复重绘）"
    );
    assert_eq!(terminal.begin_resize("s1", 60, 30), Some((60, 30)));
    let view = terminal.active().expect("活动视图");
    assert_eq!((view.columns, view.rows), (60, 30));
}

/// 传入任意文本都能构造合法输入；空输入必须被协议拒绝（不静默发送空帧）。
#[test]
fn empty_input_is_rejected_by_protocol() {
    assert!(PtyInputData::try_from(String::new()).is_err());
    assert!(PtyInputData::try_from(keys::INTERRUPT.to_owned()).is_ok());
}

use super::*;

#[test]
fn render_window_carries_sgr_without_materializing_prefix() {
    let visible = "visible\n".repeat(TERMINAL_RENDER_MAX_LINES - 1);
    let buffer = format!("\x1b[1;4;31;44mhead\x1b[4096;4096H\r\n{visible}\x1b[0mend\r\n");
    let lines = render_lines(&buffer);
    assert_eq!(lines.len(), TERMINAL_RENDER_MAX_LINES);
    for line in &lines[..TERMINAL_RENDER_MAX_LINES - 1] {
        let [span] = line.as_slice() else {
            panic!("窗口内应只有一个样式段：{line:?}");
        };
        assert_eq!(span.text, "visible");
        assert_eq!(span.color, TermColor::Red);
        assert_eq!(span.bg, Some(TermColor::Blue));
        assert!(span.bold && span.underline);
    }
    assert_eq!(lines.last(), render_lines("end").first());
}

#[test]
fn render_window_ignores_fake_sgr_in_osc_crossing_cutoff() {
    let visible = "tail\n".repeat(TERMINAL_RENDER_MAX_LINES - 1);
    let buffer = format!("\x1b[44mhead\x1b]0;title\n\x1b[4;41m\x07first\n{visible}");
    let lines = render_lines(&buffer);
    assert_eq!(lines.len(), TERMINAL_RENDER_MAX_LINES);
    assert_eq!(lines.first(), render_lines("\x1b[44mfirst").first());
}

#[test]
fn render_window_accepts_osc_st_in_prefix() {
    let visible = "tail\n".repeat(TERMINAL_RENDER_MAX_LINES - 1);
    for terminator in ["\x1b\\", "\x1b\x1b\\"] {
        let buffer = format!("\x1b]0;title{terminator}\x1b[1;4;31;44m\n{visible}\x1b[0mplain\n");
        let lines = render_lines(&buffer);
        assert_eq!(lines.len(), TERMINAL_RENDER_MAX_LINES, "{terminator:?}");
        let expected = vec![TermSpan {
            text: "tail".into(),
            color: TermColor::Red,
            bg: Some(TermColor::Blue),
            bold: true,
            dim: false,
            italic: false,
            underline: true,
            inverse: false,
            strikethrough: false,
        }];
        assert!(
            lines[..TERMINAL_RENDER_MAX_LINES - 1]
                .iter()
                .all(|line| line == &expected)
        );
        assert_eq!(lines.last(), render_lines("plain").first());
    }
}

#[test]
fn render_window_accepts_osc_st_crossing_cutoff() {
    let visible = "tail\n".repeat(TERMINAL_RENDER_MAX_LINES - 1);
    for terminator in ["\x1b\\", "\x1b\x1b\\"] {
        let buffer = format!(
            "\x1b[1;4;31;44mhead\x1b]0;title\n\x1b[0m\x1b[32;41m{terminator}first\x1b[24;49;22;32mnext\x1b[0mplain\n{visible}"
        );
        let lines = render_lines(&buffer);
        assert_eq!(lines.len(), TERMINAL_RENDER_MAX_LINES, "{terminator:?}");
        assert_eq!(
            lines,
            render_lines(&format!(
                "\x1b[1;4;31;44mfirst\x1b[24;49;22;32mnext\x1b[0mplain\n{visible}"
            )),
            "{terminator:?}"
        );
    }
}

#[test]
fn sgr_maps_all_background_codes() {
    let expected = [
        TermColor::Black,
        TermColor::Red,
        TermColor::Green,
        TermColor::Yellow,
        TermColor::Blue,
        TermColor::Magenta,
        TermColor::Cyan,
        TermColor::White,
        TermColor::BrightBlack,
        TermColor::BrightRed,
        TermColor::BrightGreen,
        TermColor::BrightYellow,
        TermColor::BrightBlue,
        TermColor::BrightMagenta,
        TermColor::BrightCyan,
        TermColor::BrightWhite,
    ];
    for (code, color) in (40..=47).chain(100..=107).zip(expected) {
        let document = parse_document(&format!("\x1b[{code}mX"));
        let cell = document[0].cells[0];
        assert_eq!(cell.bg, Some(color), "SGR {code}");
        assert_eq!(cell.color, TermColor::Default, "SGR {code}");
    }
}

#[test]
fn sgr_resets_only_requested_attributes_or_all_with_zero() {
    let document = parse_document("\x1b[1;4;31;44mA\x1b[24mB\x1b[4;49mC\x1b[0mD\x1b[4;44mE\x1b[mF");
    let styles: Vec<_> = document[0]
        .cells
        .iter()
        .map(|cell| (cell.color, cell.bg, cell.bold, cell.underline))
        .collect();
    let default = (TermColor::Default, None, false, false);
    assert_eq!(
        styles,
        [
            (TermColor::Red, Some(TermColor::Blue), true, true),
            (TermColor::Red, Some(TermColor::Blue), true, false),
            (TermColor::Red, None, true, true),
            default,
            (TermColor::Default, Some(TermColor::Blue), false, true),
            default,
        ]
    );
}

#[test]
fn sgr_defaults_empty_slots_to_zero_without_changing_cursor_csi() {
    let styled = "\x1b[1;4;44mA";
    for (params, expected) in [
        (";31", "\x1b[0;31m"),
        ("31;", "\x1b[31;0m"),
        (";31;４", ""),
        (";31;4294967296", ""),
    ] {
        assert_eq!(
            parse_document(&format!("{styled}\x1b[{params}mB")),
            parse_document(&format!("{styled}{expected}B")),
            "SGR {params}"
        );
    }
    assert_eq!(
        parse_document("A\nB\x1b[;2HX"),
        parse_document("A\nB\x1b[2HX"),
        "非 SGR 的空槽保持原解析行为"
    );
}

#[test]
fn invalid_and_unsupported_sgr_do_not_change_style() {
    let styled = "\x1b[1;4;31;44m";
    let expected = parse_document(&format!("{styled}AB"));
    for params in [
        "24;４９",
        "49;+24",
        "24;4294967296",
        "4:0",
        "999",
        "58;5;40",
    ] {
        assert_eq!(
            parse_document(&format!("{styled}A\x1b[{params}mB")),
            expected,
            "SGR {params}"
        );
    }
    let indexed = parse_document(&format!("{styled}A\x1b[38;5;49mB"));
    assert_eq!(indexed[0].cells[1].color, TermColor::Indexed(49));
    assert_eq!(indexed[0].cells[1].bg, Some(TermColor::Blue));
    let rgb = parse_document(&format!("{styled}A\x1b[48;2;0;24;107mB"));
    assert_eq!(rgb[0].cells[1].bg, Some(TermColor::Rgb24(0, 24, 107)));
    let mixed = parse_document(&format!("{styled}A\x1b[48;5;107;24mB"));
    assert_eq!(mixed[0].cells[1].bg, Some(TermColor::Indexed(107)));
    assert!(!mixed[0].cells[1].underline);
    assert_eq!(mixed[0].cells[1].color, TermColor::Red);
}

#[test]
fn column_gaps_and_erase_to_start_use_active_styles() {
    let lines = render_lines("A\x1b[1;4;31;44m\x1b[5GX\x1b[0mY\nabc\x1b[4;107m\x1b[2G\x1b[1K");
    let gap = &lines[0][1];
    assert_eq!(gap.text, "   X");
    assert_eq!(gap.color, TermColor::Red);
    assert_eq!(gap.bg, Some(TermColor::Blue));
    assert!(gap.bold && gap.underline);
    assert_eq!(lines[0][2].text, "Y");
    assert_eq!(lines[1][0].text, "  ");
    assert_eq!(lines[1][0].bg, Some(TermColor::BrightWhite));
    assert!(lines[1][0].underline);
    assert_eq!(lines[1][1].text, "c");
    assert_eq!(lines[1][1].bg, None);
}

#[test]
fn erase_to_start_fills_only_through_capped_cursor_column() {
    for prefix in ["A", ""] {
        let lines = render_lines(&format!("{prefix}\x1b[4;44m\x1b[5G\x1b[1K"));
        assert_eq!(lines[0].len(), 1);
        let span = &lines[0][0];
        assert_eq!(span.text, "     ");
        assert_eq!(span.bg, Some(TermColor::Blue));
        assert!(span.underline);
    }
    let capped = render_lines(&format!("\x1b[44m\x1b[{}G\x1b[1K", VT_MAX_COLUMNS + 2));
    assert_eq!(capped[0][0].text, " ".repeat(VT_MAX_COLUMNS));
}

#[test]
fn other_erase_modes_do_not_fill_new_columns() {
    for (mode, expected) in [("0K", "A"), ("2K", ""), ("1J", "\x1b[44m ")] {
        let expected = render_lines(&format!("{expected}\x1b[0m"));
        assert_eq!(
            render_lines(&format!("A\x1b[44m\x1b[5G\x1b[{mode}")),
            expected,
            "CSI {mode}"
        );
    }
}

#[test]
fn spans_merge_only_when_all_styles_match() {
    let lines =
        render_lines("A\x1b[44mB\x1b[4mCC\x1b[1mD\x1b[31mE\x1b[39mF\x1b[22mGG\x1b[24mH\x1b[49mI");
    let texts: Vec<_> = lines[0].iter().map(|span| span.text.as_str()).collect();
    assert_eq!(texts, ["A", "B", "CC", "D", "E", "F", "GG", "H", "I"]);
}

#[test]
fn trailing_spaces_survive_only_when_their_background_or_underline_is_visible() {
    let lines = render_lines("A \x1b[31m \nB\x1b[44m  \x1b[49m \x1b[1m \n\x1b[4m  \x1b[24m ");
    assert_eq!(lines[0].len(), 1);
    assert_eq!(lines[0][0].text, "A");
    assert_eq!(lines[1].len(), 2);
    assert_eq!(lines[1][1].text, "  ");
    assert_eq!(lines[1][1].bg, Some(TermColor::Blue));
    assert_eq!(lines[2].len(), 1);
    assert_eq!(lines[2][0].text, "  ");
    assert!(lines[2][0].underline);
}

#[test]
fn sgr_supports_256_and_truecolor_with_semicolon_and_colon_subparams() {
    let document = parse_document(
        "A\x1b[38;5;196mB\x1b[48;5;21mC\x1b[38:5:46mD\x1b[39;49mE\
         \x1b[38;2;10;20;30;48;2;40;50;60mF\x1b[38:2:70:80:90;48:2::100:110:120mG",
    );
    let cells = &document[0].cells;
    assert_eq!(cells[1].color, TermColor::Indexed(196));
    assert_eq!(cells[1].bg, None);
    assert_eq!(cells[2].bg, Some(TermColor::Indexed(21)));
    assert_eq!(cells[3].color, TermColor::Indexed(46));
    assert_eq!(cells[4].color, TermColor::Default);
    assert_eq!(cells[4].bg, None);
    assert_eq!(cells[5].color, TermColor::Rgb24(10, 20, 30));
    assert_eq!(cells[5].bg, Some(TermColor::Rgb24(40, 50, 60)));
    assert_eq!(cells[6].color, TermColor::Rgb24(70, 80, 90));
    assert_eq!(cells[6].bg, Some(TermColor::Rgb24(100, 110, 120)));
}

#[test]
fn sgr_toggles_dim_italic_inverse_and_strikethrough() {
    let document = parse_document("\x1b[2;3;4;7;9mA\x1b[22mB\x1b[23mC\x1b[24mD\x1b[27mE\x1b[29mF");
    let cells = &document[0].cells;
    assert!(cells[0].dim && cells[0].italic && cells[0].underline);
    assert!(cells[0].inverse && cells[0].strikethrough);
    assert!(!cells[1].dim && cells[1].italic && cells[1].inverse);
    assert!(!cells[2].italic && cells[2].underline && cells[2].inverse);
    assert!(!cells[3].underline && cells[3].inverse && cells[3].strikethrough);
    assert!(!cells[4].inverse && cells[4].strikethrough);
    assert!(!cells[5].strikethrough);
}

#[test]
fn decstbm_scrolls_only_inside_region_for_lf_index_and_reverse_index() {
    let lf = parse_document("1\n2\n3\n4\x1b[2;3r\x1b[3;1H\nX");
    let texts: Vec<_> = lf.iter().map(TermLine::text).collect();
    assert_eq!(texts, ["1", "3", "X", "4"]);

    let index = parse_document("1\n2\n3\n4\x1b[2;3r\x1b[3;1H\x1bDX");
    let texts: Vec<_> = index.iter().map(TermLine::text).collect();
    assert_eq!(texts, ["1", "3", "X", "4"]);

    let reverse = parse_document("1\n2\n3\n4\x1b[2;3r\x1b[2;1H\x1bMX");
    let texts: Vec<_> = reverse.iter().map(TermLine::text).collect();
    assert_eq!(texts, ["1", "X", "2", "4"]);
}

#[test]
fn decstbm_reset_restores_unbounded_scrolling() {
    let document = parse_document("1\n2\x1b[1;2r\x1b[r\x1b[2;1H\nX");
    let texts: Vec<_> = document.iter().map(TermLine::text).collect();
    assert_eq!(texts, ["1", "2", "X"]);
}

#[test]
fn alternate_screen_preserves_and_restores_main_buffer_and_cursor() {
    for (enter, exit) in [("?1049h", "?1049l"), ("?47h", "?47l"), ("?1047h", "?1047l")] {
        let input = format!("main\x1b[{enter}\x1b[2J\x1b[3;2Halt\x1b[{exit}!");
        let document = parse_document(&input);
        assert_eq!(document.len(), 1, "{enter}");
        assert_eq!(
            document[0].text(),
            "main!",
            "{enter} 必须无损恢复主屏与光标"
        );
    }
    let alt = parse_document("main\x1b[?1049h\x1b[2J\x1b[3;2Halt");
    assert_eq!(alt.len(), 3);
    assert_eq!(alt[0].text(), "");
    assert_eq!(alt[2].text(), " alt");
}

#[test]
fn cursor_positioning_and_clear_are_bounded_against_malicious_input() {
    let huge = format!("\x1b[999999;999999H{}", "X".repeat(8));
    let document = parse_document(&huge);
    assert!(document.len() <= VT_MAX_ROWS);
    assert!(
        document
            .iter()
            .all(|line| line.cells.len() <= VT_MAX_COLUMNS)
    );

    let long_sequence = format!("\x1b[{}m tail", "9".repeat(5000));
    let document = parse_document(&long_sequence);
    assert_eq!(document[0].text(), " tail");

    let mut fills = String::new();
    for row in 1..=300 {
        fills.push_str(&format!("\x1b[{row};4096H\x1b[1K"));
    }
    let document = parse_document(&fills);
    let cells: usize = document.iter().map(|line| line.cells.len()).sum();
    assert!(cells <= 1_000_000, "恶意 1K 填充必须有总单元预算：{cells}");
}

#[test]
fn malformed_extended_colors_consume_without_swallowing_text() {
    let document = parse_document(
        "A\x1b[38;5mB\x1b[48;2;1;2mC\x1b[12345678901234567890;99999999999999999999HD",
    );
    assert_eq!(document[0].text(), "ABCD");
    assert_eq!(document[0].cells[3].color, TermColor::Default);
}

#[test]
fn unknown_extended_color_modes_never_panic_or_corrupt_style() {
    let styled = "\x1b[1;4;31;44m";
    let expected = parse_document(&format!("{styled}AX"));
    for code in [
        "38;3", "48;3", "58;3", "38:3", "48:3", "58:3", "38;1", "38;99", "38;2;1", "38;2;1;2",
        "38;5", "48;2;1;2", "38:2:1:2", "38:5:1:2", "58:99",
    ] {
        assert_eq!(
            parse_document(&format!("{styled}A\x1b[{code}mX")),
            expected,
            "SGR {code}"
        );
    }
    let fg = parse_document("\x1b[38;3mX\x1b[48:3mY");
    assert_eq!(fg[0].cells[0].color, TermColor::Default);
    assert_eq!(fg[0].cells[0].bg, None);
    assert_eq!(fg[0].cells[1].bg, None);
    assert!(!fg[0].cells[0].bold && !fg[0].cells[0].italic);
}

#[test]
fn extended_truecolor_distinguishes_colorspace_from_channel_triplets() {
    for params in [
        "38:2:0:255:0:0",
        "38:2::255:0:0",
        "38:2:255:0:0",
        "38:2:0:255:0:0:1",
        "38:2:255:0:0:0:0",
        "38;2;255;0;0",
    ] {
        let doc = parse_document(&format!("\x1b[{params}mX"));
        assert_eq!(
            doc[0].cells[0].color,
            TermColor::Rgb24(255, 0, 0),
            "{params}"
        );
    }
    for params in [
        "48:2:0:0:255:0",
        "48:2::0:255:0",
        "48:2:0:255:0",
        "48;2;0;255;0",
    ] {
        assert_eq!(
            parse_document(&format!("\x1b[{params}mX"))[0].cells[0].bg,
            Some(TermColor::Rgb24(0, 255, 0)),
            "{params}"
        );
    }
    for params in ["38:2:255:0", "38:2:255:0:0:0:0:0", "38;2;255;0", "38;5"] {
        let doc = parse_document(&format!("\x1b[{params}mX"));
        assert_eq!(
            doc[0].cells[0].color,
            TermColor::Default,
            "非法参数数量必须忽略：{params}"
        );
    }
}

#[test]
fn decstbm_clamps_endpoints_before_ordering_and_ignores_collapsed_region() {
    let valid = parse_document("1\n2\n3\n4\x1b[1;2r\x1b[3;1H\nX");
    for params in ["4097;4098", "4097;4097", "4097;1", "4098;4097", "2;1"] {
        let doc = parse_document(&format!("1\n2\n3\n4\x1b[{params}r\x1b[3;1H\nX"));
        assert_eq!(doc, valid, "非法滚动区 {params} 不得形成单行死锁");
    }
}

#[test]
fn malformed_and_overlong_csi_resynchronize_without_executing_prefix() {
    let nested = parse_document("A\x1b[1;2\x1b[31mX");
    assert_eq!(nested[0].cells[1].color, TermColor::Red);
    assert_eq!(nested[0].text(), "AX");
    let long = format!("A\x1b[{}31mX", ";1".repeat(200));
    let doc = parse_document(&long);
    assert_eq!(
        doc[0].text(),
        "AX",
        "超长 CSI 的参数前缀不能生效，必须整条丢弃"
    );
    assert_eq!(doc[0].cells[1].color, TermColor::Default);
    let recovered = parse_document(&format!("{long}\x1b[32mY"));
    assert_eq!(recovered[0].cells[2].color, TermColor::Green);
    let malformed = parse_document("A\x1b[31?mX");
    assert_eq!(malformed[0].cells[1].color, TermColor::Default);
}

#[test]
fn render_preserves_full_main_window_across_long_alternate_screen_output() {
    let main = format!("head\n{}\nmain-tail", "m".repeat(40));
    let alt = format!(
        "\x1b[?1049h{}\x1b[2;1Halt\x1b[?1049l",
        "alt-output\r\n".repeat(TERMINAL_RENDER_MAX_LINES + 300)
    );
    let buffer = format!("{main}{alt}");
    let restored = render_lines(&buffer);
    assert_eq!(restored.len(), 3, "退出备用屏必须恢复完整主屏窗口");
    let text: Vec<String> = restored
        .iter()
        .map(|spans| spans.iter().map(|span| span.text.as_str()).collect())
        .collect();
    assert_eq!(
        text,
        ["head".to_owned(), "m".repeat(40), "main-tail".to_owned()]
    );
    let during = format!(
        "{main}\x1b[?1049h{}\x1b[2;1Halt",
        "alt-output\r\n".repeat(TERMINAL_RENDER_MAX_LINES + 300)
    );
    assert!(render_lines(&during).len() <= TERMINAL_RENDER_MAX_LINES);
}

#[test]
fn render_restores_main_across_parameterized_and_zero_padded_alternate_screen_modes() {
    let main = format!("head\n{}\nmain-tail", "m".repeat(40));
    let alt_output = "alt-output\r\n".repeat(TERMINAL_RENDER_MAX_LINES + 300);
    for (enter, exit) in [
        ("\x1b[?1;1049h", "\x1b[?1;1049l"),
        ("\x1b[?1;1047h", "\x1b[?1;1047l"),
        ("\x1b[?01049h", "\x1b[?01049l"),
    ] {
        let buffer = format!("{main}{enter}{alt_output}\x1b[2;1Halt{exit}");
        let restored = render_lines(&buffer);
        let text: Vec<String> = restored
            .iter()
            .map(|spans| spans.iter().map(|span| span.text.as_str()).collect())
            .collect();
        assert_eq!(
            text,
            ["head".to_owned(), "m".repeat(40), "main-tail".to_owned()],
            "{enter} / {exit}"
        );
    }
}

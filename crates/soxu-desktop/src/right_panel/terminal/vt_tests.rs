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
            underline: true,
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
        "38;5;49",
        "48;2;0;24;107",
        "58;5;40",
    ] {
        assert_eq!(
            parse_document(&format!("{styled}A\x1b[{params}mB")),
            expected,
            "SGR {params}"
        );
    }
    assert_eq!(
        parse_document(&format!("{styled}A\x1b[48;5;107;24mB")),
        parse_document(&format!("{styled}A\x1b[24mB"))
    );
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

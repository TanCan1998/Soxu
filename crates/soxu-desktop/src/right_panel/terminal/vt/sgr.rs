//! SGR 样式解析：16 色、256 色、24-bit 真彩色与文字属性。

use super::TermColor;

/// 当前绘图样式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Style {
    pub(super) color: TermColor,
    pub(super) bg: Option<TermColor>,
    pub(super) bold: bool,
    pub(super) dim: bool,
    pub(super) italic: bool,
    pub(super) underline: bool,
    pub(super) inverse: bool,
    pub(super) strikethrough: bool,
}

/// 一个 SGR 参数组：分号分隔组，组内冒号分隔子参数。
type Group = Vec<Option<u32>>;

fn parse_groups(body: &str) -> Option<Vec<Group>> {
    if body
        .chars()
        .any(|ch| !(ch.is_ascii_digit() || ch == ';' || ch == ':'))
    {
        return None;
    }
    let mut groups = Vec::new();
    for raw in body.split(';') {
        let mut group = Vec::new();
        for sub in raw.split(':') {
            if sub.is_empty() {
                group.push(None);
            } else {
                group.push(Some(sub.parse::<u32>().ok()?));
            }
        }
        groups.push(group);
    }
    Some(groups)
}

fn group_value(group: &Group) -> u32 {
    // 普通参数中空槽按 0 处理（与终端惯例一致）；冒号组不会走这里处理普通样式。
    group.first().copied().flatten().unwrap_or(0)
}

fn apply_extended_color(target: &mut Option<TermColor>, mode: u32, args: &[Option<u32>]) {
    match mode {
        5 => {
            if let Some(Some(index)) = args.first()
                && *index <= 255
            {
                *target = Some(TermColor::Indexed(u8::try_from(*index).unwrap_or(0)));
            }
        }
        2 => {
            if args.len() >= 3
                && let (Some(r), Some(g), Some(b)) = (args[0], args[1], args[2])
            {
                *target = Some(TermColor::Rgb24(
                    u8::try_from(r.min(255)).unwrap_or(255),
                    u8::try_from(g.min(255)).unwrap_or(255),
                    u8::try_from(b.min(255)).unwrap_or(255),
                ));
            }
        }
        _ => {}
    }
}

fn apply_colon_extended(style: &mut Style, code: u32, group: &Group) -> bool {
    let Some(mode) = group.get(1).copied().flatten() else {
        return true;
    };
    let rest = group.get(2..).unwrap_or(&[]);
    match code {
        38 | 48 => {
            let mut color = None;
            match mode {
                5 => apply_extended_color(&mut color, 5, rest),
                2 => {
                    // 真彩色冒号格式可带一个省略的 colorspace 子参数（`38:2::r:g:b`）。
                    let rgb = if rest.len() >= 4 && rest[0].is_none() {
                        &rest[1..]
                    } else {
                        rest
                    };
                    apply_extended_color(&mut color, 2, rgb);
                }
                _ => {}
            }
            if let Some(color) = color {
                if code == 38 {
                    style.color = color;
                } else {
                    style.bg = Some(color);
                }
            }
            true
        }
        // 下划线颜色（58）只消费参数，不在当前终端渲染范围。
        58 => true,
        _ => false,
    }
}

/// 应用一条 SGR 参数串；非法参数整条忽略，不破坏后续文本。
/// 返回参数是否成功解析（调用方据此保持既有“有效 CSI 才建立行”的行为）。
pub(super) fn apply(body: &str, style: &mut Style) -> bool {
    let Some(groups) = parse_groups(body) else {
        return false;
    };
    let mut index = 0;
    while index < groups.len() {
        let group = &groups[index];
        if group.len() == 1 {
            let code = group_value(group);
            match code {
                0 => *style = Style::default(),
                1 => style.bold = true,
                2 => style.dim = true,
                3 => style.italic = true,
                4 => style.underline = true,
                7 => style.inverse = true,
                9 => style.strikethrough = true,
                22 => {
                    style.bold = false;
                    style.dim = false;
                }
                23 => style.italic = false,
                24 => style.underline = false,
                27 => style.inverse = false,
                29 => style.strikethrough = false,
                30..=37 => style.color = basic_code(code - 30),
                38 | 48 => {
                    let Some(mode) = groups.get(index + 1).and_then(|group| {
                        if group.len() == 1 {
                            group.first().copied().flatten()
                        } else {
                            None
                        }
                    }) else {
                        index += 1;
                        continue;
                    };
                    let take = if mode == 5 {
                        2
                    } else if mode == 2 {
                        4
                    } else {
                        0
                    };
                    let end = (index + 1 + take).min(groups.len());
                    let args: Vec<Option<u32>> = groups[index + 2..end]
                        .iter()
                        .map(|group| if group.len() == 1 { group[0] } else { None })
                        .collect();
                    let mut target = if code == 38 {
                        Some(style.color)
                    } else {
                        style.bg
                    };
                    apply_extended_color(&mut target, mode, &args);
                    if code == 38 {
                        if let Some(color) = target {
                            style.color = color;
                        }
                    } else {
                        style.bg = target;
                    }
                    index = end.saturating_sub(1);
                }
                39 => style.color = TermColor::Default,
                40..=47 => style.bg = Some(basic_code(code - 40)),
                49 => style.bg = None,
                58 => {
                    // 跳过 underline color 的参数，不误当作独立样式。
                    let mode = groups
                        .get(index + 1)
                        .and_then(|group| group.first().copied().flatten());
                    let take = match mode {
                        Some(5) => 2,
                        Some(2) => 4,
                        _ => 0,
                    };
                    index = (index + take).min(groups.len().saturating_sub(1));
                }
                90..=97 => style.color = bright_code(code - 90),
                100..=107 => style.bg = Some(bright_code(code - 100)),
                _ => {}
            }
        } else {
            let code = group_value(group);
            if !apply_colon_extended(style, code, group) {
                // 其他冒号子参数（如 `4:0`）安全忽略，不影响既有样式。
            }
        }
        index += 1;
    }
    true
}

const fn basic_code(offset: u32) -> TermColor {
    match offset {
        0 => TermColor::Black,
        1 => TermColor::Red,
        2 => TermColor::Green,
        3 => TermColor::Yellow,
        4 => TermColor::Blue,
        5 => TermColor::Magenta,
        6 => TermColor::Cyan,
        _ => TermColor::White,
    }
}

const fn bright_code(offset: u32) -> TermColor {
    match offset {
        0 => TermColor::BrightBlack,
        1 => TermColor::BrightRed,
        2 => TermColor::BrightGreen,
        3 => TermColor::BrightYellow,
        4 => TermColor::BrightBlue,
        5 => TermColor::BrightMagenta,
        6 => TermColor::BrightCyan,
        _ => TermColor::BrightWhite,
    }
}

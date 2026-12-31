//! 受控均衡换行：为固定宽度的短说明文案生成语义均衡的断行。
//!
//! GPUI 的默认自动换行只做贪心填充，最后一行可能只剩一个汉字（如
//! 「…保障对比 / 度」）。这里的折行器按实测文本宽度把超宽文案拆成尽量均衡的
//! 若干行，并遵守两条排版约束：
//!
//! - 拉丁词保持完整，只在空格或标点后折行；中文优先在标点后折行；
//! - 多行时不允许末行只剩一个孤字/极短残行（除非原文本身只有一个单元）。
//!
//! 只负责计算断行文本，不参与渲染；调用方把每个返回行作为独立子节点渲染并
//! 按需附上调试选择器，即可做逐行几何断言。

/// 宽松断行罚分：在未以标点/空格结尾的中文单元后折行时，按可用宽度的平方
/// 比例计入代价，让有标点可断的文案优先在标点后折行。
const HARD_BREAK_PENALTY_RATIO: f32 = 0.30;
/// 末行孤字阈值：末行宽度不足可用宽度的该比例时视为残行并重罚。
const ORPHAN_LINE_RATIO: f32 = 0.30;
/// 末行残行罚分倍数（相对可用宽度平方），足够大以确保只在无其他可行断法时出现。
const ORPHAN_PENALTY_FACTOR: f32 = 4.0;

struct RawToken {
    /// 原始片段（可能带尾随空白）。
    text: String,
    /// 该片段之后是否允许优先折行（空白或标点处）。
    soft: bool,
}

struct Token {
    text: String,
    /// 含尾随空白的宽度（非末行累加用）。
    full_width: f32,
    /// 去掉尾随空白的宽度（末行实际显示的宽度）。
    trimmed_width: f32,
    soft: bool,
}

fn is_closing_punct(ch: char) -> bool {
    matches!(
        ch,
        ',' | '.'
            | ';'
            | ':'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '，'
            | '。'
            | '、'
            | '；'
            | '：'
            | '！'
            | '？'
            | '）'
            | '】'
            | '》'
            | '」'
            | '』'
            | '〕'
            | '〉'
            | '”'
            | '’'
            | '…'
            | '—'
    )
}

fn is_opening_punct(ch: char) -> bool {
    matches!(
        ch,
        '(' | '[' | '{' | '（' | '【' | '《' | '「' | '『' | '〔' | '〈' | '“' | '‘'
    )
}

/// 可组成拉丁词/数字/标识符片段的字符：词内不折行。
fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric()
        || matches!(
            ch,
            '_' | '-' | '+' | '/' | '=' | '&' | '@' | '#' | '%' | '\''
        )
}

fn tokenize(paragraph: &str) -> Vec<RawToken> {
    let mut tokens: Vec<RawToken> = Vec::new();
    let mut prefix = String::new();
    let mut chars = paragraph.chars().peekable();
    let consume_trailing_ws =
        |chars: &mut std::iter::Peekable<std::str::Chars<'_>>, text: &mut String| -> bool {
            let mut saw = false;
            while let Some(next) = chars.peek().copied() {
                if next.is_whitespace() {
                    text.push(next);
                    chars.next();
                    saw = true;
                } else {
                    break;
                }
            }
            saw
        };
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            if let Some(last) = tokens.last_mut() {
                last.text.push(' ');
                last.soft = true;
            }
            continue;
        }
        if is_opening_punct(ch) {
            prefix.push(ch);
            continue;
        }
        if is_word_char(ch) {
            let mut text = std::mem::take(&mut prefix);
            text.push(ch);
            while let Some(next) = chars.peek().copied() {
                if is_word_char(next) {
                    text.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            while let Some(next) = chars.peek().copied() {
                if is_closing_punct(next) {
                    text.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
            let trailing_ws = consume_trailing_ws(&mut chars, &mut text);
            let soft = trailing_ws || text.trim_end().chars().last().is_some_and(is_closing_punct);
            tokens.push(RawToken { text, soft });
            continue;
        }
        if is_closing_punct(ch) {
            if let Some(last) = tokens.last_mut() {
                last.text.push(ch);
                last.soft = true;
            } else {
                let mut text = std::mem::take(&mut prefix);
                text.push(ch);
                let _ = consume_trailing_ws(&mut chars, &mut text);
                tokens.push(RawToken { text, soft: true });
            }
            continue;
        }
        // 中日韩文字与其他字符：逐字成段；左括号等前缀标点并入本段。
        let mut text = std::mem::take(&mut prefix);
        text.push(ch);
        let trailing_ws = consume_trailing_ws(&mut chars, &mut text);
        tokens.push(RawToken {
            text,
            soft: trailing_ws,
        });
    }
    if !prefix.is_empty() {
        tokens.push(RawToken {
            text: prefix,
            soft: false,
        });
    }
    tokens
}

fn build_tokens(
    raw: Vec<RawToken>,
    max_width: f32,
    measure: &mut dyn FnMut(&str) -> f32,
) -> Vec<Token> {
    let mut tokens = Vec::new();
    for raw in raw {
        let trimmed = raw.text.trim_end();
        let trimmed_width = measure(trimmed);
        let char_count = trimmed.chars().count();
        if char_count > 1 && trimmed_width > max_width {
            // 单个词本身超过可用宽度（如长路径）：退化为逐字拆分，保证每行不溢出。
            let suffix = &raw.text[trimmed.len()..];
            let suffix_width = if suffix.is_empty() {
                0.0
            } else {
                measure(suffix)
            };
            let mut chars = trimmed.chars().peekable();
            while let Some(ch) = chars.next() {
                let is_last = chars.peek().is_none();
                let mut piece = String::new();
                piece.push(ch);
                let trimmed_width = measure(&piece);
                let mut soft = is_closing_punct(ch);
                let full_width = if is_last {
                    piece.push_str(suffix);
                    soft = raw.soft;
                    trimmed_width + suffix_width
                } else {
                    trimmed_width
                };
                tokens.push(Token {
                    text: piece,
                    full_width,
                    trimmed_width,
                    soft,
                });
            }
            continue;
        }
        let full_width = if raw.text.len() == trimmed.len() {
            trimmed_width
        } else {
            trimmed_width + measure(&raw.text[trimmed.len()..])
        };
        tokens.push(Token {
            text: raw.text,
            full_width,
            trimmed_width,
            soft: raw.soft,
        });
    }
    tokens
}

fn greedy_lines(tokens: &[Token], max_width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut start = 0usize;
    while start < tokens.len() {
        let mut end = start + 1;
        while end < tokens.len() && line_width(tokens, start, end + 1) <= max_width {
            end += 1;
        }
        lines.push(join_line(tokens, start, end));
        start = end;
    }
    lines
}

fn join_line(tokens: &[Token], start: usize, end: usize) -> String {
    let mut text = String::new();
    for token in &tokens[start..end] {
        text.push_str(&token.text);
    }
    text.trim_end().to_owned()
}

fn line_width(tokens: &[Token], start: usize, end: usize) -> f32 {
    let mut width = 0.0;
    for token in &tokens[start..end.saturating_sub(1)] {
        width += token.full_width;
    }
    if end > start
        && let Some(last) = tokens.get(end - 1)
    {
        width += last.trimmed_width;
    }
    width
}

fn wrap_paragraph(
    paragraph: &str,
    max_width: f32,
    measure: &mut dyn FnMut(&str) -> f32,
) -> Vec<String> {
    let raw = tokenize(paragraph);
    if raw.is_empty() {
        return Vec::new();
    }
    let tokens = build_tokens(raw, max_width, measure);
    let n = tokens.len();
    if line_width(&tokens, 0, n) <= max_width {
        return vec![join_line(&tokens, 0, n)];
    }

    // 贪心求最少行数。
    let mut line_count = 0usize;
    let mut start = 0usize;
    while start < n {
        let mut end = start + 1;
        while end < n && line_width(&tokens, start, end + 1) <= max_width {
            end += 1;
        }
        start = end;
        line_count += 1;
    }

    let hard_penalty = (max_width * HARD_BREAK_PENALTY_RATIO).powi(2);
    let orphan_min = max_width * ORPHAN_LINE_RATIO;
    let orphan_penalty = max_width * max_width * ORPHAN_PENALTY_FACTOR;
    let mut dp = vec![vec![f32::INFINITY; n + 1]; line_count + 1];
    let mut prev = vec![vec![usize::MAX; n + 1]; line_count + 1];
    dp[0][0] = 0.0;
    for line in 1..=line_count {
        for end in line..=n {
            for begin in (line - 1)..end {
                let previous = dp[line - 1][begin];
                if !previous.is_finite() {
                    continue;
                }
                let width = line_width(&tokens, begin, end);
                if width > max_width + 0.01 {
                    continue;
                }
                let mut cost = width * width;
                if end < n && !tokens.get(end - 1).is_some_and(|token| token.soft) {
                    cost += hard_penalty;
                }
                if line == line_count && line_count > 1 && width < orphan_min {
                    cost += orphan_penalty;
                }
                let total = previous + cost;
                if total < dp[line][end] {
                    dp[line][end] = total;
                    prev[line][end] = begin;
                }
            }
        }
    }
    if !dp[line_count][n].is_finite() {
        return greedy_lines(&tokens, max_width);
    }
    let mut lines = Vec::with_capacity(line_count);
    let mut end = n;
    for line in (1..=line_count).rev() {
        let begin = prev[line][end];
        if begin == usize::MAX {
            return greedy_lines(&tokens, max_width);
        }
        lines.push(join_line(&tokens, begin, end));
        end = begin;
    }
    lines.reverse();
    lines
}

/// 将文本按可用宽度折成尽量均衡的行。
///
/// - 整段可在 `max_width` 内放下时原样返回单行；
/// - 超宽时按最少行数分配，尽量让每行宽度接近，并优先在标点/空格后折行；
/// - 多行时避免末行只剩孤字或极短残行；
/// - 原文中的 `\n` 视为强制分段，各段独立折行。
pub fn balanced_lines(
    text: &str,
    max_width: f32,
    measure: &mut dyn FnMut(&str) -> f32,
) -> Vec<String> {
    if !max_width.is_finite() || max_width <= 0.0 {
        return text
            .split('\n')
            .map(|paragraph| paragraph.trim_end().to_owned())
            .collect();
    }
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        lines.extend(wrap_paragraph(paragraph, max_width, measure));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 固定宽度模型：CJK 与全角标点 10px，ASCII 可见字符 5px，空格 2.5px。
    fn mock_measure(line: &str) -> f32 {
        line.chars()
            .map(|ch| {
                if ch.is_whitespace() {
                    2.5
                } else if ch.is_ascii() {
                    5.0
                } else {
                    10.0
                }
            })
            .sum()
    }

    fn wrap(text: &str, max_width: f32) -> Vec<String> {
        let mut measure = mock_measure;
        balanced_lines(text, max_width, &mut measure)
    }

    #[test]
    fn fitting_text_stays_on_one_line() {
        let text = "关闭窗口材质，保持零间隙纯色画布";
        assert_eq!(wrap(text, 200.0), vec![text.to_owned()]);
    }

    #[test]
    fn punctuation_break_is_preferred_over_orphan_wrap() {
        // 17 字 × 10px = 170px，宽度 160px 时只能两行；贪心会折成 16+1 孤字「度」。
        let text = "亚克力模糊，自动增厚纸面保障对比度";
        let lines = wrap(text, 160.0);
        assert_eq!(
            lines,
            vec![
                "亚克力模糊，".to_owned(),
                "自动增厚纸面保障对比度".to_owned()
            ]
        );
        assert!(lines.iter().all(|line| mock_measure(line) <= 160.0));
    }

    #[test]
    fn just_overfilled_line_balances_instead_of_single_trailing_char() {
        // 无标点，11 字宽 110px，可用 100px：应折成 6+5，而不是 10+1。
        let text = "一二三四五六七八九十甲";
        let lines = wrap(text, 100.0);
        assert_eq!(lines.len(), 2);
        let last = lines.last().map(|line| line.chars().count()).unwrap_or(0);
        assert!(last >= 5, "末行不得只剩孤字：{lines:?}");
    }

    #[test]
    fn latin_words_break_at_spaces_and_avoid_short_last_line() {
        let text = "Acrylic blur with denser paper surfaces for contrast";
        let lines = wrap(text, 170.0);
        assert!(lines.len() >= 2, "长英文说明必须折行：{lines:?}");
        assert!(lines.iter().all(|line| mock_measure(line) <= 170.0));
        assert!(
            lines
                .iter()
                .all(|line| !line.starts_with(' ') && !line.ends_with(' ')),
            "行首行尾不得残留空白：{lines:?}"
        );
        let last = lines.last().map(String::as_str).unwrap_or("");
        assert!(
            last.split_whitespace().count() >= 2,
            "英文末行不得只剩孤词：{lines:?}"
        );
    }

    #[test]
    fn mixed_latin_and_cjk_prefers_comma_break() {
        // 「Windows 11 Mica Alt，」约 105px + 9 个汉字 90px > 180px，逗号后折行最均衡。
        let text = "Windows 11 Mica Alt，多标签工作台默认推荐";
        let lines = wrap(text, 180.0);
        assert_eq!(
            lines,
            vec![
                "Windows 11 Mica Alt，".to_owned(),
                "多标签工作台默认推荐".to_owned()
            ]
        );
    }

    #[test]
    fn overlong_word_is_split_without_overflow() {
        let text = "https://example.com/very/long/path";
        let lines = wrap(text, 60.0);
        assert!(lines.len() > 1);
        assert!(
            lines.iter().all(|line| mock_measure(line) <= 60.0),
            "超长词拆分后每行仍不得超过可用宽度：{lines:?}"
        );
        assert_eq!(lines.concat(), text);
    }
}

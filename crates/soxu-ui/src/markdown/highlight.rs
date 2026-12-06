//! 代码高亮：把源码切成 [`CodeSpan`] 行，复用 `CodeView` 的 14 色语义令牌。

use crate::components::{CodeRole, CodeSpan};

const KEYWORDS: &[&str] = &[
    "as",
    "async",
    "await",
    "break",
    "const",
    "continue",
    "crate",
    "dyn",
    "else",
    "enum",
    "extern",
    "false",
    "fn",
    "for",
    "if",
    "impl",
    "in",
    "let",
    "loop",
    "match",
    "mod",
    "move",
    "mut",
    "pub",
    "ref",
    "return",
    "self",
    "Self",
    "static",
    "struct",
    "super",
    "trait",
    "true",
    "type",
    "unsafe",
    "use",
    "where",
    "while",
    "class",
    "def",
    "export",
    "from",
    "function",
    "import",
    "interface",
    "new",
    "package",
    "private",
    "protected",
    "public",
    "this",
    "throw",
    "try",
    "var",
    "void",
    "null",
    "undefined",
    "None",
    "Some",
    "Ok",
    "Err",
];

/// 按语言标签高亮整段代码；未知语言退化为纯文本。
pub fn highlight(language: Option<&str>, code: &str) -> Vec<Vec<CodeSpan>> {
    let known = matches!(
        language.map(str::to_ascii_lowercase).as_deref(),
        Some("rust" | "rs" | "ts" | "tsx" | "js" | "jsx" | "json" | "toml" | "python" | "py")
    );
    let hash_comments = matches!(
        language.map(str::to_ascii_lowercase).as_deref(),
        Some("python" | "py" | "sh" | "bash" | "shell" | "yaml" | "yml" | "toml" | "ruby")
    );
    code.lines()
        .map(|line| {
            if known {
                tokenize(line, hash_comments)
            } else {
                vec![CodeSpan::new(line.to_string(), CodeRole::Plain)]
            }
        })
        .collect()
}

fn tokenize(line: &str, hash_comments: bool) -> Vec<CodeSpan> {
    let bytes: Vec<char> = line.chars().collect();
    let mut spans: Vec<CodeSpan> = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let ch = bytes[index];
        if ch.is_whitespace() {
            let start = index;
            while index < bytes.len() && bytes[index].is_whitespace() {
                index += 1;
            }
            push(&mut spans, collect(&bytes[start..index]), CodeRole::Plain);
            continue;
        }
        if ch == '/' && bytes.get(index + 1) == Some(&'/')
            || ch == '#' && hash_comments && is_shebang_or_line_comment(&bytes, index)
        {
            push(&mut spans, collect(&bytes[index..]), CodeRole::Comment);
            break;
        }
        if ch == '"' || ch == '\'' || ch == '`' {
            let quote = ch;
            let start = index;
            index += 1;
            while index < bytes.len() {
                let current = bytes[index];
                index += 1;
                if current == '\\' {
                    index += 1;
                } else if current == quote {
                    break;
                }
            }
            push(
                &mut spans,
                collect(&bytes[start..index.min(bytes.len())]),
                CodeRole::String,
            );
            continue;
        }
        if ch.is_ascii_digit() {
            let start = index;
            while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == '.') {
                index += 1;
            }
            push(&mut spans, collect(&bytes[start..index]), CodeRole::Number);
            continue;
        }
        if ch.is_alphanumeric() || ch == '_' {
            let start = index;
            while index < bytes.len() && (bytes[index].is_alphanumeric() || bytes[index] == '_') {
                index += 1;
            }
            let word = collect(&bytes[start..index]);
            let role = if KEYWORDS.contains(&word.as_str()) {
                CodeRole::Keyword
            } else if bytes.get(index) == Some(&'!') {
                CodeRole::Macro
            } else if bytes.get(index) == Some(&'(') {
                CodeRole::Function
            } else if word.chars().next().is_some_and(char::is_uppercase) {
                CodeRole::Type
            } else {
                CodeRole::Plain
            };
            push(&mut spans, word, role);
            continue;
        }
        push(
            &mut spans,
            collect(&bytes[index..index + 1]),
            CodeRole::Operator,
        );
        index += 1;
    }
    spans
}

/// 行注释起点的严格判定：`#` 只有出现在「行首或前导全为空白」时才是注释。
///
/// 这样 `C#`、`#[derive(..)]`、`#123` 这类行内 `#` 不会被误判为注释（P2-3）。
fn is_shebang_or_line_comment(chars: &[char], index: usize) -> bool {
    if chars.get(index) != Some(&'#') {
        return false;
    }
    // 仅有 `#` 后续无内容时不算注释。
    if chars.len() <= index + 1 {
        return false;
    }
    chars
        .get(..index)
        .is_none_or(|prefix| prefix.iter().all(|ch| ch.is_whitespace()))
}

fn collect(chars: &[char]) -> String {
    chars.iter().collect()
}

fn push(spans: &mut Vec<CodeSpan>, text: String, role: CodeRole) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = spans.last_mut()
        && last.role == role
    {
        last.text = format!("{}{}", last.text, text).into();
        return;
    }
    spans.push(CodeSpan::new(text, role));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rust_keywords_strings_and_numbers_are_classified() {
        let lines = highlight(Some("rust"), "fn main() { let x = \"hi\"; let n = 42; }");
        let spans = &lines[0];
        assert!(spans.iter().any(|span| span.role == CodeRole::Keyword));
        assert!(spans.iter().any(|span| span.role == CodeRole::Function));
        assert!(spans.iter().any(|span| span.role == CodeRole::String));
        assert!(spans.iter().any(|span| span.role == CodeRole::Number));
    }

    #[test]
    fn comments_consume_the_rest_of_the_line_and_unknown_languages_stay_plain() {
        let lines = highlight(Some("rust"), "let a = 1; // 注释 😀");
        assert_eq!(
            lines[0].last().map(|span| span.role),
            Some(CodeRole::Comment)
        );
        assert!(lines[0].last().is_some_and(|span| span.text.contains("😀")));
        let plain = highlight(Some("brainfuck"), "+++");
        assert_eq!(plain[0], vec![CodeSpan::new("+++", CodeRole::Plain)]);
    }

    #[test]
    fn empty_code_yields_no_lines() {
        assert!(highlight(Some("rust"), "").is_empty());
    }

    #[test]
    fn inline_hash_is_not_treated_as_a_comment() {
        for source in ["let lang = \"C#\";", "#[derive(Debug)]", "let n = #123;"] {
            let lines = highlight(Some("rust"), source);
            assert!(
                lines[0].iter().all(|span| span.role != CodeRole::Comment),
                "行内 `#` 不得被当成注释：{source}"
            );
        }
        let comment = highlight(Some("python"), "  # 行首注释");
        assert_eq!(
            comment[0].last().map(|span| span.role),
            Some(CodeRole::Comment),
            "行首（允许前导空白）的 `#` 仍是注释"
        );
        let shebang = highlight(Some("python"), "#!usr/bin/env python");
        assert_eq!(
            shebang[0].last().map(|span| span.role),
            Some(CodeRole::Comment)
        );
    }
}

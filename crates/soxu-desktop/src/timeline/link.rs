//! Markdown 链接解析：外部 URL 安全分类与工作区 `path[:line[:col]]` 引用归一化。

use crate::right_panel::normalize_link_path;

/// 解析后的工作区文件链接。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLink {
    /// 归一化后的仓库相对路径。
    pub path: String,
    /// 可选行号。
    pub line: Option<u32>,
    /// 可选列号。
    pub column: Option<u32>,
}

/// 链接分类结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// `http(s)://`、`mailto:` 等外部链接（不在应用内打开）。
    External,
    /// 工作区文件引用。
    File(FileLink),
    /// 无法识别或越界的非法目标（忽略并回退为无操作）。
    Unsupported,
}

/// 解析 Markdown 链接目标；永不 panic，不发起任何 I/O。
pub fn parse_link(target: &str) -> LinkTarget {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return LinkTarget::Unsupported;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("mailto:")
        || lower.starts_with("tel:")
    {
        return LinkTarget::External;
    }
    if lower.starts_with("www.") || trimmed.starts_with("//") {
        return LinkTarget::External;
    }
    let raw = trimmed.strip_prefix("file://").unwrap_or(trimmed);
    let (base, line, column) = split_location(raw);
    let Some(path) = normalize_link_path(base) else {
        return LinkTarget::Unsupported;
    };
    LinkTarget::File(FileLink { path, line, column })
}

fn split_location(raw: &str) -> (&str, Option<u32>, Option<u32>) {
    let Some((head, tail)) = raw.rsplit_once(':') else {
        return (raw, None, None);
    };
    let Some(last) = decimal(tail) else {
        return (raw, None, None);
    };
    if let Some((head2, tail2)) = head.rsplit_once(':')
        && let Some(line) = decimal(tail2)
    {
        return (head2, Some(line), Some(last));
    }
    (head, Some(last), None)
}

fn decimal(raw: &str) -> Option<u32> {
    (!raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| raw.parse::<u32>().ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_links_are_classified_without_panicking() {
        assert_eq!(parse_link("https://example.com/x"), LinkTarget::External);
        assert_eq!(parse_link("  HTTP://EXAMPLE.COM"), LinkTarget::External);
        assert_eq!(parse_link("mailto:a@b.c"), LinkTarget::External);
        assert_eq!(parse_link(""), LinkTarget::Unsupported);
    }

    #[test]
    fn workspace_file_links_keep_line_and_column() {
        assert_eq!(
            parse_link("crates/soxu-ui/src/lib.rs:42"),
            LinkTarget::File(FileLink {
                path: "crates/soxu-ui/src/lib.rs".into(),
                line: Some(42),
                column: None,
            })
        );
        assert_eq!(
            parse_link("src\\main.rs:7:12"),
            LinkTarget::File(FileLink {
                path: "src/main.rs".into(),
                line: Some(7),
                column: Some(12),
            })
        );
        assert_eq!(parse_link("../escape.rs"), LinkTarget::Unsupported);
    }
}

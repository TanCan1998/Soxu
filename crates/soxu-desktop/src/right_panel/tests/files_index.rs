//! 词法路径归一化与文件快照回归。

use crate::right_panel::files::index::{FileIndex, normalize_link_path, strip_location_suffix};

/// 位置后缀剥离：单行号、行:列、以及不该剥离的普通文件名。
#[test]
fn strips_location_suffix_only_when_numeric() {
    assert_eq!(
        strip_location_suffix("crates/soxu-core/src/lib.rs:42"),
        "crates/soxu-core/src/lib.rs"
    );
    assert_eq!(
        strip_location_suffix("crates/soxu-core/src/lib.rs:42:7"),
        "crates/soxu-core/src/lib.rs"
    );
    assert_eq!(strip_location_suffix("notes:a:1b"), "notes:a:1b");
    assert_eq!(strip_location_suffix("README.md"), "README.md");
    assert_eq!(strip_location_suffix("weird:"), "weird:");
}

/// 归一化：反斜杠、`file://`、`.` 段都被收敛。
#[test]
fn normalizes_lexically() {
    assert_eq!(
        normalize_link_path("  crates\\soxu-desktop\\src\\shell.rs:12  ").as_deref(),
        Some("crates/soxu-desktop/src/shell.rs")
    );
    assert_eq!(
        normalize_link_path("file:///repo/./src/./lib.rs").as_deref(),
        Some("repo/src/lib.rs")
    );
}

/// 越界逃逸与空输入一律拒绝（纯词法，不探测文件系统）。
#[test]
fn rejects_escapes_and_empty_inputs() {
    assert_eq!(normalize_link_path("../../etc/passwd"), None);
    assert_eq!(normalize_link_path("src/../../escape.rs"), None);
    assert_eq!(normalize_link_path(""), None);
    assert_eq!(normalize_link_path("   "), None);
    assert_eq!(normalize_link_path("./"), None);

    // 根内回退是合法归一化。
    assert_eq!(
        normalize_link_path("src/../lib.rs").as_deref(),
        Some("lib.rs")
    );
}

/// 快照去重升序，过滤保持大小写不敏感子串语义。
#[test]
fn index_dedups_sorts_and_filters() {
    let index = FileIndex::new(["src/b.rs", "src/a.rs", "src/a.rs", "docs/guide.md"]);
    assert_eq!(index.len(), 3);
    assert_eq!(
        index.paths(),
        &[
            "docs/guide.md".to_string(),
            "src/a.rs".to_string(),
            "src/b.rs".to_string()
        ]
    );

    assert_eq!(index.filter("SRC/"), vec!["src/a.rs", "src/b.rs"]);
    assert_eq!(
        index.filter(""),
        vec!["docs/guide.md", "src/a.rs", "src/b.rs"]
    );
    assert!(index.filter("zzz").is_empty());
    assert!(index.is_filtered_empty("zzz"));
    assert!(!index.is_filtered_empty(""));
}

/// 空快照是空态而非「过滤无结果」态（两者渲染文案不同）。
#[test]
fn empty_index_is_not_filtered_empty() {
    let index = FileIndex::new(Vec::<String>::new());
    assert!(index.is_empty());
    assert!(!index.is_filtered_empty("anything"));
}

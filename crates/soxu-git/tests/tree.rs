#![cfg(any(target_os = "linux", windows))]

//! Issue #311：工作区文件清单（基于 Git 索引的有界枚举）。
//!
//! 覆盖口径：tracked / untracked / ignored 三态分离、`ignored` 默认关闭、符号链接与
//! 子模块只标记不展开、目录前缀惰性展开、条目/深度预算显式登记、以及全程零写入。

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use soxu_git::{
    GitProbe, MAX_TREE_DEPTH, MAX_TREE_ENTRIES, MAX_TREE_PATH_BYTES, TreeEntryKind, TreeError,
    TreeIncomplete, TreeRequest, TreeResult,
};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    dir: PathBuf,
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let base = fs::canonicalize(std::env::temp_dir()).expect("临时目录");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("时钟")
            .as_nanos();
        let dir = base.join(format!(
            "soxu-tree-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).expect("夹具目录");
        let root = dir.join("worktree");
        fs::create_dir(&root).expect("工作树目录");
        git(&root, &["init", "--initial-branch=main"]);
        git(&root, &["config", "user.name", "Fixture"]);
        git(&root, &["config", "user.email", "fixture@soxu.invalid"]);
        git(&root, &["config", "core.autocrlf", "false"]);
        Self { dir, root }
    }

    fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let target = self.root.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("夹具目录链");
        }
        fs::write(target, content).expect("写入夹具");
    }

    fn commit(&self) {
        git(&self.root, &["add", "--", "."]);
        git(&self.root, &["commit", "-m", "fixture"]);
    }

    async fn list(&self, request: TreeRequest<'_>) -> TreeResult {
        probe()
            .readonly_workspace_tree(&self.root, &request)
            .await
            .expect("枚举工作区文件")
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn command(root: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new("git");
    cmd.current_dir(root);
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args(["-c", "maintenance.auto=false", "-c", "gc.auto=0"])
        .args(args)
        .output()
        .expect("运行夹具 Git")
}

fn git(root: &Path, args: &[&str]) -> Vec<u8> {
    let out = command(root, args);
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn git_oid(root: &Path, reference: &str) -> String {
    String::from_utf8(git(root, &["rev-parse", reference]))
        .expect("OID 文本")
        .trim()
        .to_owned()
}

fn probe() -> GitProbe {
    GitProbe::discover().expect("可信 Git")
}

fn default_request() -> TreeRequest<'static> {
    TreeRequest {
        directory_prefix: None,
        include_untracked: true,
        include_ignored: false,
        max_entries: MAX_TREE_ENTRIES,
        max_depth: MAX_TREE_DEPTH,
        max_path_bytes: MAX_TREE_PATH_BYTES,
    }
}

fn paths(result: &TreeResult) -> Vec<String> {
    result
        .entries
        .iter()
        .map(|entry| String::from_utf8(entry.path.clone()).expect("UTF-8 路径"))
        .collect()
}

fn snapshot(root: &Path) -> Vec<(PathBuf, Vec<u8>, SystemTime)> {
    fn walk(root: &Path, base: &Path, out: &mut Vec<(PathBuf, Vec<u8>, SystemTime)>) {
        let mut entries = fs::read_dir(root)
            .expect("目录")
            .map(|entry| entry.expect("条目"))
            .collect::<Vec<_>>();
        entries.sort_by_key(fs::DirEntry::path);
        for entry in entries {
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path).expect("元数据");
            if metadata.is_dir() {
                walk(&path, base, out);
            } else {
                out.push((
                    path.strip_prefix(base).expect("相对路径").to_owned(),
                    fs::read(&path).expect("文件字节"),
                    metadata.modified().expect("修改时间"),
                ));
            }
        }
    }
    let mut result = Vec::new();
    walk(root, root, &mut result);
    result
}

/// 三态分离：tracked 默认在、untracked 默认在、ignored 默认不在且开启后仍标记。
#[tokio::test]
async fn tracked_untracked_and_ignored_states_are_separated() {
    let f = Fixture::new();
    f.write(".gitignore", b"cache.me\nbuild/\n");
    f.write("a.txt", b"a");
    f.write("src/main.rs", b"fn main() {}");
    f.commit();
    f.write("untracked.txt", b"u");
    f.write("cache.me", b"ignored");
    f.write("build/out.bin", [0u8, 1]);
    let before = snapshot(&f.root);

    let result = f.list(default_request()).await;
    assert_eq!(snapshot(&f.root), before, "文件清单枚举必须零写入");
    assert_eq!(
        paths(&result),
        vec![
            ".gitignore".to_owned(),
            "a.txt".to_owned(),
            "src/main.rs".to_owned(),
            "untracked.txt".to_owned()
        ]
    );
    assert_eq!(result.total_tracked, 3);
    assert_eq!(result.total_untracked, 1);
    assert_eq!(result.total_ignored, 0);
    assert!(result.incomplete_reason.is_empty(), "{result:?}");
    let untracked = result
        .entries
        .iter()
        .find(|entry| entry.path == b"untracked.txt")
        .expect("未跟踪条目");
    assert!(!untracked.tracked && !untracked.ignored);
    assert_eq!(result.entries[2].depth, 2, "src/main.rs 是二级路径");

    let ignored_on = f
        .list(TreeRequest {
            include_ignored: true,
            ..default_request()
        })
        .await;
    assert!(
        ignored_on
            .entries
            .iter()
            .any(|entry| { entry.path == b"cache.me" && !entry.tracked && entry.ignored })
    );
    assert!(
        ignored_on
            .entries
            .iter()
            .any(|entry| entry.path == b"build/out.bin" && entry.ignored),
        "被忽略目录内的文件也必须逐个标记: {:?}",
        paths(&ignored_on)
    );
    assert_eq!(ignored_on.total_ignored, 2);
    assert_eq!(ignored_on.total_tracked, 3);

    let tracked_only = f
        .list(TreeRequest {
            include_untracked: false,
            ..default_request()
        })
        .await;
    assert_eq!(tracked_only.total_untracked, 0);
    assert!(
        !tracked_only
            .entries
            .iter()
            .any(|e| e.path == b"untracked.txt")
    );
}

/// 符号链接与子模块只标记不展开：不跟随、不递归、不读内容。
#[tokio::test]
async fn symlinks_and_submodules_are_marked_not_expanded() {
    let f = Fixture::new();
    f.write("real.txt", b"real");
    f.commit();
    let head = git_oid(&f.root, "HEAD");
    let blob = String::from_utf8(git(&f.root, &["hash-object", "-w", "real.txt"]))
        .expect("blob 文本")
        .trim()
        .to_owned();
    // 直接写入索引：不依赖平台是否允许创建真实符号链接。
    git(
        &f.root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("120000,{blob},link.txt"),
        ],
    );
    git(
        &f.root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{head},vendor"),
        ],
    );

    let result = f.list(default_request()).await;
    let kinds: Vec<(String, TreeEntryKind)> = result
        .entries
        .iter()
        .map(|entry| {
            (
                String::from_utf8(entry.path.clone()).expect("UTF-8"),
                entry.kind,
            )
        })
        .collect();
    assert!(
        kinds.contains(&("link.txt".to_owned(), TreeEntryKind::Symlink)),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&("vendor".to_owned(), TreeEntryKind::Submodule)),
        "{kinds:?}"
    );
    // 子模块不得递归展开：不存在 vendor/ 下的任何条目。
    assert!(
        !result
            .entries
            .iter()
            .any(|entry| entry.path.starts_with(b"vendor/")),
        "{:?}",
        paths(&result)
    );
    assert!(
        !result
            .entries
            .iter()
            .any(|entry| entry.path.starts_with(b"link.txt/")),
        "{:?}",
        paths(&result)
    );
}

/// 目录前缀承担惰性展开；非法前缀在任何 Git 查询之前就被拒绝。
#[tokio::test]
async fn directory_prefix_scopes_the_listing() {
    let f = Fixture::new();
    f.write("root.txt", b"r");
    f.write("src/main.rs", b"fn main() {}");
    f.write("src/deep/mod.rs", b"mod deep;");
    f.commit();

    let result = f
        .list(TreeRequest {
            directory_prefix: Some("src/"),
            ..default_request()
        })
        .await;
    assert_eq!(result.prefix, b"src/".to_vec());
    assert_eq!(
        paths(&result),
        vec!["src/deep/mod.rs".to_owned(), "src/main.rs".to_owned()]
    );
    assert_eq!(result.total_tracked, 2);

    for invalid in [
        "src",
        "/",
        "../src/",
        "src/../",
        ".git/",
        "src/.git/",
        "nested\\dir/",
    ] {
        let error = probe()
            .readonly_workspace_tree(
                &f.root,
                &TreeRequest {
                    directory_prefix: Some(invalid),
                    ..default_request()
                },
            )
            .await
            .expect_err("非法前缀");
        assert!(
            matches!(error, TreeError::InvalidPrefix),
            "{invalid}: {error:?}"
        );
    }
}

/// 条目与深度预算：显式登记，不静默截断，也不失败。
#[tokio::test]
async fn budgets_are_reported_not_hidden() {
    let f = Fixture::new();
    for index in 0..6u32 {
        f.write(&format!("f{index}.txt"), b"x");
    }
    f.write("a/b/c/deep.txt", b"deep");
    f.commit();

    let limited = f
        .list(TreeRequest {
            max_entries: 3,
            ..default_request()
        })
        .await;
    assert_eq!(limited.entries.len(), 3);
    assert_eq!(limited.total_tracked, 7, "总数按裁剪前统计");
    assert!(
        limited
            .incomplete_reason
            .contains(&TreeIncomplete::EntryBudget),
        "{:?}",
        limited.incomplete_reason
    );

    let shallow = f
        .list(TreeRequest {
            max_depth: 2,
            ..default_request()
        })
        .await;
    assert!(
        shallow
            .incomplete_reason
            .contains(&TreeIncomplete::DepthBudget),
        "{:?}",
        shallow.incomplete_reason
    );
    assert!(
        !shallow
            .entries
            .iter()
            .any(|entry| entry.path == b"a/b/c/deep.txt")
    );

    let narrow = f
        .list(TreeRequest {
            max_path_bytes: 16,
            ..default_request()
        })
        .await;
    assert!(
        narrow
            .incomplete_reason
            .contains(&TreeIncomplete::ByteBudget),
        "{:?}",
        narrow.incomplete_reason
    );

    // 预算必须留在硬上限内，越界即请求错误。
    for request in [
        TreeRequest {
            max_entries: 0,
            ..default_request()
        },
        TreeRequest {
            max_entries: MAX_TREE_ENTRIES + 1,
            ..default_request()
        },
        TreeRequest {
            max_depth: 0,
            ..default_request()
        },
        TreeRequest {
            max_depth: MAX_TREE_DEPTH + 1,
            ..default_request()
        },
        TreeRequest {
            max_path_bytes: MAX_TREE_PATH_BYTES + 1,
            ..default_request()
        },
    ] {
        let error = probe()
            .readonly_workspace_tree(&f.root, &request)
            .await
            .expect_err("越界预算");
        assert!(
            matches!(error, TreeError::InvalidBudget),
            "{request:?}: {error:?}"
        );
    }
}

/// 工作树身份必须与受控根一致，且结果不出现绝对路径或 `.git/**`。
#[tokio::test]
async fn identity_is_the_canonical_worktree_and_paths_are_repo_relative() {
    let f = Fixture::new();
    f.write("a.txt", b"a");
    f.write("dir/b.txt", b"b");
    f.commit();

    let result = f.list(default_request()).await;
    assert_eq!(
        result.worktree.root,
        fs::canonicalize(&f.root).expect("规范化工作树")
    );
    for path in paths(&result) {
        assert!(!path.starts_with('/'), "不得返回绝对路径: {path}");
        assert!(!path.starts_with(".git/"), "不得返回 .git 内条目: {path}");
        assert!(!path.contains(".."), "不得返回越界路径: {path}");
        assert!(!path.contains('\\'), "路径只允许 / 分隔: {path}");
    }
}

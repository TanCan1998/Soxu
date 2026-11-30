//! 工作区文件清单：只从 Git 索引枚举，绝不遍历文件系统。
//!
//! 三条硬约束决定了本模块的形状：
//!
//! 1. **不做目录遍历**：`ls-files` 输出的是 Git 已归一化的仓库相对路径，天然不含
//!    绝对路径、`.git/**` 或 `..`；用 `read_dir`/`walkdir` 则需要自己重建符号链接、
//!    reparse point、保留名与 TOCTOU 防线，且与 Diff 的 index 快照不一致。
//! 2. **不读文件内容、不 stat**：只解析索引记录，`binary`/`size` 这类字段一律不猜。
//! 3. **有界**：条目数、路径总字节、单路径字节与深度都有硬上限；超限显式登记
//!    不完整原因，绝不静默截断，也不把截断结果当成“仓库就这么大”。
//!
//! 安全前置与只读 Diff 同源：配置 `include`/外部 filter/sparse/split index/外部对象库
//! 拒绝、Git 元数据与路径的符号链接与 reparse 拒绝、命令超时与输出预算、布局二次核验，
//! 全部经 [`crate::diff::RepositorySession`] 复用，本模块不另建一套。

use std::path::Path;
use std::time::SystemTime;

#[cfg(test)]
use std::collections::BTreeSet;

use crate::diff::{DiffError, RepositorySession};
use crate::{GitProbe, WorktreeIdentity};

/// 条目数硬上限：超过即登记 `EntryBudget`，不失败。
pub const MAX_TREE_ENTRIES: usize = 20_000;
/// 路径总字节硬上限：小于单命令 16 MiB 输出预算，留出余量。
pub const MAX_TREE_PATH_BYTES: usize = 2 * 1024 * 1024;
/// 深度硬上限：仓库相对深度，顶层文件为 1。
pub const MAX_TREE_DEPTH: u32 = 32;
/// 单条路径字节硬上限：与只读 Diff 的授权路径口径同源。
pub const MAX_TREE_SINGLE_PATH_BYTES: usize = 8 * 1024;
/// 目录前缀字节硬上限：前缀只用于过滤，不接受畸形长串。
const MAX_PREFIX_BYTES: usize = 1024;

const NUL: u8 = 0;
const TAB: u8 = 9;
const SLASH: u8 = b'/';

/// 条目形态：只标记，不展开。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeEntryKind {
    File,
    /// Git 符号链接条目（`120000`）：不跟随、不展开。
    Symlink,
    /// 子模块（`160000`，gitlink）：不递归。
    Submodule,
}

/// 单个条目只描述身份与位置，不携带内容。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeEntry {
    pub path: Vec<u8>,
    pub kind: TreeEntryKind,
    /// 是否来自 Git 索引（`ls-files --stage`）。
    pub tracked: bool,
    /// 是否被 `.gitignore` / `info/exclude` / `core.excludesFile` 排除。
    pub ignored: bool,
    /// 仓库相对深度：顶层文件为 1。
    pub depth: u32,
}

/// 结果范围被收紧的具体原因；任一命中都禁止标注为完整清单。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeIncomplete {
    /// 条目数触及本次上限。
    EntryBudget,
    /// 深度上限裁掉了更深条目。
    DepthBudget,
    /// 路径总字节触及本次上限。
    ByteBudget,
    /// 存在无法安全表示为目标平台原生路径（或非 UTF-8）的条目，已跳过并计数。
    PathNotRepresentable,
}

/// 枚举请求：所有上限只能收紧服务端硬上限。
#[derive(Debug, Clone)]
pub struct TreeRequest<'a> {
    /// 仓库相对目录前缀；`None` 或空串表示根，非空必须以 `/` 结尾。
    pub directory_prefix: Option<&'a str>,
    pub include_untracked: bool,
    pub include_ignored: bool,
    pub max_entries: usize,
    pub max_depth: u32,
    pub max_path_bytes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeResult {
    /// 已校验的工作树身份；调用方可用它核对「结果属于哪个仓库」。
    pub worktree: WorktreeIdentity,
    /// 归一化后的目录前缀（空表示根）。
    pub prefix: Vec<u8>,
    pub entries: Vec<TreeEntry>,
    /// 前缀过滤后、预算裁剪前的匹配条目计数。
    pub total_tracked: usize,
    pub total_untracked: usize,
    pub total_ignored: usize,
    pub incomplete_reason: Vec<TreeIncomplete>,
    pub observed_at: SystemTime,
}

#[derive(Debug, thiserror::Error)]
pub enum TreeError {
    #[error("文件清单请求的目录前缀不合法")]
    InvalidPrefix,
    #[error("文件清单请求的预算参数不合法")]
    InvalidBudget,
    #[error(transparent)]
    Diff(#[from] DiffError),
}

impl From<std::io::Error> for TreeError {
    fn from(error: std::io::Error) -> Self {
        Self::Diff(error.into())
    }
}

impl GitProbe {
    /// 枚举受信任工作区的仓库相对文件清单。
    ///
    /// 只派生 `ls-files` 只读命令：`--stage`（tracked）、`--others --exclude-standard`
    /// （untracked）、`--others --ignored --exclude-standard`（ignored，默认关闭）。
    ///
    /// # Errors
    /// 前缀或预算不合法、工作树不满足只读前提、请求预算耗尽或观察期间仓库漂移时返回错误。
    pub async fn readonly_workspace_tree(
        &self,
        worktree_root: impl AsRef<Path>,
        request: &TreeRequest<'_>,
    ) -> Result<TreeResult, TreeError> {
        let prefix = normalize_prefix(request.directory_prefix)?;
        check_budget(request)?;
        let observed_at = SystemTime::now();
        let mut session = RepositorySession::open(self, worktree_root.as_ref()).await?;
        let index = session.read("ls-files", ["--stage", "-z"]).await?;
        let tracked = parse_index(&index)?;
        let mut untracked = Vec::new();
        if request.include_untracked {
            untracked = parse_paths(
                &session
                    .read("ls-files", ["--others", "--exclude-standard", "-z"])
                    .await?,
            )?;
        }
        let mut ignored = Vec::new();
        if request.include_ignored {
            ignored = parse_paths(
                &session
                    .read(
                        "ls-files",
                        ["--others", "--ignored", "--exclude-standard", "-z"],
                    )
                    .await?,
            )?;
        }
        session.check_deadline()?;

        let mut incomplete_reason: Vec<TreeIncomplete> = Vec::new();
        let mut candidates: Vec<Candidate> = Vec::new();
        for entry in tracked {
            if in_prefix(&entry.path, &prefix) {
                candidates.push(Candidate {
                    path: entry.path,
                    kind: entry.kind,
                    tracked: true,
                    ignored: false,
                });
            }
        }
        let total_tracked = candidates.len();
        for path in untracked {
            if in_prefix(&path, &prefix) {
                candidates.push(Candidate {
                    path,
                    kind: TreeEntryKind::File,
                    tracked: false,
                    ignored: false,
                });
            }
        }
        let total_untracked = candidates.len() - total_tracked;
        for path in ignored {
            if in_prefix(&path, &prefix) {
                candidates.push(Candidate {
                    path,
                    kind: TreeEntryKind::File,
                    tracked: false,
                    ignored: true,
                });
            }
        }
        let total_ignored = candidates.len() - total_tracked - total_untracked;
        candidates.sort_by(|left, right| left.path.cmp(&right.path));

        let mut entries: Vec<TreeEntry> = Vec::new();
        let mut bytes = 0usize;
        for candidate in &candidates {
            let depth = depth_of(&candidate.path);
            if depth > request.max_depth {
                push_once(&mut incomplete_reason, TreeIncomplete::DepthBudget);
                continue;
            }
            if candidate.path.len() > MAX_TREE_SINGLE_PATH_BYTES
                || std::str::from_utf8(&candidate.path).is_err()
                || RepositorySession::native_file_path(&candidate.path).is_err()
            {
                push_once(&mut incomplete_reason, TreeIncomplete::PathNotRepresentable);
                continue;
            }
            if entries.len() >= request.max_entries {
                push_once(&mut incomplete_reason, TreeIncomplete::EntryBudget);
                break;
            }
            if bytes.saturating_add(candidate.path.len()) > request.max_path_bytes {
                push_once(&mut incomplete_reason, TreeIncomplete::ByteBudget);
                break;
            }
            bytes += candidate.path.len();
            entries.push(TreeEntry {
                path: candidate.path.clone(),
                kind: candidate.kind,
                tracked: candidate.tracked,
                ignored: candidate.ignored,
                depth,
            });
        }

        session.check_deadline()?;
        session.verify_unchanged()?;
        Ok(TreeResult {
            worktree: session.identity().clone(),
            prefix,
            entries,
            total_tracked,
            total_untracked,
            total_ignored,
            incomplete_reason,
            observed_at,
        })
    }
}

struct Candidate {
    path: Vec<u8>,
    kind: TreeEntryKind,
    tracked: bool,
    ignored: bool,
}

struct IndexEntry {
    path: Vec<u8>,
    kind: TreeEntryKind,
}

fn push_once(reasons: &mut Vec<TreeIncomplete>, reason: TreeIncomplete) {
    if !reasons.contains(&reason) {
        reasons.push(reason);
    }
}

fn normalize_prefix(raw: Option<&str>) -> Result<Vec<u8>, TreeError> {
    let Some(raw) = raw.filter(|value| !value.is_empty()) else {
        return Ok(Vec::new());
    };
    if raw.len() > MAX_PREFIX_BYTES || !raw.ends_with('/') {
        return Err(TreeError::InvalidPrefix);
    }
    let body = raw.strip_suffix('/').unwrap_or(raw);
    if body.is_empty() {
        return Err(TreeError::InvalidPrefix);
    }
    RepositorySession::native_file_path(body.as_bytes()).map_err(|_| TreeError::InvalidPrefix)?;
    Ok(raw.as_bytes().to_vec())
}

fn check_budget(request: &TreeRequest<'_>) -> Result<(), TreeError> {
    if request.max_entries == 0 || request.max_entries > MAX_TREE_ENTRIES {
        return Err(TreeError::InvalidBudget);
    }
    if request.max_path_bytes == 0 || request.max_path_bytes > MAX_TREE_PATH_BYTES {
        return Err(TreeError::InvalidBudget);
    }
    if request.max_depth == 0 || request.max_depth > MAX_TREE_DEPTH {
        return Err(TreeError::InvalidBudget);
    }
    Ok(())
}

fn in_prefix(path: &[u8], prefix: &[u8]) -> bool {
    prefix.is_empty() || path.starts_with(prefix)
}

fn depth_of(path: &[u8]) -> u32 {
    let separators = path.iter().filter(|byte| **byte == SLASH).count();
    u32::try_from(separators.saturating_add(1)).unwrap_or(u32::MAX)
}

/// 排序集合中紧邻该路径之后、且以 `path/` 开头的条目即其子条目。
///
/// 当前协议只枚举 Git 索引中的文件，因此本函数不与已删除的 `has_children` 字段挂钩；
/// 保留它作为深度计算的可验证辅助，防止以后把“父路径”误当成可展开目录。
#[cfg(test)]
fn has_children(all: &BTreeSet<&[u8]>, path: &[u8]) -> bool {
    let mut start = path.to_vec();
    start.push(SLASH);
    all.range(start.as_slice()..)
        .next()
        .is_some_and(|next| next.starts_with(&start))
}

fn malformed() -> TreeError {
    DiffError::Git(crate::GitError::InvalidMetadata("畸形的 Git 文件清单记录")).into()
}

fn unsupported(detail: &'static str) -> TreeError {
    DiffError::Unsupported(detail).into()
}

fn field<'a>(input: &mut &'a [u8], separator: u8) -> Result<&'a [u8], TreeError> {
    let offset = input
        .iter()
        .position(|byte| *byte == separator)
        .ok_or_else(malformed)?;
    let (value, rest) = input.split_at(offset);
    *input = &rest[1..];
    Ok(value)
}

/// `ls-files --stage -z`：`<mode> SP <oid> SP <stage> TAB <path> NUL`。
///
/// 与 Diff 的索引解析器分开维护：文件清单必须把符号链接与子模块**标记出来**
/// （Diff 侧则拒绝它们），所以不能用同一个“拒绝即错误”的实现。
fn parse_index(mut bytes: &[u8]) -> Result<Vec<IndexEntry>, TreeError> {
    let mut entries = Vec::new();
    while !bytes.is_empty() {
        let mut record = field(&mut bytes, NUL)?;
        let metadata = field(&mut record, TAB)?;
        let mut parts = metadata.split(|byte| *byte == b' ');
        let (Some(mode), Some(object), Some(stage), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(malformed());
        };
        if stage != b"0" {
            return Err(unsupported("冲突索引"));
        }
        if !matches!(object.len(), 40 | 64) || !object.iter().all(u8::is_ascii_hexdigit) {
            return Err(malformed());
        }
        let kind = match mode {
            b"100644" | b"100755" => TreeEntryKind::File,
            b"120000" => TreeEntryKind::Symlink,
            b"160000" => TreeEntryKind::Submodule,
            _ => return Err(malformed()),
        };
        if record.is_empty() {
            return Err(malformed());
        }
        entries.push(IndexEntry {
            path: record.to_vec(),
            kind,
        });
    }
    Ok(entries)
}

/// `ls-files --others [-i] --exclude-standard -z`：裸路径列表。
fn parse_paths(mut bytes: &[u8]) -> Result<Vec<Vec<u8>>, TreeError> {
    let mut paths = Vec::new();
    while !bytes.is_empty() {
        let path = field(&mut bytes, NUL)?;
        if path.is_empty() {
            return Err(malformed());
        }
        paths.push(path.to_vec());
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depth_counts_relative_segments() {
        assert_eq!(depth_of(b"file.txt"), 1);
        assert_eq!(depth_of(b"src/main.rs"), 2);
        assert_eq!(depth_of(b"a/b/c/d.rs"), 4);
    }

    #[test]
    fn prefix_requires_trailing_separator_and_rejects_escapes() {
        assert_eq!(normalize_prefix(None).expect("根前缀"), Vec::<u8>::new());
        assert_eq!(
            normalize_prefix(Some("")).expect("空串是同义根"),
            Vec::<u8>::new()
        );
        assert_eq!(
            normalize_prefix(Some("src/")).expect("合法前缀"),
            b"src/".to_vec()
        );
        for invalid in ["src", "/", "src//", "../src/", "src/.git/", "a:b/"] {
            assert!(
                normalize_prefix(Some(invalid)).is_err(),
                "{invalid} 必须被拒绝"
            );
        }
    }

    #[test]
    fn budgets_must_stay_within_hard_limits() {
        let request = TreeRequest {
            directory_prefix: None,
            include_untracked: true,
            include_ignored: false,
            max_entries: 0,
            max_depth: 32,
            max_path_bytes: MAX_TREE_PATH_BYTES,
        };
        assert!(matches!(
            check_budget(&request),
            Err(TreeError::InvalidBudget)
        ));
        let request = TreeRequest {
            max_entries: MAX_TREE_ENTRIES + 1,
            ..request
        };
        assert!(matches!(
            check_budget(&request),
            Err(TreeError::InvalidBudget)
        ));
        let request = TreeRequest {
            max_entries: MAX_TREE_ENTRIES,
            max_depth: MAX_TREE_DEPTH + 1,
            ..request
        };
        assert!(matches!(
            check_budget(&request),
            Err(TreeError::InvalidBudget)
        ));
    }

    #[test]
    fn index_parser_marks_symlinks_and_submodules_instead_of_failing() {
        let raw = [
            b"100644 ".as_slice(),
            b"1111111111111111111111111111111111111111 0\tplain.txt\0",
            b"120000 2222222222222222222222222222222222222222 0\tlink.txt\0",
            b"160000 3333333333333333333333333333333333333333 0\tvendor\0",
        ]
        .concat();
        let entries = parse_index(&raw).expect("合法索引记录");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].kind, TreeEntryKind::File);
        assert_eq!(entries[1].kind, TreeEntryKind::Symlink);
        assert_eq!(entries[2].kind, TreeEntryKind::Submodule);

        let conflict = b"100644 1111111111111111111111111111111111111111 2\tmerged.txt\0";
        assert!(matches!(
            parse_index(conflict),
            Err(TreeError::Diff(DiffError::Unsupported(_)))
        ));
        let mode = b"040000 1111111111111111111111111111111111111111 0\tsparse\0";
        assert!(parse_index(mode).is_err());
    }

    #[test]
    fn children_are_computed_from_the_full_sorted_set() {
        let paths: BTreeSet<&[u8]> = [b"src".as_slice(), b"src/main.rs", b"src/deep/mod.rs"]
            .into_iter()
            .collect();
        assert!(has_children(&paths, b"src"));
        assert!(!has_children(&paths, b"src/main.rs".as_slice()));
        assert!(has_children(&paths, b"src/deep"));
    }
}

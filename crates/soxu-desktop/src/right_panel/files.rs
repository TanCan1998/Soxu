//! `Files` 页签文件清单与词法路径归一化（`pages/01-desktop-workbench.md` §4 `Files`）。
//!
//! 本阶段是**纯内存快照模型**：目录遍历仍在后台线程（M6 接线），渲染帧只读已排序的
//! 路径快照，`render` 内零文件系统调用（§4「零阻塞工作区文件树」+ §4.1 渲染零阻塞）。
//!
//! 路径归一化严守**纯词法**纪律（借鉴 Padu `apps/desktop/src/app/right_panel/links.rs`
//! 的路由思路，按本仓令牌与边界重写）：不探测文件系统、不解析符号链接，只做字符串级
//! 归一化与越界拒绝，避免把远程/未挂载工作区的路径误解释成本机路径。

use std::collections::{BTreeMap, BTreeSet};

use soxu_protocol::{
    FileTreeEntryKind, FileTreeIncomplete, WorkspaceFileEntry, WorkspaceFileTreeResult,
};

use super::RightPanelEmpty;

/// 文件清单一次性渲染上限（超出由后续虚拟列表接管，不在本阶段深挖）。
pub const MAX_LISTED_FILES: usize = 2000;

/// 首屏根清单的条目预算（协议允许客户端**收紧**服务端上限）。
///
/// 取 2000 而不是 20 000：根清单只用于“一眼看清仓库负担”，
/// 真正的大目录交给带 `directory_prefix` 的单目录加载，避免一次性拉满传输。
pub const ROOT_LISTING_ENTRY_BUDGET: u32 = 2_000;

/// 服务端文件清单硬上限（文案引用，不在客户端重新判定）。
pub const SERVER_TREE_ENTRY_CAP: u32 = 20_000;
/// 服务端路径总字节硬上限。
pub const SERVER_TREE_BYTE_CAP: u64 = 2 * 1024 * 1024;
/// 服务端目录深度硬上限。
pub const SERVER_TREE_DEPTH_CAP: u32 = 32;

/// 工作区文件路径快照（升序、去重、统一正斜杠）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileIndex {
    paths: Vec<String>,
}

impl FileIndex {
    /// 由原始路径列表构建：词法归一化 → 去重 → 升序。
    pub fn new<I, S>(paths: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut normalized: Vec<String> = paths
            .into_iter()
            .filter_map(|raw| normalize_link_path(raw.as_ref()))
            .collect();
        normalized.sort_unstable();
        normalized.dedup();
        Self { paths: normalized }
    }

    /// 快照中的全部路径（已归一化排序）。
    pub fn paths(&self) -> &[String] {
        &self.paths
    }

    /// 路径总数。
    pub fn len(&self) -> usize {
        self.paths.len()
    }

    /// 是否为空快照（对应 `Files` 空态）。
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty()
    }

    /// `/` 过滤：大小写不敏感的子串匹配，保持快照升序。
    ///
    /// 空查询返回全量；结果上限 [`MAX_LISTED_FILES`]。
    pub fn filter(&self, query: &str) -> Vec<&str> {
        let needle = query.trim().to_lowercase();
        let matched = self
            .paths
            .iter()
            .filter(|path| needle.is_empty() || path.to_lowercase().contains(needle.as_str()));
        matched.take(MAX_LISTED_FILES).map(String::as_str).collect()
    }

    /// 过滤结果是否为空（非空快照 + 无命中 → 过滤无结果态）。
    pub fn is_filtered_empty(&self, query: &str) -> bool {
        !self.is_empty() && self.filter(query).is_empty()
    }
}

/// 去掉 `:行[:列]` 位置后缀：`src/lib.rs:42` → `src/lib.rs`。
///
/// 只在后缀整体为十进制数字时剥离，避免误伤形如 `a:1b` 的合法文件名。
pub fn strip_location_suffix(raw: &str) -> &str {
    let Some((head, tail)) = raw.rsplit_once(':') else {
        return raw;
    };
    // 先尝试 `:line:col`，再退化到 `:line`。
    if let Some((head2, tail2)) = head.rsplit_once(':')
        && is_decimal(tail2)
        && is_decimal(tail)
    {
        return head2;
    }
    if is_decimal(tail) { head } else { raw }
}

/// 是否全部为 ASCII 十进制数字（且非空）。
fn is_decimal(raw: &str) -> bool {
    !raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit())
}

/// 词法归一化工作区相对路径；越界逃逸或非法输入返回 `None`。
///
/// 处理顺序：
/// 1. 去空白与 `file://` 前缀；
/// 2. 剥离 `:行[:列]` 位置后缀；
/// 3. 反斜杠统一为正斜杠；
/// 4. 处理 `.` 段，`..` 段仅允许在仍有父段可回退时生效；
///    **任何试图越过工作区根的 `..` 一律拒绝**（返回 `None`）。
pub fn normalize_link_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_scheme = trimmed.strip_prefix("file://").unwrap_or(trimmed);
    let without_location = strip_location_suffix(without_scheme);
    let unified = without_location.replace('\\', "/");

    let mut segments: Vec<&str> = Vec::new();
    for segment in unified.split('/') {
        match segment {
            "" | "." => continue,
            ".." => {
                // 没有可回退的父段 → 越过工作区根，拒绝。
                segments.pop()?;
            }
            other => segments.push(other),
        }
    }
    if segments.is_empty() {
        return None;
    }
    Some(segments.join("/"))
}

/// 单个目录前缀的加载态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ListingState {
    /// 正在读取。
    #[default]
    Loading,
    /// 已就绪（可能为空目录）。
    Ready,
    /// 读取失败（含服务端违约）。
    Failed {
        /// 脱敏错误摘要。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// 能力位未协商（可执行降级态）。
    Unavailable {
        /// 降级原因。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
}

impl ListingState {
    /// 失败（含降级）的错误体。
    pub fn error(&self) -> Option<(&str, &str)> {
        match self {
            Self::Failed {
                summary,
                remediation,
            }
            | Self::Unavailable {
                summary,
                remediation,
            } => Some((summary.as_str(), remediation.as_str())),
            Self::Loading | Self::Ready => None,
        }
    }
}

/// 一次清单的脱敏计数（只搬运服务端事实）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListingTotals {
    /// 已跟踪路径数。
    pub tracked: u32,
    /// 未跟踪路径数。
    pub untracked: u32,
    /// 被忽略路径数（默认不请求）。
    pub ignored: u32,
}

/// 单个目录前缀的清单（`ListWorkspaceFiles` 的一次结果）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirectoryListing {
    /// 请求的前缀；根为 `""`，非根以 `/` 结尾。
    pub prefix: String,
    /// 该前缀下的文件条目（协议按仓库相对路径升序）。
    pub entries: Vec<WorkspaceFileEntry>,
    /// 加载态。
    pub state: ListingState,
    /// 是否命中预算截断（严格等于服务端 `truncated`）。
    pub truncated: bool,
    /// 截断原因（服务端枚举，不重新判定）。
    pub incomplete: Vec<FileTreeIncomplete>,
    /// 目录前缀过滤后的匹配计数（预算裁剪前）。
    pub totals: ListingTotals,
    /// 当前在途请求 ID（陈旧响应比对用）。
    pub token: Option<String>,
}

/// 文件树行类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileRowKind {
    /// 目录（由路径前缀派生，**不**依赖 `has_children`）。
    Directory,
    /// 普通文件。
    File,
    /// 符号链接（只标记）。
    Symlink,
    /// 子模块（只标记）。
    Submodule,
}

/// 一行可见文件树行（目录 + 当前展开的条目）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRow {
    /// 缩进层级（根为 0）。
    pub depth: usize,
    /// 完整仓库相对路径；目录以 `/` 结尾（作为展开键）。
    pub path: String,
    /// 末段名称（渲染标签）。
    pub label: String,
    /// 行类别。
    pub kind: FileRowKind,
    /// 是否已跟踪。
    pub tracked: bool,
    /// 是否被忽略。
    pub ignored: bool,
}

impl FileRow {
    /// 是否为目录行。
    pub fn is_dir(&self) -> bool {
        self.kind == FileRowKind::Directory
    }

    /// 不可打开的原因；可打开时返回 `None`。
    pub fn blocked_reason(&self) -> Option<&'static str> {
        match self.kind {
            FileRowKind::File => None,
            FileRowKind::Symlink => Some("符号链接只标记，不跟随、不展开"),
            FileRowKind::Submodule => Some("子模块（gitlink）只标记，不递归"),
            FileRowKind::Directory => Some("目录需要展开而不是打开"),
        }
    }
}

/// 派生节点元数据（目录与文件的统一表示）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileNode {
    kind: FileRowKind,
    tracked: bool,
    ignored: bool,
}

/// 文件树：按目录前缀懒加载 + 纯 UI 展开状态。
///
/// 设计要点（#308）：
/// - 协议**不提供** `has_children`，目录是客户端由 `/` 派生的结果；
/// - `depth` 是**仓库相对**深度，所以不能用 `max_depth = 父深度 + 1` 安全推导
///   “只含子目录的目录”（那样会得到一个空目录），因此：
///   * 首屏取根清单（客户端收紧到 [`ROOT_LISTING_ENTRY_BUDGET`]）；
///   * 根清单被截断或单目录需要刷新时，用 `directory_prefix` 按前缀补取；
/// - 展开/折叠是纯内存状态，渲染帧零 I/O。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileTree {
    listings: BTreeMap<String, DirectoryListing>,
    expanded: BTreeSet<String>,
}

impl FileTree {
    /// 空树。
    pub fn new() -> Self {
        Self::default()
    }

    /// 权威工作区切换时的失效：丢弃全部目录缓存与展开态。
    ///
    /// 旧目录缓存属于上一个工作区，留着会让新选中显示别人的文件。
    pub fn reset(&mut self) {
        self.listings.clear();
        self.expanded.clear();
    }

    /// 由路径列表构造一棵已就绪的根清单（测试与预览夹具用）。
    ///
    /// 只填根清单，不触发任何请求；`depth` 按 `/` 段数计算（与协议口径一致）。
    pub fn from_paths<'a>(paths: impl IntoIterator<Item = &'a str>) -> Self {
        let mut entries: Vec<WorkspaceFileEntry> = paths
            .into_iter()
            .filter_map(normalize_link_path)
            .map(|path| WorkspaceFileEntry {
                depth: u32::try_from(path.matches('/').count() + 1).unwrap_or(u32::MAX),
                path,
                kind: FileTreeEntryKind::File,
                tracked: true,
                ignored: false,
            })
            .collect();
        entries.sort_by(|left, right| left.path.cmp(&right.path));
        entries.dedup_by(|left, right| left.path == right.path);
        let mut tree = Self::default();
        tree.listings.insert(
            String::new(),
            DirectoryListing {
                prefix: String::new(),
                entries,
                state: ListingState::Ready,
                truncated: false,
                incomplete: Vec::new(),
                totals: ListingTotals::default(),
                token: None,
            },
        );
        tree
    }

    /// 指定前缀的清单。
    pub fn listing(&self, prefix: &str) -> Option<&DirectoryListing> {
        self.listings.get(prefix)
    }

    /// 根清单。
    pub fn root(&self) -> Option<&DirectoryListing> {
        self.listing("")
    }

    /// 登记一次在途请求；同一前缀的旧请求被新请求取代。
    pub fn begin(&mut self, prefix: &str, request_id: String) {
        let entry = self
            .listings
            .entry(prefix.to_owned())
            .or_insert_with(|| DirectoryListing {
                prefix: prefix.to_owned(),
                entries: Vec::new(),
                state: ListingState::Loading,
                truncated: false,
                incomplete: Vec::new(),
                totals: ListingTotals::default(),
                token: None,
            });
        entry.state = ListingState::Loading;
        entry.token = Some(request_id);
    }

    /// 写入一次清单结果；`request_id` 不匹配任何在途请求时判为陈旧并丢弃（返回 `false`）。
    ///
    /// 即使前缀已折叠也保留结果（用户重新展开时不必重拉）。
    pub fn apply(&mut self, request_id: &str, result: &WorkspaceFileTreeResult) -> bool {
        let Some(listing) = self
            .listings
            .values_mut()
            .find(|listing| listing.token.as_deref() == Some(request_id))
        else {
            return false;
        };
        listing.entries = result.entries.clone();
        listing.state = ListingState::Ready;
        listing.truncated = result.truncated;
        listing.incomplete = result.incomplete_reason.clone();
        listing.totals = ListingTotals {
            tracked: result.total_tracked,
            untracked: result.total_untracked,
            ignored: result.total_ignored,
        };
        true
    }

    /// 把某次在途请求置为终态（失败 / 能力缺失）；陈旧 ID 返回 `false`。
    pub fn settle(&mut self, request_id: &str, state: ListingState) -> bool {
        let Some(listing) = self
            .listings
            .values_mut()
            .find(|listing| listing.token.as_deref() == Some(request_id))
        else {
            return false;
        };
        listing.state = state;
        true
    }

    /// 目录是否展开。
    pub fn is_expanded(&self, prefix: &str) -> bool {
        self.expanded.contains(prefix)
    }

    /// 翻转展开态，返回新状态。
    pub fn toggle(&mut self, prefix: &str) -> bool {
        if self.expanded.remove(prefix) {
            false
        } else {
            self.expanded.insert(prefix.to_owned());
            true
        }
    }

    /// 某目录是否需要按前缀补取。
    ///
    /// 规则只有两条：
    /// 1. 该前缀自己失败/降级过 → 需要重取；
    /// 2. 该前缀此前从未单独请求过 → 只有「祖先清单被截断」时才需要补取；
    ///    祖先清单完整时，子树已经从同一次结果里派生出来，不必再打一次请求。
    pub fn needs_listing(&self, prefix: &str) -> bool {
        match self.listings.get(prefix) {
            Some(listing) => match &listing.state {
                ListingState::Loading | ListingState::Ready => false,
                ListingState::Failed { .. } | ListingState::Unavailable { .. } => true,
            },
            None => self.may_still_grow(prefix),
        }
    }

    /// 当前清单是否可能因截断而缺失目录内容。
    pub fn may_still_grow(&self, prefix: &str) -> bool {
        self.listings
            .values()
            .any(|listing| listing.truncated && prefix.starts_with(listing.prefix.as_str()))
    }

    /// 可见行（目录 + 已展开内容 + 过滤命中）。
    ///
    /// 过滤为纯 UI 状态：大小写不敏感子串匹配路径；命中文件的所有祖先目录
    /// 自动展开并保留（不会只剩一条孤立文件）。
    pub fn rows(&self, filter: &str) -> Vec<FileRow> {
        let nodes = self.derive_nodes();
        if nodes.is_empty() {
            return Vec::new();
        }
        let needle = filter.trim().to_lowercase();
        let mut visible: BTreeSet<String> = BTreeSet::new();
        if needle.is_empty() {
            visible.extend(nodes.keys().cloned());
        } else {
            for (path, node) in &nodes {
                if node.kind != FileRowKind::Directory && path.to_lowercase().contains(&needle) {
                    visible.insert(path.clone());
                    let mut current = path.clone();
                    while let Some(index) = current.trim_end_matches('/').rfind('/') {
                        current.truncate(index + 1);
                        visible.insert(current.clone());
                    }
                }
            }
        }
        let mut rows = Vec::new();
        // 过滤态下自动展开命中文件的祖先目录：否则命中文件依旧藏在折叠目录里。
        self.walk(&nodes, "", 0, &visible, !needle.is_empty(), &mut rows);
        rows
    }

    fn walk(
        &self,
        nodes: &BTreeMap<String, FileNode>,
        prefix: &str,
        depth: usize,
        visible: &BTreeSet<String>,
        auto_expand: bool,
        rows: &mut Vec<FileRow>,
    ) {
        let lower: std::ops::Bound<&str> = std::ops::Bound::Included(prefix);
        for (path, node) in nodes.range::<str, _>((lower, std::ops::Bound::Unbounded)) {
            if !path.starts_with(prefix) {
                break;
            }
            let rest = &path[prefix.len()..];
            let trimmed = rest.trim_end_matches('/');
            // 只看直接子项：中间层由父目录的行负责递归。
            if trimmed.is_empty() || trimmed.contains('/') {
                continue;
            }
            if !visible.contains(path) {
                continue;
            }
            rows.push(FileRow {
                depth,
                path: path.clone(),
                label: trimmed.to_owned(),
                kind: node.kind,
                tracked: node.tracked,
                ignored: node.ignored,
            });
            if node.kind == FileRowKind::Directory && (self.is_expanded(path) || auto_expand) {
                self.walk(nodes, path, depth + 1, visible, auto_expand, rows);
            }
        }
    }

    /// 由已加载清单派生节点表：键为完整路径，目录带尾 `/`。
    fn derive_nodes(&self) -> BTreeMap<String, FileNode> {
        let mut nodes: BTreeMap<String, FileNode> = BTreeMap::new();
        for (prefix, listing) in &self.listings {
            for entry in &listing.entries {
                let Some(relative) = entry.path.strip_prefix(prefix.as_str()) else {
                    continue;
                };
                let segments: Vec<&str> = relative.split('/').filter(|s| !s.is_empty()).collect();
                if segments.is_empty() {
                    continue;
                }
                let mut current = prefix.clone();
                for (index, segment) in segments.iter().enumerate() {
                    let last = index + 1 == segments.len();
                    if last {
                        nodes.insert(
                            format!("{current}{segment}"),
                            FileNode {
                                kind: match entry.kind {
                                    FileTreeEntryKind::File => FileRowKind::File,
                                    FileTreeEntryKind::Symlink => FileRowKind::Symlink,
                                    FileTreeEntryKind::Submodule => FileRowKind::Submodule,
                                },
                                tracked: entry.tracked,
                                ignored: entry.ignored,
                            },
                        );
                    } else {
                        current.push_str(segment);
                        current.push('/');
                        nodes.entry(current.clone()).or_insert(FileNode {
                            kind: FileRowKind::Directory,
                            tracked: true,
                            ignored: false,
                        });
                    }
                }
            }
        }
        nodes
    }

    /// 是否存在任何已加载条目。
    pub fn is_empty(&self) -> bool {
        self.listings
            .values()
            .all(|listing| listing.entries.is_empty())
    }

    /// 已加载条目总数。
    pub fn total_entries(&self) -> usize {
        self.listings
            .values()
            .map(|listing| listing.entries.len())
            .sum()
    }

    /// 是否有任何清单被预算截断。
    pub fn is_truncated(&self) -> bool {
        self.listings.values().any(|listing| listing.truncated)
    }

    /// 截断/降级提示（无则 `None`）。
    pub fn notice(&self) -> Option<RightPanelEmpty> {
        let mut reasons: Vec<&'static str> = Vec::new();
        for listing in self.listings.values() {
            for reason in &listing.incomplete {
                let label = match reason {
                    FileTreeIncomplete::EntryBudget => "条目数达上限",
                    FileTreeIncomplete::DepthBudget => "深度达上限",
                    FileTreeIncomplete::ByteBudget => "路径字节达上限",
                    FileTreeIncomplete::PathNotRepresentable => "存在无法表示为目标平台路径的条目",
                };
                if !reasons.contains(&label) {
                    reasons.push(label);
                }
            }
        }
        if reasons.is_empty() {
            return None;
        }
        Some(RightPanelEmpty {
            title: "文件清单已截断".to_owned(),
            description: format!(
                "{}（服务端上限 {} 条 / {} MiB / 深度 {}）",
                reasons.join("、"),
                SERVER_TREE_ENTRY_CAP,
                SERVER_TREE_BYTE_CAP / (1024 * 1024),
                SERVER_TREE_DEPTH_CAP
            ),
            is_error: false,
            remediation: Some("展开具体目录按前缀重新加载，或清理未跟踪文件后刷新".to_owned()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}

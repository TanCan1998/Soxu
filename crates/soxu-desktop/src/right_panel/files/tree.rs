//! 按目录前缀懒加载的文件树（纯内存展开态 + 快照回填）。
//!
//! 设计要点（#308）：
//! - 协议**不提供** `has_children`，目录是客户端由 `/` 派生的结果；
//! - `depth` 是**仓库相对**深度，所以不能用 `max_depth = 父深度 + 1` 安全推导
//!   「只含子目录的目录」，因此首屏取根清单、必要时按 `directory_prefix` 补取；
//! - 展开/折叠是纯内存状态，渲染帧零 I/O。

use std::collections::{BTreeMap, BTreeSet};

use soxu_protocol::{
    FileTreeEntryKind, FileTreeIncomplete, WorkspaceFileEntry, WorkspaceFileTreeResult,
};

use crate::i18n::LocalizedStr;
use crate::i18n::right_panel_text as copy;
use crate::right_panel::files::index::normalize_link_path;
use crate::right_panel::widgets::RightPanelEmpty;

/// 首屏根清单的条目预算（协议允许客户端**收紧**服务端上限）。
///
/// 取 2000 而不是 20 000：根清单只用于「一眼看清仓库负担」，
/// 真正的大目录交给带 `directory_prefix` 的单目录加载，避免一次性拉满传输。
pub const ROOT_LISTING_ENTRY_BUDGET: u32 = 2_000;

/// 服务端文件清单硬上限（文案引用，不在客户端重新判定）。
pub const SERVER_TREE_ENTRY_CAP: u32 = 20_000;
/// 服务端路径总字节硬上限。
pub const SERVER_TREE_BYTE_CAP: u64 = 2 * 1024 * 1024;
/// 服务端目录深度硬上限。
pub const SERVER_TREE_DEPTH_CAP: u32 = 32;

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
    /// UI 生成的结构化错误/降级态。
    Localized(crate::i18n::LocalizedErrorText),
}

impl ListingState {
    /// 是否为缺工作区/会话门控态（依赖就绪后允许自动补取一次）。
    pub fn retries_when_ready(&self) -> bool {
        matches!(self, Self::Localized(text) if crate::right_panel::is_auto_retry_gate_text(text))
    }

    /// 语言切换后就地重渲染带显式来源的 UI 文案。
    pub fn relocalize(&mut self) {
        if let Self::Localized(text) = self {
            text.relocalize();
        }
    }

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
            Self::Localized(text) => Some((text.summary.as_str(), text.remediation.as_str())),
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

impl FileRowKind {
    /// 该行使用的线性矢量图标（禁止 Unicode 占位字形）。
    pub fn icon(self, expanded: bool) -> soxu_ui::Icon {
        use soxu_ui::Icon;
        match self {
            Self::Directory if expanded => Icon::ChevronDown,
            Self::Directory => Icon::ChevronRight,
            Self::File => Icon::FileCode,
            Self::Symlink => Icon::ExternalLink,
            Self::Submodule => Icon::GitFork,
        }
    }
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
    pub fn blocked_reason(&self) -> Option<LocalizedStr> {
        match self.kind {
            FileRowKind::File => None,
            FileRowKind::Symlink => Some(copy::FILE_BLOCKED_SYMLINK),
            FileRowKind::Submodule => Some(copy::FILE_BLOCKED_SUBMODULE),
            FileRowKind::Directory => Some(copy::FILE_BLOCKED_DIR),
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileTree {
    listings: BTreeMap<String, DirectoryListing>,
    expanded: BTreeSet<String>,
}

impl FileTree {
    /// 语言切换后就地重渲染全部目录清单已存储的文案。
    pub fn relocalize(&mut self) {
        for listing in self.listings.values_mut() {
            listing.state.relocalize();
        }
    }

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

    /// 写入某前缀的终态（能力缺失 / 缺工作区门控 / 发送阶段失败）。
    ///
    /// 不要求已有在途令牌；清空令牌使旧在途响应无法覆盖该终态。
    pub fn set_state(&mut self, prefix: &str, state: ListingState) {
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
        entry.state = state;
        entry.token = None;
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
    /// 1. 该前缀处于「缺工作区/会话」门控态 → 依赖就绪后需要重取；传输/协议/本地
    ///    发送失败等终态即使保留 `Localized` 换语文案，也不自动重取；
    /// 2. 该前缀此前从未单独请求过 → 只有「祖先清单被截断」时才需要补取；
    ///    祖先清单完整时，子树已经从同一次结果里派生出来，不必再打一次请求。
    pub fn needs_listing(&self, prefix: &str) -> bool {
        match self.listings.get(prefix) {
            Some(listing) => listing.state.retries_when_ready(),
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
                    FileTreeIncomplete::EntryBudget => copy::FILE_INCOMPLETE_ENTRY.text(),
                    FileTreeIncomplete::DepthBudget => copy::FILE_INCOMPLETE_DEPTH.text(),
                    FileTreeIncomplete::ByteBudget => copy::FILE_INCOMPLETE_BYTES.text(),
                    FileTreeIncomplete::PathNotRepresentable => copy::FILE_INCOMPLETE_PATH.text(),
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
            title: copy::FILES_TRUNCATED_TITLE.to_owned(),
            description: copy::files_truncated_desc(
                &reasons.join(crate::i18n::tr("legacy.panel.files_reason_separator")),
                SERVER_TREE_ENTRY_CAP,
                SERVER_TREE_BYTE_CAP / (1024 * 1024),
                SERVER_TREE_DEPTH_CAP,
            ),
            is_error: false,
            remediation: Some(copy::FILES_TRUNCATED_HINT.to_owned()),
        })
    }
}

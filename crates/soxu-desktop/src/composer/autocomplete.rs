//! `@` / `/` / `#` 自动补全的纯内存模型（击键过滤 `0 I/O`，可单测）。
//!
//! 规范来源：`pages/02-composer-and-handoff.md` §4——补全浮层锚定在输入舱上方 `8px`，
//! 最高 8 行；`@` 聚合已安装原生代理、`/` 聚合技能与内置命令、`#` 在文件索引未就绪时
//! **给出明确空态而不是伪造文件补全**。
//!
//! 本模块只做「查询 → 行集合 → 选中项 → 文本替换」的纯计算；浮层渲染与键盘动作在
//! `view` 层完成，`@` 选中的代理转成交付胶囊同样由视图负责。

use soxu_protocol::AgentCapabilityDescriptor;

use crate::composer::chips::{AUTOCOMPLETE_MAX_ROWS, filter_slash_commands};
use crate::i18n::LocalizedStr;
use crate::i18n::composer_text as copy;

/// `#` 符号检索可用性状态。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SymbolSearchState {
    /// 尚未接线（兼容旧夹具与无上下文调用）。
    #[default]
    Unavailable,
    /// 守护进程离线。
    Offline,
    /// 旧端未声明 `workspace_symbols` 能力。
    CapabilityMissing,
    /// 当前没有绑定工作区。
    WorkspaceMissing,
    /// 请求防抖或在途。
    Loading,
    /// 已有真实符号结果。
    Ready,
    /// 最近一次检索失败。
    Failed,
}

impl SymbolSearchState {
    /// 是否允许展示真实文件/符号候选。
    pub const fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }
}

/// 补全类别。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AutocompleteKind {
    /// `/` 技能与内置命令。
    Slash,
    /// `@` 跨代理移交。
    Agent,
    /// `#` 文件与符号引用。
    Hash,
    /// `#` 索引已就绪但当前查询无匹配（保留浮层不关闭）。
    HashEmpty,
    /// `#` 文件索引尚未接通（空态说明，不可确认）。
    HashUnavailable,
    /// `#` 守护进程离线。
    HashOffline,
    /// `#` 旧端缺 `workspace_symbols` 能力。
    HashCapabilityMissing,
    /// `#` 未绑定工作区。
    HashWorkspaceMissing,
    /// `#` 符号检索在途。
    HashLoading,
    /// `#` 符号检索失败。
    HashFailed,
}

impl AutocompleteKind {
    /// 语义图标数据：签名符（`/`、`@`、`#`）对应的 Lucide 图标名。
    pub fn sigil(self) -> &'static str {
        match self {
            Self::Slash => "slash",
            Self::Agent => "at-sign",
            Self::Hash
            | Self::HashEmpty
            | Self::HashUnavailable
            | Self::HashOffline
            | Self::HashCapabilityMissing
            | Self::HashWorkspaceMissing
            | Self::HashLoading
            | Self::HashFailed => "hash",
        }
    }

    /// 浮层标题（空态与分组头共用）。
    pub fn title(self) -> LocalizedStr {
        match self {
            Self::Slash => copy::AUTOCOMPLETE_SLASH_TITLE,
            Self::Agent => copy::AUTOCOMPLETE_AGENT_TITLE,
            Self::Hash | Self::HashEmpty | Self::HashLoading | Self::HashFailed => {
                LocalizedStr::new("composer.autocomplete.hashTitle")
            }
            Self::HashUnavailable => copy::AUTOCOMPLETE_HASH_UNAVAILABLE,
            Self::HashOffline => LocalizedStr::new("composer.autocomplete.hashOffline"),
            Self::HashCapabilityMissing => {
                LocalizedStr::new("composer.autocomplete.hashCapabilityMissing")
            }
            Self::HashWorkspaceMissing => {
                LocalizedStr::new("composer.autocomplete.hashWorkspaceMissing")
            }
        }
    }

    /// 是否属于 `#` 说明性空态（不可键盘确认）。
    pub const fn is_hash_placeholder(self) -> bool {
        matches!(
            self,
            Self::HashEmpty
                | Self::HashUnavailable
                | Self::HashOffline
                | Self::HashCapabilityMissing
                | Self::HashWorkspaceMissing
                | Self::HashLoading
                | Self::HashFailed
        )
    }

    /// 是否可键盘确认。
    pub fn is_selectable(self) -> bool {
        matches!(self, Self::Slash | Self::Agent | Self::Hash)
    }
}

/// 补全候选项的语义目标（与 `rows` 一一对齐）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AutocompleteTarget {
    /// 内置斜杠命令。
    Command,
    /// 已发现技能项。
    Skill,
    /// 代理移交目标。
    Agent,
    /// 工作区文件引用。
    File {
        /// 仓库相对路径。
        path: String,
    },
    /// 代码符号引用。
    Symbol {
        /// 符号名。
        name: String,
        /// 符号种类。
        kind: crate::search::SymbolKind,
        /// 所在文件路径。
        path: String,
        /// 所在仓库相对行号。
        line: u32,
    },
}

/// 补全索引：由壳层按当前工作区与遥测投影注入的纯内存快照。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutocompleteIndex {
    /// 当前工作区可见文件路径。
    pub files: Vec<String>,
    /// 已发现技能项：`(命令名, 说明)`。
    pub skills: Vec<(String, String)>,
    /// 符号目录（只读 `SymbolCatalog`）。
    pub symbols: crate::search::SymbolCatalog,
    /// `#` 符号检索可用性状态。
    pub symbol_state: SymbolSearchState,
}

/// 一次补全会话：类别、查询串、选中下标与行集合（`(值, 说明)`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Autocomplete {
    /// 类别。
    pub kind: AutocompleteKind,
    /// 触发查询串（含前导签名符，如 `@co`）。
    pub query: String,
    /// 选中行下标（始终钳制在行集合内）。
    pub selected: usize,
    /// 候选行：`(插入值, 说明)`。
    pub rows: Vec<(String, String)>,
    /// 候选语义目标（与 `rows` 对齐；空态不可选项为空）。
    pub targets: Vec<AutocompleteTarget>,
}

impl Autocomplete {
    /// 是否可选中确认：空态只是说明块，且没有任何候选行时绝不吞掉确认键。
    pub fn is_selectable(&self) -> bool {
        self.kind.is_selectable() && !self.rows.is_empty()
    }

    /// 展示行数（最多 [`AUTOCOMPLETE_MAX_ROWS`]）。
    pub fn visible_rows(&self) -> usize {
        self.rows.len().min(AUTOCOMPLETE_MAX_ROWS)
    }

    /// 当前选中行的值。
    pub fn selected_value(&self) -> Option<&str> {
        self.rows
            .get(self.selected)
            .map(|(value, _)| value.as_str())
    }

    /// 当前选中行的语义目标。
    pub fn selected_target(&self) -> Option<&AutocompleteTarget> {
        self.targets.get(self.selected)
    }

    /// 选中行的无障碍标签。
    pub fn aria_label(&self) -> String {
        match self.selected_value() {
            Some(value) => format!("{} {value}", copy::AUTOCOMPLETE_ARIA),
            None => copy::AUTOCOMPLETE_ARIA.to_owned(),
        }
    }
}

/// 从当前草稿推导补全会话（无索引上下文；`#` 给出未接通空态）。
pub fn compute(text: &str, agents: &[AgentCapabilityDescriptor]) -> Option<Autocomplete> {
    compute_with_index(text, agents, &AutocompleteIndex::default())
}

/// 从当前草稿与工作区索引推导补全会话；无签名符或无匹配时返回对应空态。
pub fn compute_with_index(
    text: &str,
    agents: &[AgentCapabilityDescriptor],
    index: &AutocompleteIndex,
) -> Option<Autocomplete> {
    let token = text.split_whitespace().last().unwrap_or_default();
    if token.starts_with('/') {
        return slash_autocomplete(token, index);
    }
    if token.starts_with('@') {
        let rows = filter_agents(agents, token);
        if rows.is_empty() {
            return None;
        }
        let targets = vec![AutocompleteTarget::Agent; rows.len()];
        return Some(Autocomplete {
            kind: AutocompleteKind::Agent,
            query: token.to_owned(),
            selected: 0,
            rows,
            targets,
        });
    }
    if token.starts_with('#') {
        return Some(hash_autocomplete(token, index));
    }
    None
}

fn slash_autocomplete(token: &str, index: &AutocompleteIndex) -> Option<Autocomplete> {
    let mut rows = filter_slash_commands(token)
        .into_iter()
        .map(|command| {
            (
                (command.name.to_owned(), command.description.to_owned()),
                AutocompleteTarget::Command,
            )
        })
        .collect::<Vec<_>>();
    let needle = token.trim_start_matches('/').to_lowercase();
    for (name, description) in &index.skills {
        if rows.len() >= AUTOCOMPLETE_MAX_ROWS {
            break;
        }
        let normalized = if name.starts_with('/') {
            name.clone()
        } else {
            format!("/{name}")
        };
        let lower = normalized.to_lowercase();
        if needle.is_empty()
            || lower.trim_start_matches('/').contains(&needle)
            || description.to_lowercase().contains(&needle)
        {
            rows.push(((normalized, description.clone()), AutocompleteTarget::Skill));
        }
    }
    if rows.is_empty() {
        // `/` 无匹配时安全关闭浮层，绝不渲染空壳或吞掉 Enter。
        return None;
    }
    let (rows, targets) = rows.into_iter().unzip();
    Some(Autocomplete {
        kind: AutocompleteKind::Slash,
        query: token.to_owned(),
        selected: 0,
        rows,
        targets,
    })
}

fn hash_autocomplete(token: &str, index: &AutocompleteIndex) -> Autocomplete {
    let placeholder =
        |kind: AutocompleteKind, value_key: &'static str, hint_key: &'static str| Autocomplete {
            kind,
            query: token.to_owned(),
            selected: 0,
            rows: vec![(
                crate::i18n::LocalizedStr::new(value_key).to_owned(),
                crate::i18n::LocalizedStr::new(hint_key).to_owned(),
            )],
            targets: Vec::new(),
        };
    match index.symbol_state {
        SymbolSearchState::Unavailable => {
            return placeholder(
                AutocompleteKind::HashUnavailable,
                copy::AUTOCOMPLETE_HASH_UNAVAILABLE.key(),
                copy::AUTOCOMPLETE_HASH_HINT.key(),
            );
        }
        SymbolSearchState::Offline => {
            return placeholder(
                AutocompleteKind::HashOffline,
                "composer.autocomplete.hashOffline",
                "composer.autocomplete.hashOfflineHint",
            );
        }
        SymbolSearchState::CapabilityMissing => {
            return placeholder(
                AutocompleteKind::HashCapabilityMissing,
                "composer.autocomplete.hashCapabilityMissing",
                "composer.autocomplete.hashCapabilityMissingHint",
            );
        }
        SymbolSearchState::WorkspaceMissing => {
            return placeholder(
                AutocompleteKind::HashWorkspaceMissing,
                "composer.autocomplete.hashWorkspaceMissing",
                "composer.autocomplete.hashWorkspaceMissingHint",
            );
        }
        SymbolSearchState::Loading => {
            return placeholder(
                AutocompleteKind::HashLoading,
                "composer.autocomplete.hashLoading",
                "composer.autocomplete.hashLoadingHint",
            );
        }
        SymbolSearchState::Failed => {
            return placeholder(
                AutocompleteKind::HashFailed,
                "composer.autocomplete.hashFailed",
                "composer.autocomplete.hashFailedHint",
            );
        }
        SymbolSearchState::Ready => {}
    }
    let needle = token.trim_start_matches('#').to_lowercase();
    let mut rows = Vec::new();
    let mut targets = Vec::new();
    for path in &index.files {
        if rows.len() >= AUTOCOMPLETE_MAX_ROWS {
            break;
        }
        if needle.is_empty() || path.to_lowercase().contains(&needle) {
            rows.push((path.clone(), String::new()));
            targets.push(AutocompleteTarget::File { path: path.clone() });
        }
    }
    let remaining = AUTOCOMPLETE_MAX_ROWS.saturating_sub(rows.len());
    if remaining > 0 {
        for entry in index.symbols.prefix_matches(&needle, remaining) {
            let location = if entry.line() > 0 {
                format!("{}:{}", entry.path(), entry.line())
            } else {
                entry.path().to_owned()
            };
            rows.push((
                entry.name().to_owned(),
                format!("{} · {location}", entry.kind().badge()),
            ));
            targets.push(AutocompleteTarget::Symbol {
                name: entry.name().to_owned(),
                kind: entry.kind(),
                path: entry.path().to_owned(),
                line: entry.line(),
            });
        }
    }
    if rows.is_empty() {
        return Autocomplete {
            kind: AutocompleteKind::HashEmpty,
            query: token.to_owned(),
            selected: 0,
            rows: vec![(
                crate::i18n::LocalizedStr::new("composer.autocomplete.hashEmpty").to_owned(),
                crate::i18n::LocalizedStr::new("composer.autocomplete.hashEmptyHint").to_owned(),
            )],
            targets: Vec::new(),
        };
    }
    Autocomplete {
        kind: AutocompleteKind::Hash,
        query: token.to_owned(),
        selected: 0,
        rows,
        targets,
    }
}

/// 当前草稿末尾 `#` 查询词（去掉前导 `#`）；非 `#` 查询返回 `None`。
pub fn hash_query(text: &str) -> Option<String> {
    let token = text.split_whitespace().last().unwrap_or_default();
    token.strip_prefix('#').map(|query| query.to_owned())
}

/// 过滤已安装代理：`@co` 命中 `codex`，空查询列出全部已安装代理。
pub fn filter_agents(agents: &[AgentCapabilityDescriptor], token: &str) -> Vec<(String, String)> {
    let needle = token.trim_start_matches('@').to_lowercase();
    agents
        .iter()
        .filter(|agent| agent.installed)
        .filter(|agent| {
            needle.is_empty()
                || agent.agent_id.to_lowercase().starts_with(&needle)
                || agent.display_name.to_lowercase().contains(&needle)
        })
        .take(AUTOCOMPLETE_MAX_ROWS)
        .map(|agent| (agent.agent_id.clone(), agent.display_name.clone()))
        .collect()
}

/// 上下键移动选中项，两端钳制且对极值 delta 安全。
pub fn move_selection(current: usize, len: usize, delta: isize) -> usize {
    let Some(last) = len.checked_sub(1) else {
        return 0;
    };
    if delta.is_negative() {
        current.saturating_sub(delta.unsigned_abs()).min(last)
    } else {
        current.saturating_add(delta as usize).min(last)
    }
}

/// 最后一个非空白 token 的 UTF-8 绝对字节范围。
///
/// 只按字符边界扫描，绝不把 `/`、`@`、`#` 查询串按字节硬切；尾部空格不纳入 token。
pub fn last_token_range(text: &str) -> Option<std::ops::Range<usize>> {
    let end = text.trim_end().len();
    if end == 0 {
        return None;
    }
    let start = text[..end]
        .char_indices()
        .rev()
        .find(|(_, ch)| ch.is_whitespace())
        .map(|(index, ch)| index + ch.len_utf8())
        .unwrap_or(0);
    Some(start..end)
}

/// 用候选值替换最后一个 token；`#` 空态不替换。
pub fn replace_last_token(current: &str, kind: AutocompleteKind, value: &str) -> Option<String> {
    let replacement = match kind {
        AutocompleteKind::Slash => format!("{value} "),
        AutocompleteKind::Agent => format!("@{value} "),
        _ => return None,
    };
    let range = last_token_range(current)?;
    Some(format!(
        "{}{}{}",
        &current[..range.start],
        replacement,
        &current[range.end..]
    ))
}

/// 删除最后一个非空白 token，用于把 `@agent` 转成胶囊而不是留在正文里。
pub fn remove_last_token(current: &str) -> String {
    let Some(range) = last_token_range(current) else {
        return current.to_owned();
    };
    format!("{}{}", &current[..range.start], &current[range.end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(id: &str, name: &str, installed: bool) -> AgentCapabilityDescriptor {
        AgentCapabilityDescriptor {
            agent_id: id.to_owned(),
            display_name: name.to_owned(),
            binary_name: id.to_owned(),
            installed,
            version: None,
            supported_models: Vec::new(),
            permissions: Vec::new(),
            supports_thinking: true,
            supports_live_steer: true,
        }
    }

    #[test]
    fn last_token_range_is_utf8_safe_after_cjk() {
        assert_eq!(last_token_range("请检查 @cod"), Some(10..14));
        assert_eq!(last_token_range("中文 /he"), Some(7..10));
        assert_eq!(last_token_range("   "), None);
    }

    #[test]
    fn autocomplete_replaces_token_without_duplicating_sigils() {
        assert_eq!(
            replace_last_token("请检查 /", AutocompleteKind::Slash, "/plan"),
            Some("请检查 /plan ".to_owned())
        );
        assert_eq!(
            replace_last_token("交给 @co", AutocompleteKind::Agent, "codex"),
            Some("交给 @codex ".to_owned())
        );
        assert_eq!(
            replace_last_token("#文", AutocompleteKind::HashUnavailable, "文件索引尚未接通"),
            None
        );
        assert_eq!(remove_last_token("请检查 @co"), "请检查 ");
    }

    #[test]
    fn selection_clamps_at_both_edges() {
        assert_eq!(move_selection(0, 0, 1), 0);
        assert_eq!(move_selection(0, 1, 1), 0);
        assert_eq!(move_selection(0, 6, -1), 0);
        assert_eq!(move_selection(0, 6, 1), 1);
        assert_eq!(move_selection(5, 6, 1), 5);
        assert_eq!(move_selection(2, 6, isize::MIN), 0);
        assert_eq!(move_selection(2, 6, isize::MAX), 5);
    }

    #[test]
    fn agent_rows_only_list_installed_matches_and_hash_stays_honest() {
        let agents = vec![
            agent("codex", "Codex", true),
            agent("claude", "Claude Code", true),
            agent("pi", "Pi", false),
        ];
        let rows = filter_agents(&agents, "@codex");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "codex");
        assert_eq!(filter_agents(&agents, "@").len(), 2, "未安装代理不得出现");

        let auto = compute("#文", &agents).expect("# 必须给出空态而不是无反应");
        assert_eq!(auto.kind, AutocompleteKind::HashUnavailable);
        assert_eq!(auto.visible_rows(), 1);
        assert!(!auto.is_selectable(), "# 空态说明块不得成为可确认候选");
        assert!(compute("普通指令", &agents).is_none());
    }

    #[test]
    fn hash_completion_bridges_files_and_symbols_into_chips() {
        use crate::search::{SymbolCatalog, SymbolEntry, SymbolKind};
        let agents = vec![agent("codex", "Codex", true)];
        let index = AutocompleteIndex {
            files: vec![
                "crates/soxu-desktop/src/timeline/view/mod.rs".to_owned(),
                "docs/guide.md".to_owned(),
            ],
            symbols: SymbolCatalog::new(vec![SymbolEntry::with_location(
                "render_timeline",
                SymbolKind::Function,
                "crates/soxu-desktop/src/timeline/view/render.rs",
                42,
            )]),
            skills: Vec::new(),
            symbol_state: SymbolSearchState::Ready,
        };
        let files = compute_with_index("#timeline", &agents, &index).expect("must match file");
        assert_eq!(files.kind, AutocompleteKind::Hash);
        assert!(files.is_selectable());
        assert_eq!(
            files.selected_value(),
            Some("crates/soxu-desktop/src/timeline/view/mod.rs")
        );
        assert_eq!(
            files.selected_target(),
            Some(&AutocompleteTarget::File {
                path: "crates/soxu-desktop/src/timeline/view/mod.rs".to_owned()
            })
        );
        let symbols = compute_with_index("#render", &agents, &index).expect("must match symbol");
        assert_eq!(
            symbols.selected_target(),
            Some(&AutocompleteTarget::Symbol {
                name: "render_timeline".to_owned(),
                kind: SymbolKind::Function,
                path: "crates/soxu-desktop/src/timeline/view/render.rs".to_owned(),
                line: 42,
            })
        );
        let empty = compute_with_index("#zzz-no-hit", &agents, &index).expect("empty state");
        assert_eq!(empty.kind, AutocompleteKind::HashEmpty);
        assert!(!empty.is_selectable());
    }

    #[test]
    fn slash_completion_aggregates_builtins_and_discovered_skills() {
        let agents = Vec::new();
        let index = AutocompleteIndex {
            skills: vec![
                ("audit".to_owned(), "Run release audit".to_owned()),
                ("deploy".to_owned(), "Deploy preview".to_owned()),
            ],
            ..AutocompleteIndex::default()
        };
        let auto = compute_with_index("/", &agents, &index).expect("slash popup");
        assert_eq!(auto.kind, AutocompleteKind::Slash);
        assert!(auto.rows.iter().any(|(value, _)| value == "/plan"));
        let skill_index = auto
            .rows
            .iter()
            .position(|(value, _)| value == "/audit")
            .expect("discovered skill must be listed");
        assert_eq!(
            auto.targets.get(skill_index),
            Some(&AutocompleteTarget::Skill)
        );
        let filtered = compute_with_index("/dep", &agents, &index).expect("skill filter");
        assert_eq!(filtered.selected_value(), Some("/deploy"));
        assert!(
            compute_with_index("/xyz-no-match", &agents, &index).is_none(),
            "无匹配斜杠查询必须安全关闭而不是返回空壳"
        );
        let empty_slash = Autocomplete {
            kind: AutocompleteKind::Slash,
            query: "/xyz".to_owned(),
            selected: 0,
            rows: Vec::new(),
            targets: Vec::new(),
        };
        assert!(!empty_slash.is_selectable(), "空行斜杠候选项不得被确认");
    }
}

#[cfg(test)]
mod symbol_state_tests {
    use super::*;

    #[test]
    fn hash_popup_reports_unavailable_states_honestly() {
        for (state, kind) in [
            (
                SymbolSearchState::Unavailable,
                AutocompleteKind::HashUnavailable,
            ),
            (SymbolSearchState::Offline, AutocompleteKind::HashOffline),
            (
                SymbolSearchState::CapabilityMissing,
                AutocompleteKind::HashCapabilityMissing,
            ),
            (
                SymbolSearchState::WorkspaceMissing,
                AutocompleteKind::HashWorkspaceMissing,
            ),
            (SymbolSearchState::Loading, AutocompleteKind::HashLoading),
            (SymbolSearchState::Failed, AutocompleteKind::HashFailed),
        ] {
            let index = AutocompleteIndex {
                symbol_state: state,
                ..AutocompleteIndex::default()
            };
            let auto = compute_with_index("#missing", &[], &index).expect("说明浮层");
            assert_eq!(auto.kind, kind, "{state:?}");
            assert!(!auto.is_selectable(), "{state:?}");
            assert_eq!(auto.rows.len(), 1);
            assert!(!auto.rows[0].0.is_empty());
            assert!(!auto.rows[0].1.is_empty());
            assert_eq!(hash_query("#abc"), Some("abc".into()));
        }
    }
}

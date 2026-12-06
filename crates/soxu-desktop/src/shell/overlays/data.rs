//! 浮层数据域：诊断、提交、回退、配对、调度与分诊的纯内存状态。
//!
//! 设计约束（`pages/06-modals-onboarding-and-automation.md` §5）：
//! - 渲染线程只读内存状态；所有 RPC 由壳层按 [`Load`] 状态机发起，避免重复请求；
//! - 失败必须可读（`Load::Failed` 保留中文原因），绝不静默降级成空列表；
//! - 这里不持有 `Window`/`Context`，可在无 GPU 环境下完整单测。

use std::collections::BTreeSet;

use soxu_protocol::{
    CommitPlanPreview, EnvironmentDiagnostics, NativeHistoryEntry, PairedDeviceSummary,
    PairingTransportMode, RewindPlanPreview,
};

use crate::modals::commit::{CommitDraft, CommitFile};

/// 载入态：区分「尚未请求 / 进行中 / 成功 / 失败」。
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::shell) enum Load<T> {
    /// 尚未请求。
    #[default]
    Idle,
    /// 请求在途。
    Loading,
    /// 成功载荷。
    Ready(T),
    /// 失败原因（中文，可直接展示）。
    Failed(String),
}

impl<T> Load<T> {
    /// 是否从未请求。
    pub(in crate::shell) fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    /// 是否请求在途。
    pub(in crate::shell) fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }

    /// 失败原因。
    pub(in crate::shell) fn error(&self) -> Option<&str> {
        match self {
            Self::Failed(reason) => Some(reason.as_str()),
            _ => None,
        }
    }

    /// 成功载荷。
    pub(in crate::shell) fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }
}

/// 左栏/右栏可用的工作区选项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::shell) struct WorkspaceChoice {
    /// 工作区标识。
    pub(in crate::shell) id: String,
    /// 项目名。
    pub(in crate::shell) project: String,
    /// 分支。
    pub(in crate::shell) branch: String,
    /// 展示路径（已由快照脱敏）。
    pub(in crate::shell) path: String,
}

/// 会话选项（分诊与配对清单用）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::shell) struct SessionChoice {
    /// 会话标识。
    pub(in crate::shell) id: String,
    /// 标题。
    pub(in crate::shell) title: String,
    /// 所属工作区。
    pub(in crate::shell) workspace_id: String,
}

/// 待处理条目的来源。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::shell) enum InboxKind {
    /// 工具审批。
    Approval,
    /// 结构化提问。
    Input,
}

impl InboxKind {
    /// 分组标题。
    pub(in crate::shell) const fn label(self) -> &'static str {
        match self {
            Self::Approval => "待审批",
            Self::Input => "待回答",
        }
    }
}

/// 待处理条目。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::shell) struct InboxItem {
    /// 稳定键（会话 + 种类 + 序号）。
    pub(in crate::shell) key: String,
    /// 所属会话。
    pub(in crate::shell) session_id: String,
    /// 来源。
    pub(in crate::shell) kind: InboxKind,
    /// 标题（工具类别或提问标题）。
    pub(in crate::shell) title: String,
    /// 所属项目名（快照缺失时为 `None`）。
    pub(in crate::shell) project: Option<String>,
}

/// 由壳层推送的只读上下文。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::shell) struct OverlayContext {
    /// 守护进程是否在线。
    pub(in crate::shell) connected: bool,
    /// 是否协商了环境诊断能力。
    pub(in crate::shell) diagnostics: bool,
    /// 是否协商了原生历史能力。
    pub(in crate::shell) native_history: bool,
    /// 工作区清单。
    pub(in crate::shell) workspaces: Vec<WorkspaceChoice>,
    /// 会话清单。
    pub(in crate::shell) sessions: Vec<SessionChoice>,
    /// 待处理条目。
    pub(in crate::shell) inbox: Vec<InboxItem>,
    /// 已授权设备（快照携带）。
    pub(in crate::shell) devices: Vec<PairedDeviceSummary>,
    /// Magpie 是否接管（仅诊断给出时才有值）。
    pub(in crate::shell) magpie_managed: Option<bool>,
    /// 已安装可用的原生 CLI 标识。
    pub(in crate::shell) available_clis: Vec<String>,
    /// 当前选定的配对传输模式。
    pub(in crate::shell) pairing_transport: PairingTransportMode,
}

impl OverlayContext {


}

/// 分诊过滤。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::shell) enum InboxFilter {
    /// 全部。
    #[default]
    All,
    /// 仅审批。
    Approvals,
    /// 仅提问。
    Inputs,
}

impl InboxFilter {
    /// 全部取值（胶囊条顺序）。
    pub(in crate::shell) const ALL: [Self; 3] = [Self::All, Self::Approvals, Self::Inputs];

    /// 标签。
    pub(in crate::shell) const fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Approvals => "审批",
            Self::Inputs => "提问",
        }
    }

    /// 是否命中该来源。
    pub(in crate::shell) const fn matches(self, kind: InboxKind) -> bool {
        match self {
            Self::All => true,
            Self::Approvals => matches!(kind, InboxKind::Approval),
            Self::Inputs => matches!(kind, InboxKind::Input),
        }
    }
}

/// 分诊面板状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(in crate::shell) struct InboxData {
    /// 当前过滤。
    pub(in crate::shell) filter: InboxFilter,
    /// 当前选中键。
    pub(in crate::shell) selected: Option<String>,
    /// 已本地标记为读的键（仅内存，不伪造服务端状态）。
    pub(in crate::shell) acknowledged: BTreeSet<String>,
}

impl InboxData {
    /// 按过滤与分组顺序列出可见条目。
    pub(in crate::shell) fn visible<'a>(&'a self, context: &'a OverlayContext) -> Vec<&'a InboxItem> {
        context
            .inbox
            .iter()
            .filter(|item| self.filter.matches(item.kind))
            .collect()
    }

    /// 切换过滤，并在选中项被过滤掉时把选中收敛到首个可见项。
    pub(in crate::shell) fn set_filter(&mut self, filter: InboxFilter, context: &OverlayContext) {
        self.filter = filter;
        let still_visible = self
            .selected
            .as_deref()
            .is_some_and(|key| context.inbox.iter().any(|item| item.key == key && filter.matches(item.kind)));
        if !still_visible {
            self.selected = self.visible(context).first().map(|item| item.key.clone());
        }
    }


    /// 选中/取消选中一行（分诊面板点击）。
    #[allow(dead_code)] // 当前由分诊面板与回归测试共同覆盖
    pub(in crate::shell) fn toggle_selected(&mut self, key: &str) {
        self.selected = (self.selected.as_deref() != Some(key)).then(|| key.to_owned());
    }

    /// 标记已读（幂等）。
    pub(in crate::shell) fn acknowledge(&mut self, key: &str) -> bool {
        self.acknowledged.insert(key.to_owned())
    }

    /// 是否已读。
    pub(in crate::shell) fn is_acknowledged(&self, key: &str) -> bool {
        self.acknowledged.contains(key)
    }

    /// 未读数量。
    pub(in crate::shell) fn unread(&self, context: &OverlayContext) -> usize {
        context
            .inbox
            .iter()
            .filter(|item| !self.acknowledged.contains(&item.key))
            .count()
    }
}

/// 启动环境透视器状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::shell) struct InspectorData {
    /// 环境诊断。
    pub(in crate::shell) diagnostics: Load<EnvironmentDiagnostics>,
    /// 原生历史。
    pub(in crate::shell) history: Load<Vec<NativeHistoryEntry>>,
    /// 历史过滤词。
    pub(in crate::shell) history_query: String,
    /// 是否展开原生历史分组。
    pub(in crate::shell) show_history: bool,
}

impl InspectorData {
    /// 申请诊断：仅当未请求或在途时返回 `false`（避免重复请求）。
    pub(in crate::shell) fn begin_diagnostics(&mut self) -> bool {
        if self.diagnostics.is_loading() || self.diagnostics.ready().is_some() {
            return false;
        }
        self.diagnostics = Load::Loading;
        true
    }

    /// 强制重扫诊断（用户点击「重新探测」）。
    pub(in crate::shell) fn rescan_diagnostics(&mut self) {
        self.diagnostics = Load::Loading;
    }

    /// 申请历史清单。
    pub(in crate::shell) fn begin_history(&mut self, query: String) -> bool {
        self.history_query = query;
        if self.history.is_loading() {
            return false;
        }
        self.history = Load::Loading;
        true
    }
}

/// 结构化提交状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::shell) struct CommitData {
    /// 目标工作区。
    pub(in crate::shell) workspace_id: Option<String>,
    /// 草稿（类型/范围/简述/正文/文件勾选）。
    pub(in crate::shell) draft: CommitDraft,
    /// 服务端预演计划。
    pub(in crate::shell) preview: Load<CommitPlanPreview>,
    /// 上次失败原因。
    pub(in crate::shell) error: Option<String>,
}

impl CommitData {
    /// 用当前工作区与变更清单准备草稿；已准备过则保持不变（不覆盖用户输入）。
    pub(in crate::shell) fn prepare(
        &mut self,
        workspace_id: &str,
        files: impl IntoIterator<Item = (String, u32, u32)>,
    ) -> bool {
        if self.workspace_id.as_deref() == Some(workspace_id) && !self.draft.files.is_empty() {
            return false;
        }
        self.workspace_id = Some(workspace_id.to_owned());
        self.draft.files = files
            .into_iter()
            .map(|(path, additions, deletions)| CommitFile::new(path, additions, deletions))
            .collect();
        self.preview = Load::Idle;
        self.error = None;
        true
    }

    /// 切换一行勾选。
    pub(in crate::shell) fn toggle(&mut self, path: &str) -> bool {
        let Some(index) = self.draft.files.iter().position(|file| file.path == path) else {
            return false;
        };
        self.draft.toggle_file(index)
    }

    /// 勾选路径（服务端预演入参）。
    pub(in crate::shell) fn selected_paths(&self) -> Vec<String> {
        self.draft
            .files
            .iter()
            .filter(|file| file.staged)
            .map(|file| file.path.clone())
            .collect()
    }


    /// 完整提交消息（回归测试与诊断用）。
    #[allow(dead_code)] // 执行路径统一走 `draft_with(..).message()`
    pub(in crate::shell) fn message(&self) -> String {
        self.draft.message()
    }

    /// 把输入框中的简述/范围叠加到当前草稿（输入框是这两个字段的唯一真值源）。
    pub(in crate::shell) fn draft_with(&self, summary: &str, scope: &str) -> CommitDraft {
        let mut draft = self.draft.clone();
        draft.summary = summary.to_owned();
        draft.scope = scope.to_owned();
        draft
    }

    /// 是否可以请求预演：有工作区、有勾选、门禁通过。
    pub(in crate::shell) fn can_preview(&self) -> bool {
        self.workspace_id.is_some()
            && !self.selected_paths().is_empty()
            && self.draft.gate().all_ok()
    }

    /// 进入预演在途态。
    pub(in crate::shell) fn begin_preview(&mut self) {
        self.preview = Load::Loading;
        self.error = None;
    }
}

/// 回退候选检查点行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::shell) struct CheckpointRow {
    /// 检查点标识。
    pub(in crate::shell) id: String,
    /// 回合序号。
    pub(in crate::shell) turn_index: u32,
    /// 变更文件数。
    pub(in crate::shell) changed_files: u32,
    /// 创建时间（RFC3339 原文）。
    pub(in crate::shell) created_at: String,
}

impl CheckpointRow {
    /// 行标题：`Turn 3 · 5 个文件`。
    pub(in crate::shell) fn label(&self) -> String {
        format!("Turn {} · {} 个文件", self.turn_index, self.changed_files)
    }
}

/// 检查点回退状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::shell) struct RewindData {
    /// 目标工作区。
    pub(in crate::shell) workspace_id: Option<String>,
    /// 目标会话。
    pub(in crate::shell) session_id: Option<String>,
    /// 候选检查点。
    pub(in crate::shell) checkpoints: Load<Vec<CheckpointRow>>,
    /// 选中的检查点。
    pub(in crate::shell) selected: Option<String>,
    /// 服务端预演计划。
    pub(in crate::shell) preview: Load<RewindPlanPreview>,
    /// 用户是否已阅读安全检查点说明。
    pub(in crate::shell) acknowledged: bool,
    /// 上次失败原因。
    pub(in crate::shell) error: Option<String>,
}

impl RewindData {
    /// 准备目标；同目标重复打开不重复请求。
    pub(in crate::shell) fn prepare(&mut self, workspace_id: &str, session_id: &str) -> bool {
        if self.workspace_id.as_deref() == Some(workspace_id)
            && self.session_id.as_deref() == Some(session_id)
        {
            return false;
        }
        self.workspace_id = Some(workspace_id.to_owned());
        self.session_id = Some(session_id.to_owned());
        self.checkpoints = Load::Idle;
        self.selected = None;
        self.preview = Load::Idle;
        self.acknowledged = false;
        self.error = None;
        true
    }

    /// 选中检查点；变更选择必须作废既有预演（票据只对同一计划有效）。
    pub(in crate::shell) fn select(&mut self, id: &str) -> bool {
        if self.selected.as_deref() == Some(id) {
            return false;
        }
        self.selected = Some(id.to_owned());
        self.preview = Load::Idle;
        self.acknowledged = false;
        true
    }


    /// 是否可以预演。
    pub(in crate::shell) fn can_preview(&self) -> bool {
        self.selected.is_some() && self.workspace_id.is_some() && self.session_id.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn context() -> OverlayContext {
        OverlayContext {
            connected: true,
            diagnostics: true,
            native_history: true,
            devices: Vec::new(),
            magpie_managed: Some(true),
            available_clis: vec!["pi".to_owned()],
            pairing_transport: PairingTransportMode::LanDirect,
            workspaces: vec![WorkspaceChoice {
                id: "wks_1".to_owned(),
                project: "Soxu".to_owned(),
                branch: "main".to_owned(),
                path: "/work/soxu".to_owned(),
            }],
            sessions: vec![SessionChoice {
                id: "ses_1".to_owned(),
                title: "会话一".to_owned(),
                workspace_id: "wks_1".to_owned(),
            }],
            inbox: vec![
                InboxItem {
                    key: "a1".to_owned(),
                    session_id: "ses_1".to_owned(),
                    kind: InboxKind::Approval,
                    title: "shell".to_owned(),
                    project: Some("Soxu".to_owned()),
                },
                InboxItem {
                    key: "q1".to_owned(),
                    session_id: "ses_1".to_owned(),
                    kind: InboxKind::Input,
                    title: "选择方案".to_owned(),
                    project: Some("Soxu".to_owned()),
                },
            ],
        }
    }

    #[test]
    fn load_only_requests_when_not_ready() {
        let mut data = InspectorData::default();
        assert!(data.begin_diagnostics());
        assert!(data.diagnostics.is_loading());
        assert!(!data.begin_diagnostics(), "在途时不得重复请求");
        data.diagnostics = Load::Ready(EnvironmentDiagnostics::default());
        assert!(!data.begin_diagnostics(), "已就绪时不得重复请求");
        data.rescan_diagnostics();
        assert!(data.diagnostics.is_loading(), "显式重扫必须重新进入在途");
    }

    #[test]
    fn inbox_filter_confines_selection_and_tracks_unread() {
        let context = context();
        let mut inbox = InboxData::default();
        assert_eq!(inbox.visible(&context).len(), 2);
        inbox.toggle_selected("q1");
        assert_eq!(inbox.selected.as_deref(), Some("q1"));
        inbox.set_filter(InboxFilter::Approvals, &context);
        assert_eq!(
            inbox.selected.as_deref(),
            Some("a1"),
            "过滤掉选中项后必须收敛到首个可见项"
        );
        assert_eq!(inbox.visible(&context).len(), 1);
        assert!(inbox.acknowledge("a1"));
        assert!(!inbox.acknowledge("a1"), "已读标记必须幂等");
        assert_eq!(inbox.unread(&context), 1);
    }

    #[test]
    fn commit_selection_and_gate_drive_preview() {
        let mut commit = CommitData::default();
        assert!(commit.prepare(
            "wks_1",
            [
                ("src/main.rs".to_owned(), 4, 1),
                ("src/lib.rs".to_owned(), 2, 0)
            ]
        ));
        assert!(!commit.can_preview(), "缺少简述时门禁不通过");
        commit.draft.summary = "新增提交弹窗".to_owned();
        commit.draft.scope = "desktop".to_owned();
        assert_eq!(commit.selected_paths().len(), 2);
        assert!(commit.toggle("src/lib.rs"));
        assert_eq!(commit.selected_paths(), vec!["src/main.rs".to_owned()]);
        assert!(commit.can_preview());
        assert_eq!(commit.message(), "✨ feat(desktop): 新增提交弹窗");
        assert!(
            !commit.prepare("wks_1", [("ignored.rs".to_owned(), 1, 1)]),
            "同工作区重复准备不得覆盖用户输入"
        );
    }

    #[test]
    fn rewind_requires_fresh_preview_after_selection_change() {
        let mut rewind = RewindData::default();
        assert!(rewind.prepare("wks_1", "ses_1"));
        assert!(!rewind.prepare("wks_1", "ses_1"), "同目标不重复重置");
        assert!(rewind.select("ckpt_1"));
        assert!(!rewind.select("ckpt_1"), "重复选中不重置预演");
        rewind.preview = Load::Loading;
        assert!(rewind.select("ckpt_2"));
        assert!(rewind.preview.is_idle(), "换目标必须作废旧预演");
        assert!(!rewind.acknowledged);
        assert!(rewind.can_preview());
    }

}

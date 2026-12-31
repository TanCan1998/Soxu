//! 浮层数据域：诊断、提交、回退、配对、调度与分诊的纯内存状态。
//!
//! 设计约束（`pages/06-modals-onboarding-and-automation.md` §5）：
//! - 渲染线程只读内存状态；所有 RPC 由壳层按 [`Load`] 状态机发起，避免重复请求；
//! - 失败必须可读（`Load::Failed` 保留中文原因），绝不静默降级成空列表；
//! - 这里不持有 `Window`/`Context`，可在无 GPU 环境下完整单测。

use crate::i18n::wave_e2_text as e2;
use crate::i18n::{LocalizedStr, MsgKey, tr};
use std::collections::BTreeSet;

use soxu_protocol::{
    EnvironmentDiagnostics, NativeHistoryEntry, PairedDeviceSummary, PairingTransportMode,
};

/// 载入态：区分「尚未请求 / 进行中 / 成功 / 失败」。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Load<T> {
    /// 尚未请求。
    #[default]
    Idle,
    /// 请求在途。
    Loading,
    /// 成功载荷。
    Ready(T),
    /// 失败原因（外部/原始文本，可直接展示；切换语言保持原样）。
    Failed(String),
    /// UI 生成的结构化失败原因（按当前语言重渲染）。
    Localized {
        /// 当前语言渲染结果。
        text: String,
        /// 显式结构化来源。
        source: crate::i18n::LocalizedSource,
    },
}

impl<T> Load<T> {
    /// 由结构化 UI 来源构造失败态。
    pub(crate) fn localized(source: crate::i18n::LocalizedSource) -> Self {
        let text = source.render();
        Self::Localized { text, source }
    }

    /// 语言切换后仅重渲染带显式 UI 来源的失败原因；外部文本逐字保留。
    pub(crate) fn relocalize(&mut self) {
        if let Self::Localized { text, source } = self {
            *text = source.render();
        }
    }

    /// 是否从未请求。
    pub(crate) fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    /// 是否请求在途。
    pub(crate) fn is_loading(&self) -> bool {
        matches!(self, Self::Loading)
    }

    /// 失败原因。
    pub(crate) fn error(&self) -> Option<&str> {
        match self {
            Self::Failed(reason) => Some(reason.as_str()),
            Self::Localized { text, .. } => Some(text.as_str()),
            _ => None,
        }
    }

    /// 成功载荷。
    pub(crate) fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }
}

impl Load<EnvironmentDiagnostics> {
    /// 返回禁用原因的状态标识和当前语言文案。
    pub(crate) fn rescan_disabled_reason(
        &self,
        connected: bool,
        diagnostics_supported: bool,
    ) -> Option<(&'static str, &'static str)> {
        if !connected {
            Some(("offline", tr(MsgKey::DiagnosticsOffline.as_str())))
        } else if !diagnostics_supported {
            Some(("unavailable", e2::DIAGNOSTICS_UNAVAILABLE.text()))
        } else if self.is_loading() {
            Some(("loading", e2::DIAGNOSTICS_LOADING.text()))
        } else {
            None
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
    pub(in crate::shell) const fn label(self) -> LocalizedStr {
        match self {
            Self::Approval => e2::INBOX_APPROVAL_PENDING,
            Self::Input => e2::INBOX_ANSWER_PENDING,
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
    /// 当前目标是否为回环地址；未知时不得宣称局域网可达。
    pub(in crate::shell) endpoint_loopback: Option<bool>,
    /// 是否折叠诊断与历史中的主目录。
    pub(in crate::shell) redact_home: bool,
    /// 是否持有可投递重连命令的连接句柄。
    pub(in crate::shell) can_reconnect: bool,
    /// 是否协商了环境诊断能力。
    pub(in crate::shell) diagnostics: bool,
    /// 是否协商了原生历史能力。
    pub(in crate::shell) native_history: bool,
    /// 是否协商了受控 Git 写入能力（提交 / 回退执行）。
    pub(in crate::shell) git_write: bool,
    /// 是否协商了原生历史动作能力（恢复 / 分叉）。
    pub(in crate::shell) native_history_actions: bool,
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
    pub(in crate::shell) const fn label(self) -> LocalizedStr {
        match self {
            Self::All => e2::ALL,
            Self::Approvals => e2::INBOX_APPROVAL,
            Self::Inputs => e2::INBOX_QUESTION,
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
    pub(in crate::shell) fn visible<'a>(
        &'a self,
        context: &'a OverlayContext,
    ) -> Vec<&'a InboxItem> {
        context
            .inbox
            .iter()
            .filter(|item| self.filter.matches(item.kind))
            .collect()
    }

    /// 切换过滤，并在选中项被过滤掉时把选中收敛到首个可见项。
    pub(in crate::shell) fn set_filter(&mut self, filter: InboxFilter, context: &OverlayContext) {
        self.filter = filter;
        let still_visible = self.selected.as_deref().is_some_and(|key| {
            context
                .inbox
                .iter()
                .any(|item| item.key == key && filter.matches(item.kind))
        });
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

    /// 全部标为已读（只影响当前可见条目，不伪造服务端状态）。
    pub(in crate::shell) fn acknowledge_all(&mut self, context: &OverlayContext) -> usize {
        let keys: Vec<String> = self
            .visible(context)
            .into_iter()
            .map(|item| item.key.clone())
            .collect();
        let mut changed = 0;
        for key in keys {
            if self.acknowledged.insert(key) {
                changed += 1;
            }
        }
        changed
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

/// 配对载荷与其倒计时请求状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::shell) struct PairingData {
    /// 当前传输模式的载荷。
    pub(in crate::shell) offer: Load<super::PairingOffer>,
    /// 当前选择；与在途请求独立。
    pub(in crate::shell) desired: Option<PairingTransportMode>,
    /// 当前选择或重新生成的唯一代次。
    pub(in crate::shell) generation: u64,
    /// 唯一在途请求的模式与发出代次。
    pub(in crate::shell) in_flight: Option<(PairingTransportMode, u64)>,
    /// 正在吊销的设备标识（在途门控，避免重复下发）。
    pub(in crate::shell) revoking: Option<String>,
}

impl PairingData {
    /// 传输模式切换后旧载荷立即失效，避免两种模式的码混用。
    pub(in crate::shell) fn select_transport(&mut self, transport: PairingTransportMode) {
        if self.desired != Some(transport) {
            self.generation = self.generation.wrapping_add(1);
            self.desired = Some(transport);
            self.offer = if self.in_flight.is_some() {
                Load::Loading
            } else {
                Load::Idle
            };
        }
    }

    pub(in crate::shell) fn retarget(&mut self, transport: PairingTransportMode) -> bool {
        self.select_transport(transport);
        self.offer.is_idle() && self.begin_offer(transport)
    }

    pub(in crate::shell) fn begin_offer(&mut self, transport: PairingTransportMode) -> bool {
        self.select_transport(transport);
        if self.in_flight.is_some() {
            return false;
        }
        self.generation = self.generation.wrapping_add(1);
        self.in_flight = Some((transport, self.generation));
        self.offer = Load::Loading;
        true
    }

    pub(in crate::shell) fn reset_offer(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.desired = None;
        self.in_flight = None;
        self.offer = Load::Idle;
    }

    pub(in crate::shell) fn accept(&mut self, offer: super::PairingOffer) -> bool {
        if self.offer.is_loading() && self.desired == Some(offer.offer.transport) {
            self.offer = Load::Ready(offer);
            true
        } else {
            false
        }
    }

    /// 登记一笔在途吊销（已有一笔在途时拒绝，避免重复写）。
    pub(in crate::shell) fn begin_revoke(&mut self, device_id: &str) -> bool {
        if self.revoking.is_some() {
            return false;
        }
        self.revoking = Some(device_id.to_owned());
        true
    }

    /// 吊销结局回填：仅当回来的设备与在途设备一致时才收口。
    pub(in crate::shell) fn finish_revoke(&mut self, device_id: Option<&str>) -> bool {
        match (&self.revoking, device_id) {
            (Some(pending), Some(settled)) => {
                let hit = pending == settled;
                if hit {
                    self.revoking = None;
                }
                hit
            }
            (Some(_), None) => {
                self.revoking = None;
                true
            }
            (None, _) => false,
        }
    }

    /// 该设备是否正在吊销。
    pub(in crate::shell) fn is_revoking(&self, device_id: &str) -> bool {
        self.revoking.as_deref() == Some(device_id)
    }

    /// 剩余秒数，用于自驱倒计时。
    pub(in crate::shell) fn seconds_left(&self) -> Option<u64> {
        self.offer.ready().map(|offer| {
            let expires = offer.code.expires_at.min(offer.offer.expires_at);
            (expires - chrono::Utc::now())
                .num_milliseconds()
                .max(0)
                .unsigned_abs()
                .div_ceil(1000)
        })
    }
}

/// 原生历史恢复/分叉按钮的禁用原因（按优先级从环境到条目）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::shell) enum HistoryActionBlocker {
    /// 守护进程离线。
    Offline,
    /// 旧端未声明 `NativeHistoryActions`。
    CapabilityMissing,
    /// 已有恢复/分叉请求在途。
    InProgress,
    /// 条目标识不是服务端不透明句柄。
    InvalidHandle,
}

impl HistoryActionBlocker {
    /// 展示给用户的本地化原因。
    pub(in crate::shell) const fn label(self) -> crate::i18n::LocalizedStr {
        match self {
            Self::Offline => crate::i18n::LocalizedStr::new("history.action_offline"),
            Self::CapabilityMissing => {
                crate::i18n::LocalizedStr::new("history.action_capability_missing")
            }
            Self::InProgress => crate::i18n::LocalizedStr::new("history.action_in_progress"),
            Self::InvalidHandle => crate::i18n::LocalizedStr::new("history.action_invalid_handle"),
        }
    }
}

/// 结合连接/能力/在途状态与条目标识计算禁用原因。
pub(in crate::shell) fn history_action_blocker(
    context: &OverlayContext,
    data: &InspectorData,
    entry_id: &str,
) -> Option<HistoryActionBlocker> {
    if !context.connected {
        return Some(HistoryActionBlocker::Offline);
    }
    if !context.native_history_actions {
        return Some(HistoryActionBlocker::CapabilityMissing);
    }
    if data.history_action.is_some() {
        return Some(HistoryActionBlocker::InProgress);
    }
    if soxu_protocol::NativeHistoryEntryId::try_from(entry_id.to_owned()).is_err() {
        return Some(HistoryActionBlocker::InvalidHandle);
    }
    None
}

/// 原生历史动作在途记录：同一时刻只允许一个恢复/分叉请求。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::shell) struct NativeHistoryInFlight {
    /// 目标脱敏历史条目句柄原文。
    pub(in crate::shell) entry_id: String,
    /// 动作种类。
    pub(in crate::shell) action: crate::ui::requests::NativeHistoryAction,
    /// 发起时所属的握手代次。
    pub(in crate::shell) generation: u64,
}

/// 启动环境透视器状态。
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::shell) struct InspectorData {
    /// 环境诊断。
    pub(in crate::shell) diagnostics: Load<EnvironmentDiagnostics>,
    /// 最近一次当前连接诊断的完成时刻（单调时钟）。
    pub(in crate::shell) last_diagnostics_completed: Option<std::time::Instant>,
    /// 最近一次握手的代次；不随手动重扫推进。
    pub(in crate::shell) connection_generation: u64,
    /// 原生历史。
    pub(in crate::shell) history: Load<Vec<NativeHistoryEntry>>,
    /// 历史过滤词。
    pub(in crate::shell) history_query: String,
    /// 是否展开原生历史分组。
    pub(in crate::shell) show_history: bool,
    /// 在途的原生历史动作。
    pub(in crate::shell) history_action: Option<NativeHistoryInFlight>,
    /// 原生历史动作最近失败原因（已脱敏）。
    pub(in crate::shell) history_action_error: Option<String>,
    /// 动作失败的显式 UI 来源；外部/服务端文本为 `None`。
    pub(in crate::shell) history_action_error_source: Option<crate::i18n::LocalizedSource>,
}

impl InspectorData {
    /// 登记一笔在途原生历史动作；已有在途动作时拒绝。
    pub(in crate::shell) fn begin_history_action(
        &mut self,
        entry_id: String,
        action: crate::ui::requests::NativeHistoryAction,
        generation: u64,
    ) -> bool {
        if self.history_action.is_some() {
            return false;
        }
        self.history_action = Some(NativeHistoryInFlight {
            entry_id,
            action,
            generation,
        });
        self.history_action_error = None;
        self.history_action_error_source = None;
        true
    }

    /// 结算与在途记录匹配的动作；迟到的旧代次记录不得清掉新请求。
    pub(in crate::shell) fn finish_history_action(
        &mut self,
        entry_id: &str,
        action: crate::ui::requests::NativeHistoryAction,
        generation: u64,
    ) -> bool {
        let matches = self.history_action.as_ref().is_some_and(|pending| {
            pending.entry_id == entry_id
                && pending.action == action
                && pending.generation == generation
        });
        if matches {
            self.history_action = None;
        }
        matches
    }

    /// 申请诊断：仅当未请求或在途时返回 `false`（避免重复请求）。
    pub(in crate::shell) fn begin_diagnostics(&mut self) -> bool {
        // 首屏/显示触发只处理 Idle；失败后由显式重扫或独立周期时钟重试。
        if !self.diagnostics.is_idle() {
            return false;
        }
        self.diagnostics = Load::Loading;
        true
    }

    /// 用户显式刷新历史：先复位终态再请求。
    pub(in crate::shell) fn force_history(&mut self) {
        self.history = Load::Idle;
    }

    /// 强制重扫诊断（用户点击「重新探测」）。
    pub(in crate::shell) fn rescan_diagnostics(&mut self) {
        self.diagnostics = Load::Loading;
    }

    /// 申请历史清单。
    pub(in crate::shell) fn begin_history(&mut self, query: String) -> bool {
        self.history_query = query;
        // 与诊断一致：失败是稳定终态，只有用户显式刷新才重新进入在途。
        if !self.history.is_idle() {
            return false;
        }
        self.history = Load::Loading;
        true
    }
}

mod git;
pub(in crate::shell) use git::{CheckpointRow, CommitData, RewindData, RewindScope};

#[cfg(test)]
mod tests;

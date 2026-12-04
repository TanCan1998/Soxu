//! `Scripts` 页签（Soxu #308）：受管脚本清单、运行态与风险确认。
//!
//! 语义边界：
//! - **不编造**：风险等级、工作目录策略、状态、退出码、耗时全部来自协议字段；
//!   缺失即「未知」，绝不用默认值冒充；
//! - **高风险逐次确认**：`ScriptRiskLevel::requires_approval()` 为真时先进入确认态，
//!   确认文案必须包含脚本名 + 风险等级 + 具体风险点；
//! - **停止分两档**：温和（先发停止信号）与强制（立即终止进程树），后者必须解释后果；
//! - **事件覆盖乐观态**：点启动/停止先落乐观态，服务端生命周期事件到达后以事件为准。

use chrono::{DateTime, Utc};
use soxu_protocol::{
    ManagedScriptEntry, ScriptLifecycleEvent, ScriptLifecyclePhase, ScriptManifestListing,
    ScriptRiskLevel, ScriptRunSnapshot, ScriptRunState, ScriptWorkdirPolicy,
};

use super::RightPanelEmpty;

/// 脚本清单加载态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ScriptsLoadState {
    /// 尚未请求。
    #[default]
    Idle,
    /// 拉取中。
    Loading,
    /// 已就绪（可能没有脚本）。
    Ready,
    /// 拉取失败。
    Failed {
        /// 脱敏错误摘要。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// 能力位未协商（可执行降级）。
    Unavailable {
        /// 降级原因。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// 权限/策略拒绝（需要更高权限）。
    Denied {
        /// 拒绝原因。
        summary: String,
        /// 需要的权限说明。
        remediation: String,
    },
}

impl ScriptsLoadState {
    /// 是否为可直接渲染列表的状态。
    pub fn is_ready(&self) -> bool {
        matches!(self, Self::Ready)
    }

    /// 错误体（失败/降级/拒绝）。
    pub fn error(&self) -> Option<(&str, &str)> {
        match self {
            Self::Failed {
                summary,
                remediation,
            }
            | Self::Unavailable {
                summary,
                remediation,
            }
            | Self::Denied {
                summary,
                remediation,
            } => Some((summary.as_str(), remediation.as_str())),
            Self::Idle | Self::Loading | Self::Ready => None,
        }
    }
}

/// 单次运行视图（快照或生命周期事件驱动的唯一运行状态来源）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptRunView {
    /// 服务端签发的运行 ID；乐观态未知时为空串。
    pub run_id: String,
    /// 运行状态。
    pub state: ScriptRunState,
    /// 退出码（仅终态有意义）。
    pub exit_code: Option<i32>,
    /// 开始时间。
    pub started_at: Option<DateTime<Utc>>,
    /// 结束时间。
    pub finished_at: Option<DateTime<Utc>>,
    /// 客户端刚点下按钮、服务端事件尚未覆盖的乐观态。
    pub optimistic: bool,
}

impl ScriptRunView {
    /// 由服务端快照构造（非乐观）。
    pub fn from_snapshot(snapshot: &ScriptRunSnapshot) -> Self {
        Self {
            run_id: snapshot.run_id.clone(),
            state: snapshot.state,
            exit_code: snapshot.exit_code,
            started_at: snapshot.started_at,
            finished_at: snapshot.finished_at,
            optimistic: false,
        }
    }

    /// 乐观启动态：`run_id` 尚不可知，`started_at` 用本地时刻占位并在字段注释中声明。
    pub fn optimistic_start(now: DateTime<Utc>) -> Self {
        Self {
            run_id: String::new(),
            state: ScriptRunState::Running,
            exit_code: None,
            started_at: Some(now),
            finished_at: None,
            optimistic: true,
        }
    }

    /// 乐观停止态：保留原 `run_id`，只改状态。
    pub fn optimistic_stopping(&self) -> Self {
        Self {
            state: ScriptRunState::Stopping,
            optimistic: true,
            ..self.clone()
        }
    }

    /// 是否处于可以停止的状态。
    pub fn is_active(&self) -> bool {
        matches!(
            self.state,
            ScriptRunState::Queued | ScriptRunState::Running | ScriptRunState::Stopping
        )
    }

    /// 是否终态。
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            ScriptRunState::Exited | ScriptRunState::Failed | ScriptRunState::Cancelled
        )
    }

    /// 耗时（毫秒）：**只有终态**才给出，运行中不猜。
    pub fn duration_ms(&self) -> Option<i64> {
        if !self.is_terminal() {
            return None;
        }
        let (start, end) = (self.started_at?, self.finished_at?);
        Some((end - start).num_milliseconds())
    }

    /// 状态中文标签。
    pub fn state_label(&self) -> &'static str {
        match self.state {
            ScriptRunState::Queued => "排队中",
            ScriptRunState::Running => "运行中",
            ScriptRunState::Stopping => "停止中",
            ScriptRunState::Exited => "已退出",
            ScriptRunState::Failed => "失败",
            ScriptRunState::Cancelled => "已取消",
        }
    }
}

/// 清单条目 + 最近一次运行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptEntryView {
    /// 协议清单条目（风险/工作目录/参数策略的唯一来源）。
    pub script: ManagedScriptEntry,
    /// 最近一次运行态（客户端启动后才有）。
    pub run: Option<ScriptRunView>,
    /// 最近一次动作失败原因（服务端错误摘要，成功后被清空）。
    pub last_error: Option<String>,
}

impl ScriptEntryView {
    /// 脚本展示名。
    pub fn name(&self) -> &str {
        &self.script.display_name
    }

    /// 风险等级。
    pub fn risk(&self) -> ScriptRiskLevel {
        self.script.risk
    }

    /// 风险中文标签。
    pub fn risk_label(&self) -> &'static str {
        match self.script.risk {
            ScriptRiskLevel::Low => "低",
            ScriptRiskLevel::Medium => "中",
            ScriptRiskLevel::High => "高",
            ScriptRiskLevel::Critical => "严重",
        }
    }

    /// 是否高风险（需要逐次确认）。
    pub fn requires_approval(&self) -> bool {
        self.script.risk.requires_approval()
    }

    /// 工作目录策略文案。
    pub fn workdir_label(&self) -> String {
        match &self.script.workdir {
            ScriptWorkdirPolicy::WorkspaceRoot => "工作区根目录".to_owned(),
            ScriptWorkdirPolicy::Subdirectory { relative_path } => {
                format!("子目录 {}", relative_path.as_str())
            }
        }
    }

    /// 命令展示：程序 + 固定参数（不含透传参数，避免承诺未提交的内容）。
    pub fn command_label(&self) -> String {
        let mut parts = vec![self.script.program.as_str().to_owned()];
        parts.extend(
            self.script
                .argument_policy
                .fixed_arguments
                .as_slice()
                .iter()
                .map(|argument| argument.as_str().to_owned()),
        );
        parts.join(" ")
    }

    /// 运行态是否活跃。
    pub fn run_active(&self) -> bool {
        self.run.as_ref().is_some_and(ScriptRunView::is_active)
    }
}

/// 待确认的脚本动作。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptConfirm {
    /// 高风险启动确认。
    Start {
        /// 条目下标。
        index: usize,
    },
    /// 强制停止确认（会立即终止进程树）。
    ForceStop {
        /// 条目下标。
        index: usize,
    },
}

/// 启动决策的结果（用于断言与诊断）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartDecision {
    /// 直接启动（低/中风险）。
    Start {
        /// 脚本标识。
        script_id: String,
    },
    /// 高风险：需要先确认，不产生任何副作用。
    NeedsConfirm,
    /// 已在运行：不重复启动。
    AlreadyRunning,
    /// 条目不存在。
    Missing,
}

/// 停止决策的结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopDecision {
    /// 温和停止（已落乐观态）。
    Stop {
        /// 运行 ID。
        run_id: String,
    },
    /// 强制停止：需要先确认。
    NeedsConfirm,
    /// 没有可停止的运行。
    NotRunning,
}

/// 脚本详情（只读）：清单字段 + 最近一次运行 + 可选的在途快照。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptDetail {
    /// 条目下标。
    pub index: usize,
    /// 服务端 `InspectScript` 返回的最新快照（有运行 ID 时才请求）。
    pub snapshot: Option<ScriptRunSnapshot>,
    /// 在途请求代号（陈旧响应丢弃）。
    pub token: Option<String>,
    /// 请求失败时的可执行错误。
    pub error: Option<(String, String)>,
}

/// 脚本页签完整状态。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScriptsState {
    /// 当前按脚本名称或标识筛选的内容。
    pub filter: String,
    /// 展示用清单文件名（服务端给出，固定 `paseo.json`）。
    pub manifest_file: String,
    /// 清单加载态。
    pub load: ScriptsLoadState,
    /// 脚本条目。
    pub entries: Vec<ScriptEntryView>,
    /// 当前选中行。
    pub selected: Option<usize>,
    /// 待确认动作。
    pub confirm: Option<ScriptConfirm>,
    /// 最近一次清单请求代号（陈旧响应丢弃）。
    pub list_token: Option<String>,
    /// 每个脚本最近一次启动/停止请求代号（`script_id → request_id`）。
    pub action_tokens: std::collections::BTreeMap<String, String>,
    /// 当前打开的详情面板（只读）。
    pub detail: Option<ScriptDetail>,
}

impl ScriptsState {
    /// 登记一次清单请求。
    pub fn begin_list(&mut self, token: Option<String>) {
        self.load = ScriptsLoadState::Loading;
        self.list_token = token;
    }

    /// 权威工作区切换时的失效：清清单、选中、确认态与全部在途令牌。
    pub fn reset_for_workspace(&mut self) {
        self.load = ScriptsLoadState::Idle;
        self.entries.clear();
        self.selected = None;
        self.confirm = None;
        self.list_token = None;
        self.action_tokens.clear();
    }

    /// 应用清单结果；`request_id` 不匹配当前代号时判为陈旧并丢弃。
    pub fn apply_listing(&mut self, request_id: &str, listing: &ScriptManifestListing) -> bool {
        if self.list_token.as_deref() != Some(request_id) {
            return false;
        }
        self.manifest_file = listing.manifest_file.clone();
        // 保留已存在的运行态：清单刷新不应清掉正在跑的脚本状态。
        let previous: std::collections::BTreeMap<&str, Option<ScriptRunView>> = self
            .entries
            .iter()
            .map(|entry| (entry.script.script_id.as_str(), entry.run.clone()))
            .collect();
        self.entries = listing
            .scripts
            .iter()
            .cloned()
            .map(|script| {
                let run = previous.get(script.script_id.as_str()).cloned().flatten();
                ScriptEntryView {
                    script,
                    run,
                    last_error: None,
                }
            })
            .collect();
        self.load = ScriptsLoadState::Ready;
        if self.entries.is_empty() {
            self.selected = None;
        } else if self
            .selected
            .is_none_or(|index| index >= self.entries.len())
        {
            self.selected = Some(0);
        }
        true
    }

    /// 应用清单失败（陈旧请求的失败不覆盖新结果）。
    ///
    /// `request_id = None` 表示请求在发送阶段就失败（还没有登记 ID）。
    pub fn fail_list(&mut self, request_id: Option<&str>, state: ScriptsLoadState) -> bool {
        if let Some(id) = request_id
            && self.list_token.as_deref() != Some(id)
        {
            return false;
        }
        self.load = state;
        self.entries.clear();
        self.selected = None;
        self.confirm = None;
        true
    }

    /// 应用一次运行快照（响应或事件）：事件到达即覆盖乐观态。
    pub fn apply_run(&mut self, snapshot: &ScriptRunSnapshot) -> bool {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.script.script_id == snapshot.script_id)
        else {
            return false;
        };
        entry.run = Some(ScriptRunView::from_snapshot(snapshot));
        entry.last_error = None;
        self.action_tokens.remove(snapshot.script_id.as_str());
        true
    }

    /// 应用生命周期事件：相位与快照必须一致，事件即事实。
    pub fn apply_event(&mut self, event: &ScriptLifecycleEvent) -> bool {
        let applied = self.apply_run(&event.run);
        if applied {
            // 事件到达后，任何与该脚本相关的确认都失效。
            if let Some(ScriptConfirm::Start { index }) = self.confirm
                && self
                    .entries
                    .get(index)
                    .is_some_and(|entry| entry.script.script_id == event.run.script_id)
            {
                self.confirm = None;
            }
            debug_assert_eq!(
                phase_of(event.phase),
                Some(event.run.state),
                "生命周期相位与快照状态必须一致"
            );
        }
        applied
    }

    /// 动作失败：把乐观态收敛为失败终态，并保留错误摘要供行内展示。
    pub fn mark_failed(&mut self, script_id: &str, summary: String) {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.script.script_id.as_str() == script_id)
        else {
            return;
        };
        let mut run = entry.run.clone().unwrap_or(ScriptRunView {
            run_id: String::new(),
            state: ScriptRunState::Failed,
            exit_code: None,
            started_at: None,
            finished_at: None,
            optimistic: false,
        });
        run.state = ScriptRunState::Failed;
        run.optimistic = false;
        run.finished_at = Some(Utc::now());
        entry.run = Some(run);
        entry.last_error = Some(summary);
    }

    /// 打开某条目的详情；有运行 ID 时返回它，由壳层发起 `InspectScript`。
    ///
    /// `detail.token` **不**在这里写入：它必须是 RPC `request_id`
    /// （由 [`Self::set_inspect_token`] 在请求发出后登记），`run_id` 只用于展示与查询。
    pub fn open_detail(&mut self, index: usize) -> Option<String> {
        let entry = self.entries.get(index)?;
        let run_id = entry
            .run
            .as_ref()
            .map(|run| run.run_id.clone())
            .filter(|run_id| !run_id.is_empty());
        self.selected = Some(index);
        self.detail = Some(ScriptDetail {
            index,
            snapshot: None,
            token: None,
            error: None,
        });
        run_id
    }

    /// 登记在途 `InspectScript` 的 `request_id`（陈旧响应按它丢弃）。
    pub fn set_inspect_token(&mut self, request_id: String) {
        if let Some(detail) = self.detail.as_mut() {
            detail.token = Some(request_id);
        }
    }

    /// 关闭详情面板。
    pub fn close_detail(&mut self) {
        self.detail = None;
    }

    /// 应用 `InspectScript` 结果；`request_id` 不匹配当前详情代号时丢弃。
    pub fn apply_inspected(&mut self, request_id: &str, snapshot: &ScriptRunSnapshot) -> bool {
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        if detail.token.as_deref() != Some(request_id) {
            return false;
        }
        detail.snapshot = Some(snapshot.clone());
        detail.error = None;
        // 详情快照同时刷新列表里的运行态，保持两处一致。
        self.apply_run(snapshot);
        true
    }

    /// 详情请求失败（陈旧失败不覆盖新详情）。
    pub fn fail_inspected(
        &mut self,
        request_id: Option<&str>,
        summary: String,
        remediation: String,
    ) -> bool {
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        if let Some(id) = request_id
            && detail.token.as_deref() != Some(id)
        {
            return false;
        }
        detail.error = Some((summary, remediation));
        true
    }

    /// 详情面板当前展示的运行快照（优先在途结果，其次列表运行态）。
    pub fn detail_run(&self) -> Option<ScriptRunSnapshot> {
        let detail = self.detail.as_ref()?;
        if let Some(snapshot) = &detail.snapshot {
            return Some(snapshot.clone());
        }
        let entry = self.entries.get(detail.index)?;
        let run = entry.run.as_ref()?;
        Some(ScriptRunSnapshot {
            run_id: run.run_id.clone(),
            workspace_id: String::new(),
            script_id: entry.script.script_id.clone(),
            state: run.state,
            exit_code: run.exit_code,
            started_at: run.started_at,
            finished_at: run.finished_at,
            idempotency_key: None,
        })
    }

    /// 选中条目。
    pub fn selected_entry(&self) -> Option<&ScriptEntryView> {
        self.selected.and_then(|index| self.entries.get(index))
    }

    /// 可见脚本在原始清单中的下标，供绘制与键盘导航共享。
    pub fn filtered_indices(&self) -> Vec<usize> {
        let needle = self.filter.trim().to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                (entry.name().to_lowercase().contains(&needle)
                    || entry
                        .script
                        .script_id
                        .as_str()
                        .to_lowercase()
                        .contains(&needle))
                .then_some(index)
            })
            .collect()
    }

    /// 选择移动（仅在可见结果中夹紧）。
    pub fn select_step(&mut self, delta: i32) {
        let visible = self.filtered_indices();
        if visible.is_empty() {
            self.selected = None;
            return;
        }
        let current = self
            .selected
            .and_then(|selected| visible.iter().position(|index| *index == selected));
        let next = match current {
            Some(current) => current
                .saturating_add_signed(delta as isize)
                .min(visible.len() - 1),
            None => (delta.max(0) as usize).min(visible.len() - 1),
        };
        self.selected = visible.get(next).copied();
    }

    /// 请求启动：高风险先进入确认态（**不**产生副作用），否则落乐观态并返回脚本标识。
    pub fn request_start(&mut self, index: usize, now: DateTime<Utc>) -> StartDecision {
        let Some(entry) = self.entries.get(index) else {
            return StartDecision::Missing;
        };
        if entry.run_active() {
            return StartDecision::AlreadyRunning;
        }
        if entry.requires_approval() {
            self.selected = Some(index);
            self.confirm = Some(ScriptConfirm::Start { index });
            return StartDecision::NeedsConfirm;
        }
        let script_id = entry.script.script_id.as_str().to_owned();
        let entry = &mut self.entries[index];
        entry.run = Some(ScriptRunView::optimistic_start(now));
        self.selected = Some(index);
        StartDecision::Start { script_id }
    }

    /// 确认高风险启动（返回脚本标识）。
    pub fn confirm_start(&mut self, now: DateTime<Utc>) -> Option<String> {
        let Some(ScriptConfirm::Start { index }) = self.confirm.clone() else {
            return None;
        };
        let entry = self.entries.get_mut(index)?;
        let script_id = entry.script.script_id.as_str().to_owned();
        entry.run = Some(ScriptRunView::optimistic_start(now));
        self.confirm = None;
        Some(script_id)
    }

    /// 请求温和停止：直接落乐观态。
    pub fn request_stop(&mut self, index: usize) -> StopDecision {
        let Some(entry) = self.entries.get(index) else {
            return StopDecision::NotRunning;
        };
        let Some(run) = entry.run.as_ref().filter(|run| run.is_active()) else {
            return StopDecision::NotRunning;
        };
        if run.run_id.is_empty() {
            // 乐观态还没拿到 run_id：不能伪造一个 ID 去停止。
            return StopDecision::NotRunning;
        }
        let run_id = run.run_id.clone();
        let stopping = run.optimistic_stopping();
        self.entries[index].run = Some(stopping);
        self.selected = Some(index);
        StopDecision::Stop { run_id }
    }

    /// 请求强制停止：先进入确认态。
    pub fn request_force_stop(&mut self, index: usize) -> StopDecision {
        let Some(entry) = self.entries.get(index) else {
            return StopDecision::NotRunning;
        };
        if !entry.run_active() {
            return StopDecision::NotRunning;
        }
        self.selected = Some(index);
        self.confirm = Some(ScriptConfirm::ForceStop { index });
        StopDecision::NeedsConfirm
    }

    /// 确认强制停止（返回运行 ID）。
    pub fn confirm_force_stop(&mut self) -> Option<String> {
        let Some(ScriptConfirm::ForceStop { index }) = self.confirm.clone() else {
            return None;
        };
        let run = self.entries.get(index)?.run.clone()?;
        if run.run_id.is_empty() {
            self.confirm = None;
            return None;
        }
        let stopping = run.optimistic_stopping();
        self.entries[index].run = Some(stopping);
        self.confirm = None;
        Some(run.run_id)
    }

    /// 取消确认。
    pub fn cancel_confirm(&mut self) {
        self.confirm = None;
    }

    /// 确认栏文案（标题、风险/后果说明）。
    pub fn confirm_copy(&self) -> Option<(String, String)> {
        let confirm = self.confirm.as_ref()?;
        match confirm {
            ScriptConfirm::Start { index } => {
                let entry = self.entries.get(*index)?;
                Some((
                    format!("确认启动「{}」？", entry.name()),
                    format!(
                        "风险等级：{}；工作目录：{}；命令：{}。高风险脚本会真实执行本地程序，可能修改文件或占用端口，请确认脚本内容可信。",
                        entry.risk_label(),
                        entry.workdir_label(),
                        entry.command_label()
                    ),
                ))
            }
            ScriptConfirm::ForceStop { index } => {
                let entry = self.entries.get(*index)?;
                Some((
                    format!("强制停止「{}」？", entry.name()),
                    "强制停止会立即终止整个进程树，不再等待温和退出；未落盘的输出与临时文件可能丢失，服务端口会立刻断开。"
                        .to_owned(),
                ))
            }
        }
    }

    /// 空态（清单级）。
    pub fn empty_state(&self) -> Option<RightPanelEmpty> {
        match &self.load {
            ScriptsLoadState::Idle => Some(RightPanelEmpty {
                title: "尚未读取脚本清单".to_owned(),
                description: "切到「脚本」页签会自动读取工作区的 paseo.json".to_owned(),
                is_error: false,
                remediation: Some("选中工作区后点刷新".to_owned()),
            }),
            ScriptsLoadState::Loading => Some(RightPanelEmpty {
                title: "正在读取脚本清单".to_owned(),
                description: "清单在后台读取，界面保持可交互".to_owned(),
                is_error: false,
                remediation: None,
            }),
            ScriptsLoadState::Failed {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: "脚本清单不可用".to_owned(),
                description: summary.clone(),
                is_error: true,
                remediation: Some(remediation.clone()),
            }),
            ScriptsLoadState::Unavailable {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: "守护进程未开启脚本能力".to_owned(),
                description: summary.clone(),
                is_error: false,
                remediation: Some(remediation.clone()),
            }),
            ScriptsLoadState::Denied {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: "当前权限不足以运行脚本".to_owned(),
                description: summary.clone(),
                is_error: true,
                remediation: Some(remediation.clone()),
            }),
            ScriptsLoadState::Ready => {
                if self.entries.is_empty() {
                    Some(RightPanelEmpty {
                        title: "该工作区没有受管脚本".to_owned(),
                        description: if self.manifest_file.is_empty() {
                            "未找到 paseo.json".to_owned()
                        } else {
                            format!("{} 里没有声明可运行的脚本", self.manifest_file)
                        },
                        is_error: false,
                        remediation: Some(
                            "在工作区根目录的 paseo.json 中声明 scripts（程序 + 固定参数 + 风险等级），保存后点刷新"
                                .to_owned(),
                        ),
                    })
                } else {
                    None
                }
            }
        }
    }

    /// 单条运行的附加信息（退出码 / 耗时），只在真正存在时返回。
    pub fn run_details(entry: &ScriptEntryView) -> Vec<String> {
        let Some(run) = &entry.run else {
            return Vec::new();
        };
        let mut details = Vec::new();
        if run.is_terminal() {
            match run.exit_code {
                Some(code) => details.push(format!("退出码 {code}")),
                None => details.push("退出码未知".to_owned()),
            }
            match run.duration_ms() {
                Some(ms) => details.push(format!("耗时 {}", format_duration(ms))),
                None => details.push("耗时未知".to_owned()),
            }
        } else if run.optimistic {
            details.push("等待服务端确认".to_owned());
        }
        details
    }
}

/// 毫秒时长的人类可读格式。
pub fn format_duration(ms: i64) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} s", ms as f64 / 1_000.0)
    } else {
        let minutes = ms / 60_000;
        let seconds = (ms % 60_000) as f64 / 1_000.0;
        format!("{minutes}m {seconds:.0}s")
    }
}

/// 生命周期相位与其运行态是否一致（用于文档化断言）。
pub fn phase_of(phase: ScriptLifecyclePhase) -> Option<ScriptRunState> {
    match phase {
        ScriptLifecyclePhase::Queued => Some(ScriptRunState::Queued),
        ScriptLifecyclePhase::Started => Some(ScriptRunState::Running),
        ScriptLifecyclePhase::Exited => Some(ScriptRunState::Exited),
        ScriptLifecyclePhase::Failed => Some(ScriptRunState::Failed),
        // `Stopped` 在协议里对应 Cancelled 终态。
        ScriptLifecyclePhase::Stopped => Some(ScriptRunState::Cancelled),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use soxu_protocol::{
        ScriptArgumentPolicy, ScriptEnvPolicy, ScriptFixedArguments, ScriptId,
        ScriptManifestListing, ScriptProgram,
    };

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0)
            .single()
            .expect("固定时刻")
    }

    fn entry(id: &str, risk: ScriptRiskLevel) -> ManagedScriptEntry {
        ManagedScriptEntry {
            script_id: ScriptId::try_from(id.to_owned()).expect("合法 ID"),
            display_name: format!("脚本 {id}"),
            description: None,
            program: ScriptProgram::try_from("cargo".to_owned()).expect("合法程序"),
            argument_policy: ScriptArgumentPolicy {
                fixed_arguments: ScriptFixedArguments::try_from(Vec::new()).expect("空参数"),
                accepts_user_arguments: false,
                max_user_arguments: 0,
                max_user_argument_bytes: 1,
            },
            workdir: ScriptWorkdirPolicy::WorkspaceRoot,
            env_policy: ScriptEnvPolicy::default(),
            risk,
            service: false,
            timeout_seconds: Some(60),
        }
    }

    fn listing(scripts: Vec<ManagedScriptEntry>) -> ScriptManifestListing {
        ScriptManifestListing {
            workspace_id: "w1".to_owned(),
            manifest_file: "paseo.json".to_owned(),
            scripts,
        }
    }

    fn snapshot(script_id: &str, state: ScriptRunState) -> ScriptRunSnapshot {
        ScriptRunSnapshot {
            run_id: "run-1".to_owned(),
            workspace_id: "w1".to_owned(),
            script_id: ScriptId::try_from(script_id.to_owned()).expect("合法 ID"),
            state,
            exit_code: None,
            started_at: Some(now()),
            finished_at: None,
            idempotency_key: None,
        }
    }

    fn ready(scripts: Vec<ManagedScriptEntry>) -> ScriptsState {
        let mut state = ScriptsState::default();
        state.begin_list(Some("desktop-rpc-1".to_owned()));
        assert!(state.apply_listing("desktop-rpc-1", &listing(scripts)));
        state
    }

    /// 高风险必须逐次确认：确认前不产生任何副作用。
    #[test]
    fn high_risk_start_requires_confirmation_first() {
        let mut state = ready(vec![entry("risky", ScriptRiskLevel::High)]);
        assert_eq!(
            state.request_start(0, now()),
            StartDecision::NeedsConfirm,
            "高风险不得直接启动"
        );
        assert!(state.entries[0].run.is_none(), "确认前不得落乐观态");
        let (title, detail) = state.confirm_copy().expect("必须给出确认文案");
        assert!(
            title.contains("脚本 risky"),
            "确认标题必须含脚本名：{title}"
        );
        assert!(detail.contains("高"), "确认文案必须含风险等级：{detail}");
        assert!(detail.contains("cargo"), "确认文案必须含实际命令：{detail}");

        let script_id = state.confirm_start(now()).expect("确认后应启动");
        assert_eq!(script_id, "risky");
        assert!(state.entries[0].run.is_some());
        assert!(state.confirm.is_none());
    }

    /// 低风险直接启动并落乐观态；已在运行时不重复启动。
    #[test]
    fn low_risk_start_is_immediate_and_not_repeated() {
        let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
        assert_eq!(
            state.request_start(0, now()),
            StartDecision::Start {
                script_id: "dev".to_owned()
            }
        );
        let run = state.entries[0].run.clone().expect("乐观态");
        assert!(run.optimistic);
        assert_eq!(run.state, ScriptRunState::Running);
        assert!(run.run_id.is_empty(), "乐观态不得伪造 run_id");

        assert_eq!(state.request_start(0, now()), StartDecision::AlreadyRunning);
    }

    /// 事件到达后覆盖乐观态，并带上真实退出码与耗时。
    #[test]
    fn lifecycle_event_overrides_optimistic_run() {
        let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
        state.request_start(0, now());

        let mut run = snapshot("dev", ScriptRunState::Exited);
        run.exit_code = Some(0);
        run.finished_at = Some(now() + chrono::Duration::milliseconds(2_500));
        let event = ScriptLifecycleEvent {
            phase: ScriptLifecyclePhase::Exited,
            run,
            occurred_at: now(),
        };
        assert!(state.apply_event(&event));
        let view = state.entries[0].run.clone().expect("运行态");
        assert!(!view.optimistic, "事件必须覆盖乐观态");
        assert_eq!(view.exit_code, Some(0));
        assert_eq!(view.duration_ms(), Some(2_500));
        assert_eq!(
            ScriptsState::run_details(&state.entries[0]),
            vec!["退出码 0".to_owned(), "耗时 2.5 s".to_owned()]
        );
    }

    /// 运行中不给耗时、不给退出码（不得凭空补值）。
    #[test]
    fn running_state_has_no_exit_code_or_duration() {
        let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
        state.apply_run(&snapshot("dev", ScriptRunState::Running));
        let view = state.entries[0].run.clone().expect("运行态");
        assert_eq!(view.exit_code, None);
        assert_eq!(view.duration_ms(), None);
        assert_eq!(
            ScriptsState::run_details(&state.entries[0]),
            Vec::<String>::new()
        );
    }

    /// 温和停止直接落 Stopping；强制停止必须先确认并解释后果。
    #[test]
    fn stop_paths_distinguish_gentle_and_forced() {
        let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
        state.apply_run(&snapshot("dev", ScriptRunState::Running));

        assert_eq!(
            state.request_stop(0),
            StopDecision::Stop {
                run_id: "run-1".to_owned()
            }
        );
        assert_eq!(
            state.entries[0].run.as_ref().map(|run| run.state),
            Some(ScriptRunState::Stopping)
        );

        state.apply_run(&snapshot("dev", ScriptRunState::Running));
        assert_eq!(state.request_force_stop(0), StopDecision::NeedsConfirm);
        let (title, detail) = state.confirm_copy().expect("强制停止要确认");
        assert!(title.contains("强制停止"));
        assert!(detail.contains("进程树"), "必须说明后果：{detail}");
        assert_eq!(state.confirm_force_stop().as_deref(), Some("run-1"));
        assert_eq!(
            state.entries[0].run.as_ref().map(|run| run.state),
            Some(ScriptRunState::Stopping)
        );
    }

    /// 没有运行 ID 时不得伪造停止请求。
    #[test]
    fn optimistic_run_without_id_cannot_be_stopped() {
        let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
        state.request_start(0, now());
        assert_eq!(state.request_stop(0), StopDecision::NotRunning);
    }

    /// 清单陈旧响应丢弃；刷新保留正在跑的运行态。
    #[test]
    fn stale_listing_is_dropped_and_runs_survive_refresh() {
        let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
        state.apply_run(&snapshot("dev", ScriptRunState::Running));

        state.begin_list(Some("desktop-rpc-2".to_owned()));
        assert!(
            !state.apply_listing("desktop-rpc-1", &listing(vec![])),
            "旧清单必须丢弃"
        );
        assert_eq!(state.entries.len(), 1, "旧响应不得清空清单");

        assert!(state.apply_listing(
            "desktop-rpc-2",
            &listing(vec![entry("dev", ScriptRiskLevel::Medium)])
        ));
        let run = state.entries[0].run.clone().expect("刷新后运行态应保留");
        assert_eq!(run.state, ScriptRunState::Running);
        assert_eq!(state.entries[0].risk(), ScriptRiskLevel::Medium);
    }

    /// 详情：有运行 ID 才发起查询；令牌必须是 **RPC request_id**（不是 run_id）。
    #[test]
    fn detail_requests_only_with_run_and_uses_request_id_as_token() {
        let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
        // 尚未运行：只打开面板，不发请求。
        assert_eq!(state.open_detail(0), None);
        assert!(state.detail.is_some());
        assert_eq!(
            state
                .detail
                .as_ref()
                .and_then(|detail| detail.token.clone()),
            None,
            "打开面板本身不得伪造令牌"
        );
        state.close_detail();

        state.apply_run(&snapshot("dev", ScriptRunState::Running));
        assert_eq!(state.open_detail(0).as_deref(), Some("run-1"));
        state.set_inspect_token("desktop-rpc-7".to_owned());

        let mut exited = snapshot("dev", ScriptRunState::Exited);
        exited.exit_code = Some(0);
        exited.finished_at = Some(now() + chrono::Duration::milliseconds(900));

        // 用 run_id 当令牌必须**不**匹配（这正是旧实现的缺陷）。
        assert!(
            !state.apply_inspected("run-1", &exited),
            "run_id 不是请求令牌"
        );
        assert!(
            !state.apply_inspected("desktop-rpc-other", &exited),
            "其他请求 ID 必须丢弃"
        );
        assert!(state.apply_inspected("desktop-rpc-7", &exited));
        assert_eq!(
            state.detail_run().and_then(|snapshot| snapshot.exit_code),
            Some(0),
            "详情必须使用服务端快照"
        );
        assert_eq!(
            state.entries[0].run.as_ref().and_then(|run| run.exit_code),
            Some(0),
            "详情快照同时刷新列表运行态"
        );
    }

    /// 同一个 run 的旧请求晚到，不得覆盖更新的详情快照。
    #[test]
    fn late_inspect_response_for_same_run_is_dropped() {
        let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
        state.apply_run(&snapshot("dev", ScriptRunState::Running));
        assert_eq!(state.open_detail(0).as_deref(), Some("run-1"));

        state.set_inspect_token("desktop-rpc-new".to_owned());
        let mut newer = snapshot("dev", ScriptRunState::Exited);
        newer.exit_code = Some(0);
        newer.finished_at = Some(now() + chrono::Duration::milliseconds(500));
        assert!(state.apply_inspected("desktop-rpc-new", &newer));

        let mut older = snapshot("dev", ScriptRunState::Running);
        older.exit_code = None;
        older.finished_at = None;
        assert!(
            !state.apply_inspected("desktop-rpc-old", &older),
            "同 run 的旧请求晚到必须丢弃"
        );
        assert_eq!(
            state.detail_run().and_then(|snapshot| snapshot.exit_code),
            Some(0),
            "详情必须保持新快照"
        );
    }

    /// 详情失败：陈旧失败不覆盖新代号，且错误可见。
    #[test]
    fn detail_failure_is_bound_to_its_token() {
        let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
        state.apply_run(&snapshot("dev", ScriptRunState::Running));
        assert_eq!(state.open_detail(0).as_deref(), Some("run-1"));
        state.set_inspect_token("desktop-rpc-8".to_owned());

        assert!(!state.fail_inspected(
            Some("desktop-rpc-old"),
            "旧错误".to_owned(),
            "重试".to_owned()
        ));
        assert!(
            state
                .detail
                .as_ref()
                .is_some_and(|detail| detail.error.is_none())
        );

        assert!(state.fail_inspected(
            Some("desktop-rpc-8"),
            "读取失败".to_owned(),
            "重试一次".to_owned()
        ));
        assert!(
            state
                .detail
                .as_ref()
                .and_then(|detail| detail.error.as_ref())
                .is_some_and(|(summary, _)| summary.contains("读取失败"))
        );
    }

    /// 空态区分：无脚本 / 能力缺失 / 权限不足。
    #[test]
    fn empty_states_are_actionable_and_distinct() {
        let mut state = ready(vec![]);
        let empty = state.empty_state().expect("无脚本要有空态");
        assert!(empty.title.contains("没有受管脚本"));
        assert!(
            empty
                .remediation
                .as_deref()
                .is_some_and(|text| text.contains("paseo.json")),
            "必须说明在哪配置"
        );

        state.load = ScriptsLoadState::Denied {
            summary: "需要执行权限".to_owned(),
            remediation: "把会话权限提升到「执行」后重试".to_owned(),
        };
        let empty = state.empty_state().expect("权限不足要有空态");
        assert!(empty.is_error);
        assert!(empty.title.contains("权限不足"));

        state.load = ScriptsLoadState::Unavailable {
            summary: "未协商 managed_scripts".to_owned(),
            remediation: "声明能力位后重试".to_owned(),
        };
        let empty = state.empty_state().expect("能力缺失要有降级空态");
        assert!(!empty.is_error);
        assert!(empty.title.contains("未开启脚本能力"));
    }

    /// 相位与快照状态映射一一对应。
    #[test]
    fn lifecycle_phases_map_to_run_states() {
        assert_eq!(
            phase_of(ScriptLifecyclePhase::Started),
            Some(ScriptRunState::Running)
        );
        assert_eq!(
            phase_of(ScriptLifecyclePhase::Stopped),
            Some(ScriptRunState::Cancelled)
        );
        assert_eq!(
            phase_of(ScriptLifecyclePhase::Failed),
            Some(ScriptRunState::Failed)
        );
    }
}

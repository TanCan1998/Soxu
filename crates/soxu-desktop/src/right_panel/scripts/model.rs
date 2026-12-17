//! `Scripts` 页签的数据模型：清单加载态、运行视图、确认态与决策结果。
//!
//! 语义边界（`pages/01` §4 `Scripts`）：
//! - **不编造**：风险等级、工作目录策略、状态、退出码、耗时全部来自协议字段；
//! - **高风险逐次确认**：`requires_approval()` 为真时先进入确认态，绝不直接执行；
//! - **停止分两档**：温和（发停止信号）与强制（立即终止进程树）。

use chrono::{DateTime, Utc};
use soxu_protocol::{
    ManagedScriptEntry, ScriptRiskLevel, ScriptRunSnapshot, ScriptRunState, ScriptWorkdirPolicy,
};

use crate::i18n::LocalizedStr;
use crate::i18n::right_panel_text as copy;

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
    /// UI 生成的结构化错误/降级态。
    Localized(crate::i18n::LocalizedErrorText),
}

impl ScriptsLoadState {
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
            Self::Localized(text) => Some((text.summary.as_str(), text.remediation.as_str())),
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

    /// 状态文案。
    pub fn state_label(&self) -> LocalizedStr {
        match self.state {
            ScriptRunState::Queued => copy::SCRIPT_QUEUED,
            ScriptRunState::Running => copy::SCRIPT_RUNNING,
            ScriptRunState::Stopping => copy::SCRIPT_STOPPING,
            ScriptRunState::Exited => copy::SCRIPT_EXITED,
            ScriptRunState::Failed => copy::SCRIPT_FAILED,
            ScriptRunState::Cancelled => copy::SCRIPT_CANCELLED,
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
    /// 最近一次动作失败原因（服务端错误摘要或 UI 生成文案，成功后被清空）。
    pub last_error: Option<String>,
    /// `last_error` 的显式 UI 结构化来源；外部文本为 `None`。
    pub last_error_source: Option<crate::i18n::LocalizedSource>,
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

    /// 风险文案。
    pub fn risk_label(&self) -> LocalizedStr {
        match self.script.risk {
            ScriptRiskLevel::Low => copy::RISK_LOW,
            ScriptRiskLevel::Medium => copy::RISK_MEDIUM,
            ScriptRiskLevel::High => copy::RISK_HIGH,
            ScriptRiskLevel::Critical => copy::RISK_CRITICAL,
        }
    }

    /// 是否高风险（需要逐次确认）。
    pub fn requires_approval(&self) -> bool {
        self.script.risk.requires_approval()
    }

    /// 工作目录策略文案。
    pub fn workdir_label(&self) -> String {
        match &self.script.workdir {
            ScriptWorkdirPolicy::WorkspaceRoot => copy::SCRIPT_WORKDIR_ROOT.to_owned(),
            ScriptWorkdirPolicy::Subdirectory { relative_path } => {
                copy::script_workdir_sub(relative_path.as_str())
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
    /// `error` 的显式 UI 结构化来源；外部文本为 `None`。
    pub error_source: Option<crate::i18n::LocalizedErrorText>,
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
    /// 语言切换后就地重渲染清单/条目/详情中已存储的文案。
    pub fn relocalize(&mut self) {
        self.load.relocalize();
        for entry in &mut self.entries {
            if let (Some(source), Some(error)) = (&entry.last_error_source, &mut entry.last_error) {
                *error = source.render();
            }
        }
        if let Some(detail) = &mut self.detail
            && let Some(source) = &detail.error_source
        {
            detail.error = Some((
                source.summary_source.render(),
                source.remediation_source.render(),
            ));
        }
    }
}

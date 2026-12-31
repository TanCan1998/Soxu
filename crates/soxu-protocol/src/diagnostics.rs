//! 守护进程只读环境诊断与原生历史列表契约。

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentMode {
    MagpieManaged,
    StandaloneNative,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProbeStatus {
    Available,
    Missing,
    Unreadable,
    Invalid,
    #[default]
    NotChecked,
}

/// 路由统计仅反映 Magpie 声明的配置。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpDiagnostics {
    pub default_mode: Option<McpRouteMode>,
    pub setting_status: ProbeStatus,
    pub services_status: ProbeStatus,
    pub shared: usize,
    pub direct: usize,
    pub unknown: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum McpRouteMode {
    Shared,
    Direct,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SkillDiagnostics {
    pub default_mode: Option<SkillRouteMode>,
    pub setting_status: ProbeStatus,
    pub entries_status: ProbeStatus,
    pub routed: usize,
    pub direct: usize,
    pub unknown: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkillRouteMode {
    Routed,
    Direct,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvironmentPresence {
    pub path: bool,
    pub home: bool,
    pub userprofile: bool,
    pub xdg_config_home: bool,
    pub claude_config_dir: bool,
    pub codex_home: bool,
    pub pi_coding_agent_dir: bool,
    pub opencode_config_dir: bool,
    pub copilot_home: bool,
    pub qwen_home: bool,
    pub magpie_addr: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NativeCliDiagnostics {
    pub agent_id: String,
    pub display_name: String,
    pub binary_name: String,
    pub installed: bool,
    pub version: Option<String>,
    pub executable_status: ProbeStatus,
    pub config_status: ProbeStatus,
    pub supports_thinking: bool,
    pub supports_live_steer: bool,
    pub supports_history_listing: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvironmentDiagnostics {
    pub mode: EnvironmentMode,
    pub gateway_marker: ProbeStatus,
    /// 是否对宿主指定的网关地址实际发起 TCP 探测。
    pub gateway_checked: bool,
    pub gateway_reachable: bool,
    pub gateway_latency_ms: Option<u64>,
    pub mcp: McpDiagnostics,
    pub skills: SkillDiagnostics,
    pub native_clis: Vec<NativeCliDiagnostics>,
    pub environment: EnvironmentPresence,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ListNativeHistoryRequest {
    pub agent_id: Option<String>,
    pub limit: Option<u32>,
    /// 对脱敏后条目的标题、项目标签及标识执行不区分大小写的子串过滤。
    pub query: Option<String>,
}

/// 原生历史动作的不透明句柄：`nh_` 加 16–64 位小写十六进制字符。
///
/// Phase 2-A 必须由服务端签发并通过内部映射表查验；格式合法不代表句柄存在或已获授权。
/// 使用 `try_from` / `into` 保持透明字符串线缆：Serde 的 `transparent` 会优先于
/// `try_from` 反序列化，不能同时使用，否则可能绕过校验。
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NativeHistoryEntryId(String);

impl NativeHistoryEntryId {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for NativeHistoryEntryId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let valid = value.strip_prefix("nh_").is_some_and(|suffix| {
            (16..=64).contains(&suffix.len())
                && suffix
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        });
        if !valid {
            return Err("原生历史句柄必须为 nh_ 加 16–64 位小写十六进制字符");
        }
        Ok(Self(value))
    }
}

impl From<NativeHistoryEntryId> for String {
    fn from(value: NativeHistoryEntryId) -> Self {
        value.0
    }
}

/// 原生会话恢复或分叉请求：只引用脱敏历史条目的不透明标识。
///
/// 原始文件系统绝对路径与敏感原生会话 ID 不属于协议线缆，由服务端内部映射表解析。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NativeHistoryActionRequest {
    pub entry_id: NativeHistoryEntryId,
    #[serde(default)]
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NativeHistoryEntry {
    /// 既有只读列表标识保持 v1 兼容；不保证满足动作句柄格式。
    /// Phase 2-A 须签发 `NativeHistoryEntryId` 格式的句柄后才开放动作能力。
    pub entry_id: String,
    pub agent_id: String,
    pub title: String,
    pub project_label: Option<String>,
    pub updated_at: Option<DateTime<Utc>>,
    pub read_only: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NativeHistoryListed {
    pub entries: Vec<NativeHistoryEntry>,
    /// 分别包含驱动读取失败或跳过的扫描项，以及触及扫描或返回上限的情况。
    pub skipped: usize,
    pub limited: bool,
}

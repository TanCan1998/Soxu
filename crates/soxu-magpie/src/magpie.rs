use crate::{McpRouteMode, ProbeStatus, SkillRouteMode, WorktreeContextServer};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::Read,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
};

const MAX_METADATA_BYTES: u64 = 8 * 1024 * 1024;

/// `library.json` 中的默认路由及各条目的配置分布。
/// 此摘要描述配置意图，已应用路由需另查对应 Agent 配置和文件链接。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteSummary<Mode> {
    pub default_mode: Option<Mode>,
    pub setting: ProbeStatus,
    pub entries: ProbeStatus,
    pub via_router: usize,
    pub direct: usize,
    pub unknown: usize,
}

/// Magpie 启动元数据。网关标记代表本地登记，实时连通性须单独验证。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MagpieDiscovery {
    pub executable: ProbeStatus,
    pub gateway_marker: ProbeStatus,
    pub library: ProbeStatus,
    pub mcp_config: RouteSummary<McpRouteMode>,
    pub skill_config: RouteSummary<SkillRouteMode>,
}

/// 探活目标始终是回环地址。双栈通配监听有一个 IPv4 回退目标。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GatewayProbeTarget {
    pub primary: SocketAddr,
    pub fallback: Option<SocketAddr>,
}

/// 仅解析回环、字面量 localhost 或本机通配监听，不查询 DNS。
#[must_use]
pub fn parse_loopback_gateway_addr(address: &str) -> Option<GatewayProbeTarget> {
    let address = address.trim();
    let address = address.strip_prefix("http://").unwrap_or(address);
    let address = if let Some((host, port)) = address.split_once(':')
        && host.eq_ignore_ascii_case("localhost")
    {
        if !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        SocketAddr::from((Ipv4Addr::LOCALHOST, port.parse::<u16>().ok()?))
    } else {
        address.parse::<SocketAddr>().ok()?
    };
    if address.port() == 0 {
        return None;
    }
    let (primary, fallback) = match address {
        SocketAddr::V4(v4) if v4.ip().is_unspecified() => {
            (SocketAddr::from((Ipv4Addr::LOCALHOST, v4.port())), None)
        }
        SocketAddr::V6(v6) if v6.ip().is_unspecified() && v6.scope_id() == 0 => (
            SocketAddr::from((Ipv6Addr::LOCALHOST, v6.port())),
            Some(SocketAddr::from((Ipv4Addr::LOCALHOST, v6.port()))),
        ),
        address if address.ip().is_loopback() => (address, None),
        _ => return None,
    };
    Some(GatewayProbeTarget { primary, fallback })
}

impl MagpieDiscovery {
    pub(crate) fn inspect(
        directory: Option<&Path>,
        executable: ProbeStatus,
    ) -> (Self, Option<GatewayProbeTarget>) {
        let gateway = read_metadata(directory, "gateway.json");
        let gateway_address = gateway
            .as_ref()
            .ok()
            .and_then(|value| value["addr"].as_str())
            .and_then(parse_loopback_gateway_addr);
        let gateway_marker = gateway.as_ref().map_or_else(
            |status| *status,
            |value| {
                if value["pid"].as_u64().is_some_and(|pid| pid > 0)
                    && nonempty_string(&value["addr"])
                    && nonempty_string(&value["serves"])
                {
                    ProbeStatus::Available
                } else {
                    ProbeStatus::Invalid
                }
            },
        );
        let library = read_metadata(directory, "library.json");
        let library_status = library
            .as_ref()
            .map_or_else(|status| *status, |_| ProbeStatus::Available);
        let library_value = library.as_ref().ok();

        (
            Self {
                executable,
                gateway_marker,
                library: library_status,
                mcp_config: routes(
                    library_value,
                    library_status,
                    ("mcpHub", "mcp", "local"),
                    (McpRouteMode::Shared, McpRouteMode::Direct),
                ),
                skill_config: routes(
                    library_value,
                    library_status,
                    ("skillRouter", "skills", "direct"),
                    (SkillRouteMode::Routed, SkillRouteMode::Direct),
                ),
            },
            gateway_address,
        )
    }
}

pub(crate) fn direct_worktree_servers(
    directory: Option<&Path>,
) -> Result<Vec<WorktreeContextServer>, ProbeStatus> {
    let library = read_metadata(directory, "library.json")?;
    let Some(entries) = library.get("mcp") else {
        return Ok(Vec::new());
    };
    let entries = entries.as_array().ok_or(ProbeStatus::Invalid)?;
    let default_direct = match library.get("mcpHub") {
        Some(Value::Bool(enabled)) => Some(!enabled),
        Some(_) => return Err(ProbeStatus::Invalid),
        None => None,
    };
    let mut direct = Vec::new();
    for entry in entries {
        let server = match entry.get("name").and_then(Value::as_str) {
            Some(name) if name.eq_ignore_ascii_case("aoci") => WorktreeContextServer::Aoci,
            Some(name) if name.eq_ignore_ascii_case("codegraph") => {
                WorktreeContextServer::CodeGraph
            }
            _ => continue,
        };
        let selected = match entry.get("local") {
            Some(Value::Bool(true)) => true,
            Some(Value::Bool(false)) | None => default_direct.ok_or(ProbeStatus::Invalid)?,
            Some(_) => return Err(ProbeStatus::Invalid),
        };
        if selected {
            direct.push(server);
        }
    }
    direct.sort_unstable();
    direct.dedup();
    Ok(direct)
}

fn nonempty_string(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !text.trim().is_empty())
}

fn read_metadata(directory: Option<&Path>, filename: &str) -> Result<Value, ProbeStatus> {
    let path = directory.ok_or(ProbeStatus::NotChecked)?.join(filename);
    if !fs::metadata(&path).map_err(ProbeStatus::from_io)?.is_file() {
        return Err(ProbeStatus::Invalid);
    }
    let file = File::open(path).map_err(ProbeStatus::from_io)?;
    let mut bytes = Vec::new();
    file.take(MAX_METADATA_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(ProbeStatus::from_io)?;
    if bytes.len() as u64 > MAX_METADATA_BYTES {
        return Err(ProbeStatus::Invalid);
    }
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| ProbeStatus::Invalid)?;
    value
        .is_object()
        .then_some(value)
        .ok_or(ProbeStatus::Invalid)
}

fn routes<Mode>(
    library: Option<&Value>,
    library_status: ProbeStatus,
    (toggle_key, entries_key, direct_key): (&str, &str, &str),
    (routed_mode, direct_mode): (Mode, Mode),
) -> RouteSummary<Mode> {
    let setting = library.and_then(|value| value.get(toggle_key));
    let toggle = setting.and_then(Value::as_bool);
    let mut summary = RouteSummary {
        default_mode: toggle.map(|enabled| if enabled { routed_mode } else { direct_mode }),
        setting: match (library, setting, toggle) {
            (_, _, Some(_)) => ProbeStatus::Available,
            (_, Some(_), None) => ProbeStatus::Invalid,
            (Some(_), None, None) => ProbeStatus::Missing,
            (None, None, None) => library_status,
        },
        entries: library_status,
        via_router: 0,
        direct: 0,
        unknown: 0,
    };
    let Some(library) = library else {
        return summary;
    };
    let Some(entries) = library.get(entries_key) else {
        summary.entries = ProbeStatus::Missing;
        return summary;
    };
    let Some(entries) = entries.as_array() else {
        summary.entries = ProbeStatus::Invalid;
        return summary;
    };

    for entry in entries {
        let Some(item) = entry.as_object() else {
            summary.unknown += 1;
            continue;
        };
        match (toggle, item.get(direct_key)) {
            (Some(false), _) | (_, Some(Value::Bool(true))) => summary.direct += 1,
            (Some(true), None | Some(Value::Bool(false))) => summary.via_router += 1,
            _ => summary.unknown += 1,
        }
    }
    summary
}

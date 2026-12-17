//! MCP 工具调用卡（`aoci_*` / `codegraph_*`）。

use soxu_protocol::McpRouteBadge;

use crate::i18n::LocalizedStr;
use crate::timeline::model::{RowId, TimelineRow, TimelineRowKind, ToolKind};
use crate::timeline::text;

/// MCP 路由来源（区分全局共享 MCP 与当前 Worktree 专属索引 MCP）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum McpRoute {
    /// Magpie 共享 MCP Router。
    MagpieShared,
    /// 当前 Worktree 的 `direct` MCP。
    DirectWorkspace,
    /// 原生直连 MCP（未经过 Magpie 网关）。
    NativeDirect,
}

impl McpRoute {
    /// 路由来源标签。
    pub const fn label(self) -> LocalizedStr {
        match self {
            Self::MagpieShared => text::MCP_ROUTE_SHARED,
            Self::DirectWorkspace => text::MCP_ROUTE_DIRECT,
            Self::NativeDirect => text::MCP_ROUTE_NATIVE,
        }
    }

    /// 协议徽章 → 视图路由来源。
    pub const fn from_badge(badge: McpRouteBadge) -> Self {
        match badge {
            McpRouteBadge::MagpieShared => Self::MagpieShared,
            McpRouteBadge::DirectWorkspace => Self::DirectWorkspace,
            McpRouteBadge::NativeDirect => Self::NativeDirect,
        }
    }
}

/// MCP 工具卡。
#[derive(Clone, Debug)]
pub struct McpCard {
    /// MCP server 名。
    pub server: String,
    /// 工具名。
    pub tool: String,
    /// 路由来源。
    pub route: McpRoute,
    /// 耗时（毫秒）。
    pub duration_ms: u64,
    /// 结构化键值表（已解析 `structuredContent`，屏蔽冗长内部字段）。
    pub fields: Vec<(String, String)>,
}

impl McpCard {
    /// 构造 MCP 卡。
    pub fn new(
        server: impl Into<String>,
        tool: impl Into<String>,
        route: McpRoute,
        duration_ms: u64,
    ) -> Self {
        Self {
            server: server.into(),
            tool: tool.into(),
            route,
            duration_ms,
            fields: Vec::new(),
        }
    }

    /// 折叠态摘要。
    pub fn summary(&self) -> String {
        text::mcp_summary(
            &self.server,
            &self.tool,
            self.route.label().text(),
            self.duration_ms,
        )
    }

    /// 转为对话流行（副标题即 MCP 路由来源标签）。
    pub fn row(&self, id: RowId) -> TimelineRow {
        TimelineRow::new(
            id,
            TimelineRowKind::ToolCard,
            self.summary(),
            self.fields.len(),
        )
        .with_subtitle(self.route.label())
    }

    /// Oryn 工具卡类别。
    pub fn kind() -> ToolKind {
        ToolKind::Mcp
    }
}

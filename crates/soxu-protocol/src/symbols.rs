//! 工作区只读符号检索契约（输入舱 `#` 补全的数据面）。

use crate::primitives::WorkspaceRelativePath;
use serde::{Deserialize, Deserializer, Serialize};

/// 工作区静态符号种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceSymbolKind {
    Function,
    Struct,
    Enum,
    Trait,
    Class,
    Interface,
    Method,
    Const,
    Type,
    Module,
}

/// 符号检索请求：限定工作区，可选查询词与返回条数上限。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSymbolsRequest {
    pub workspace_id: String,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// 单条符号命中；`path` 只允许工作区相对路径，反序列化阶段即拒绝绝对路径与越级段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSymbolItem {
    pub name: String,
    pub kind: WorkspaceSymbolKind,
    #[serde(deserialize_with = "deserialize_workspace_relative_path")]
    pub path: String,
    pub line: u32,
    #[serde(default)]
    pub container: Option<String>,
}

fn deserialize_workspace_relative_path<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let path = String::deserialize(deserializer)?;
    WorkspaceRelativePath::try_from(path.clone()).map_err(serde::de::Error::custom)?;
    Ok(path)
}

/// 符号检索结果；`limited` 表示结果受条数或扫描上限约束。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSymbolsResult {
    pub workspace_id: String,
    pub symbols: Vec<WorkspaceSymbolItem>,
    pub limited: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbol_item_rejects_non_relative_paths() {
        for path in [
            "/etc/passwd",
            "C:\\project\\src",
            "src/../../secret",
            "a//b",
        ] {
            let raw = serde_json::json!({
                "name": "run",
                "kind": "function",
                "path": path,
                "line": 1,
            });
            assert!(
                serde_json::from_value::<WorkspaceSymbolItem>(raw).is_err(),
                "{path} 必须被拒绝"
            );
        }
    }
}

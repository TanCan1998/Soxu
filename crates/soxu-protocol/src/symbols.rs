//! 工作区只读符号检索契约（输入舱 `#` 补全的数据面）。

use crate::primitives::WORKSPACE_RELATIVE_PATH_MAX_LEN;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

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

/// 单条符号命中；`path` 只允许 POSIX 风格工作区相对路径，收发两端均校验。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceSymbolItem {
    pub name: String,
    pub kind: WorkspaceSymbolKind,
    #[serde(
        serialize_with = "serialize_workspace_relative_path",
        deserialize_with = "deserialize_workspace_relative_path"
    )]
    pub path: String,
    pub line: u32,
    #[serde(default)]
    pub container: Option<String>,
}

fn validate_workspace_relative_path(path: &str) -> Result<(), &'static str> {
    if path.is_empty() || path.len() > WORKSPACE_RELATIVE_PATH_MAX_LEN {
        return Err("符号路径长度必须在 1..=1024 字节之间");
    }
    if path.contains(['\\', ':']) || path.chars().any(char::is_control) {
        return Err("符号路径禁止反斜杠、盘符与控制字符");
    }
    if path
        .split('/')
        .any(|segment| matches!(segment, "" | "." | ".."))
    {
        return Err("符号路径必须为 POSIX 相对路径，禁止空段、`.` 与 `..`");
    }
    Ok(())
}

fn serialize_workspace_relative_path<S>(path: &str, serializer: S) -> Result<S::Ok, S::Error>
where
    S: Serializer,
{
    validate_workspace_relative_path(path).map_err(serde::ser::Error::custom)?;
    serializer.serialize_str(path)
}

fn deserialize_workspace_relative_path<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let path = String::deserialize(deserializer)?;
    validate_workspace_relative_path(&path).map_err(serde::de::Error::custom)?;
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
        let oversized = "a".repeat(1025);
        let oversized_utf8 = "界".repeat(342);
        for path in [
            "",
            "/etc/passwd",
            "src/",
            "a//b",
            "src\\lib.rs",
            "\\\\server\\share",
            "C:\\project\\src",
            "C:a",
            "src/a:b",
            ".",
            "..",
            "src/./lib.rs",
            "src/../../secret",
            "src/a\0b",
            "src/a\tb",
            "src/a\rb",
            "src/a\nb",
            "src/a\u{001f}b",
            "src/a\u{007f}b",
            "src/a\u{0085}b",
            "src/a\u{009f}b",
            &oversized,
            &oversized_utf8,
        ] {
            let raw = serde_json::json!({
                "name": "run", "kind": "function", "path": path, "line": 1,
            });
            assert!(
                serde_json::from_value::<WorkspaceSymbolItem>(raw).is_err(),
                "{path:?}"
            );
            let item = WorkspaceSymbolItem {
                name: "run".to_owned(),
                kind: WorkspaceSymbolKind::Function,
                path: path.to_owned(),
                line: 1,
                container: None,
            };
            assert!(serde_json::to_value(item).is_err(), "{path:?} 不得被发送");
        }
    }

    #[test]
    fn symbol_item_accepts_relative_posix_paths_and_boundary_length() {
        let boundary = "a".repeat(1024);
        for path in ["src/lib.rs", "设计/草案.rs", "a b/.hidden", &boundary] {
            let item: WorkspaceSymbolItem = serde_json::from_value(serde_json::json!({
                "name": "run", "kind": "function", "path": path, "line": 1,
            }))
            .expect("合法 POSIX 路径");
            assert_eq!(item.path, path);
            assert_eq!(
                serde_json::to_value(item).expect("合法路径可发送")["path"],
                path
            );
        }
    }
}

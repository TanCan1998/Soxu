//! 工作区只读静态符号索引（输入舱 `#` 的数据面）。
//!
//! 只枚举 Git 追踪文件（经只读 `ls-files --stage`），拒绝符号链接逃逸，复用
//! 隐私路径策略跳过凭据文件，并对文件数、单文件字节与返回条数做有界裁剪。

use super::{DaemonState, run_git_plane};
use soxu_protocol::{
    ActionableError, DaemonFeature, ErrorCode, WorkspaceRelativePath, WorkspaceSymbolItem,
    WorkspaceSymbolKind, WorkspaceSymbolsRequest, WorkspaceSymbolsResult,
};
use std::io::Read;
use std::path::{Component, Path};

/// 允许扫描的最大追踪文件数。
pub const MAX_SYMBOL_FILES: usize = 5_000;
/// 单文件读取字节上限。
pub const MAX_SYMBOL_FILE_BYTES: u64 = 512 * 1024;
/// 单次扫描累计字节上限。
pub const MAX_SYMBOL_TOTAL_BYTES: u64 = 16 * 1024 * 1024;
/// 内部保留符号条数硬上限。
pub const MAX_SYMBOL_RESULTS: usize = 500;
/// 缺省返回条数。
pub const DEFAULT_SYMBOL_LIMIT: u32 = 100;

impl DaemonState {
    pub(super) fn list_workspace_symbols(
        &self,
        request: WorkspaceSymbolsRequest,
    ) -> Result<soxu_protocol::RpcResultData, ActionableError> {
        self.feature_gate.require(DaemonFeature::WorkspaceSymbols)?;
        let root = self.resolve_workspace_root(&request.workspace_id)?;
        let limit = symbol_limit(request.limit)?;
        let query = request.query.as_deref().map(str::trim).unwrap_or_default();
        if query.len() > 256 {
            return Err(super::git_validation_err(
                "符号查询词过长",
                "查询词不得超过 256 字节",
            ));
        }
        let tree = run_git_plane(move |runtime| {
            let probe = super::discover_git_probe()?;
            let tree_request = soxu_git::TreeRequest {
                directory_prefix: None,
                include_untracked: false,
                include_ignored: false,
                max_entries: MAX_SYMBOL_FILES,
                max_depth: soxu_git::MAX_TREE_DEPTH,
                max_path_bytes: soxu_git::MAX_TREE_PATH_BYTES,
            };
            runtime
                .block_on(probe.readonly_workspace_tree(&root, &tree_request))
                .map_err(symbol_tree_error)
        })?;

        let mut limited = !tree.incomplete_reason.is_empty();
        let root_canonical = std::fs::canonicalize(&tree.worktree.root)
            .map_err(|_| symbols_damaged("工作区根目录无法规范化"))?;
        let needle = query.to_lowercase();
        let mut symbols: Vec<WorkspaceSymbolItem> = Vec::new();
        let mut total_bytes = 0u64;
        let mut scanned_files = 0usize;
        for entry in &tree.entries {
            if entry.kind != soxu_git::TreeEntryKind::File {
                continue;
            }
            if scanned_files >= MAX_SYMBOL_FILES {
                limited = true;
                break;
            }
            let Ok(path) = std::str::from_utf8(&entry.path) else {
                limited = true;
                continue;
            };
            let Some(relative) = symbol_relative_path(path) else {
                continue;
            };
            if super::privacy::sensitive_path(relative.as_str()) {
                continue;
            }
            let Some(extension) = file_extension(path) else {
                continue;
            };
            let language = language_for(extension);
            if language == Language::Unsupported {
                continue;
            }
            scanned_files += 1;
            let Some((bytes, file_limited)) = read_tracked_file(&root_canonical, relative.as_str())
            else {
                continue;
            };
            if file_limited {
                limited = true;
            }
            let Some(bytes) = bytes else {
                continue;
            };
            total_bytes = total_bytes.saturating_add(bytes.len() as u64);
            if total_bytes > MAX_SYMBOL_TOTAL_BYTES {
                limited = true;
                break;
            }
            let Ok(text) = std::str::from_utf8(&bytes) else {
                continue;
            };
            for symbol in extract_symbols(path, text, language) {
                if !needle.is_empty() && !symbol.name.to_lowercase().contains(&needle) {
                    continue;
                }
                if symbols.len() >= MAX_SYMBOL_RESULTS {
                    limited = true;
                    break;
                }
                symbols.push(symbol);
            }
        }
        if symbols.len() > limit {
            limited = true;
            symbols.truncate(limit);
        }
        Ok(soxu_protocol::RpcResultData::WorkspaceSymbols(
            WorkspaceSymbolsResult {
                workspace_id: request.workspace_id,
                symbols,
                limited,
            },
        ))
    }
}

fn symbol_limit(raw: Option<u32>) -> Result<usize, ActionableError> {
    match raw {
        None => Ok(DEFAULT_SYMBOL_LIMIT as usize),
        Some(0) => Err(super::git_validation_err(
            "符号返回条数上限不合法",
            "limit 必须 ≥ 1",
        )),
        Some(value) => Ok(usize::try_from(value)
            .unwrap_or(MAX_SYMBOL_RESULTS)
            .min(MAX_SYMBOL_RESULTS)),
    }
}

/// 读取追踪文件前执行与 `WorkspaceSymbolItem.path` 相同的 POSIX 相对路径校验。
///
/// 含反斜杠、盘符或任意控制字符（以及空段、`.`、`..`、超长）的路径即使能被
/// `WorkspaceRelativePath` 接受，也不能作为符号路径回传；提前跳过可避免整次
/// RPC 在序列化响应时失败。
fn symbol_relative_path(path: &str) -> Option<WorkspaceRelativePath> {
    if path.is_empty()
        || path.len() > soxu_protocol::primitives::WORKSPACE_RELATIVE_PATH_MAX_LEN
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
        || path
            .split('/')
            .any(|segment| matches!(segment, "" | "." | ".."))
    {
        return None;
    }
    WorkspaceRelativePath::try_from(path.to_owned()).ok()
}

fn symbol_tree_error(error: soxu_git::TreeError) -> ActionableError {
    use soxu_git::TreeError;
    match error {
        TreeError::Diff(soxu_git::DiffError::InvalidWorktree) => {
            symbols_damaged("工作区根目录不满足只读扫描前提")
        }
        TreeError::Diff(soxu_git::DiffError::Unsupported(detail)) => ActionableError::new(
            ErrorCode::Unsupported,
            "该仓库无法按只读口径扫描符号",
            "该请求未执行，未读取工作区文件或生成符号结果",
            "请改用受支持的仓库形态后重试",
        )
        .with_diagnostic(detail.to_owned()),
        other => ActionableError::new(
            ErrorCode::InternalError,
            "符号索引的 Git 只读枚举失败",
            "该请求未执行，未读取工作区文件或生成符号结果",
            "请稍后重试；若持续失败请查看守护进程诊断日志",
        )
        .with_diagnostic(other.to_string()),
    }
}

fn symbols_damaged(summary: &str) -> ActionableError {
    ActionableError::new(
        ErrorCode::WorkspaceDamaged,
        summary,
        "该请求未执行，未读取工作区文件或生成符号结果",
        "请核对项目绑定目录后重试",
    )
}

/// 读取追踪文件：逐级拒绝符号链接、规范路径逃逸与超限文件。
///
/// 返回 `None` 表示文件不可安全读取（跳过且不标记预算）；
/// `Some((None, true))` 表示超过单文件字节上限（标记 `limited`）。
fn read_tracked_file(root: &Path, relative: &str) -> Option<(Option<Vec<u8>>, bool)> {
    let mut current = root.to_path_buf();
    for component in Path::new(relative).components() {
        let Component::Normal(part) = component else {
            return None;
        };
        current.push(part);
        let metadata = std::fs::symlink_metadata(&current).ok()?;
        if super::preferences::is_link(&metadata) {
            return None;
        }
    }
    let metadata = std::fs::symlink_metadata(&current).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let canonical = std::fs::canonicalize(&current).ok()?;
    if !canonical.starts_with(root) {
        return None;
    }
    if metadata.len() > MAX_SYMBOL_FILE_BYTES {
        return Some((None, true));
    }
    let mut file = std::fs::File::open(&canonical).ok()?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(MAX_SYMBOL_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_SYMBOL_FILE_BYTES {
        return Some((None, true));
    }
    Some((Some(bytes), false))
}

fn file_extension(path: &str) -> Option<&str> {
    Path::new(path).extension().and_then(|ext| ext.to_str())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Language {
    Rust,
    TypeScript,
    Python,
    Go,
    Generic,
    Unsupported,
}

fn language_for(extension: &str) -> Language {
    match extension.to_ascii_lowercase().as_str() {
        "rs" => Language::Rust,
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => Language::TypeScript,
        "py" => Language::Python,
        "go" => Language::Go,
        "java" | "kt" | "kts" | "cs" | "swift" | "c" | "cc" | "cpp" | "cxx" | "h" | "hpp" => {
            Language::Generic
        }
        _ => Language::Unsupported,
    }
}

fn extract_symbols(path: &str, text: &str, language: Language) -> Vec<WorkspaceSymbolItem> {
    match language {
        Language::Rust => scan_rust(path, text),
        Language::TypeScript => scan_typescript(path, text),
        Language::Python => scan_python(path, text),
        Language::Go => scan_go(path, text),
        Language::Generic => scan_generic(path, text),
        Language::Unsupported => Vec::new(),
    }
}

fn item(
    name: &str,
    kind: WorkspaceSymbolKind,
    path: &str,
    line: usize,
    container: Option<&str>,
) -> Option<WorkspaceSymbolItem> {
    if name.is_empty() || name.len() > 256 {
        return None;
    }
    Some(WorkspaceSymbolItem {
        name: name.to_owned(),
        kind,
        path: path.to_owned(),
        line: u32::try_from(line).unwrap_or(u32::MAX),
        container: container.map(str::to_owned),
    })
}

fn ident_after<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let position = line.find(keyword)?;
    let rest = line[position + keyword.len()..].trim_start();
    let rest = rest.strip_prefix('<').map_or(rest, |_| rest);
    let end = rest
        .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .unwrap_or(rest.len());
    (end > 0).then_some(&rest[..end])
}

fn clean_prefix(line: &str) -> &str {
    line.trim_start()
}

fn leading_keyword(line: &str, keyword: &str) -> bool {
    let trimmed = clean_prefix(line);
    trimmed.starts_with(keyword)
        && trimmed[keyword.len()..]
            .chars()
            .next()
            .is_none_or(|ch| ch.is_whitespace() || ch == '<')
}

fn strip_visibility(mut line: &str) -> &str {
    line = line.trim_start();
    loop {
        if let Some(rest) = line.strip_prefix("pub") {
            let rest_trimmed = rest.trim_start();
            if let Some(after) = rest_trimmed.strip_prefix('(')
                && let Some(close) = after.find(')')
            {
                line = after[close + 1..].trim_start();
                continue;
            }
            if line.len() == 3 || line.as_bytes().get(3).is_some_and(u8::is_ascii_whitespace) {
                line = rest_trimmed;
                continue;
            }
        }
        break;
    }
    line
}

fn rust_fn_name(line: &str) -> Option<&str> {
    let mut rest = strip_visibility(line);
    loop {
        let trimmed = if let Some(after) = rest.strip_prefix("extern ") {
            let after = after.trim_start();
            after
                .split_once(' ')
                .map_or(after, |(_, tail)| tail.trim_start())
        } else if let Some(after) = rest
            .strip_prefix("async ")
            .or_else(|| rest.strip_prefix("unsafe "))
            .or_else(|| rest.strip_prefix("const "))
            .or_else(|| rest.strip_prefix("default "))
        {
            after.trim_start()
        } else {
            break;
        };
        rest = trimmed;
    }
    let rest = rest.strip_prefix("fn ")?;
    let rest = rest.trim_start();
    let end = rest
        .find(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .unwrap_or(rest.len());
    (end > 0).then_some(&rest[..end])
}

fn scan_rust(path: &str, text: &str) -> Vec<WorkspaceSymbolItem> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut impl_name: Option<String> = None;
    let mut impl_depth = 0i32;
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        let line_no = index + 1;
        if line.starts_with("//") {
            continue;
        }
        let declaration = strip_visibility(line);
        if declaration.starts_with("impl") && line.contains('{') {
            let rest = declaration.trim_start_matches("impl").trim_start();
            let rest = if rest.starts_with('<') {
                rest.find('>')
                    .map_or(rest, |end| rest[end + 1..].trim_start())
            } else {
                rest
            };
            let rest = rest.strip_prefix("const ").unwrap_or(rest);
            let before = rest.split(" for ").next().unwrap_or(rest);
            let name = before
                .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .rfind(|part| !part.is_empty());
            if let Some(name) = name {
                impl_name = Some(name.to_owned());
                impl_depth = depth;
            }
        }
        if let Some(name) = rust_fn_name(line)
            && name != "self"
        {
            let in_impl = impl_name.is_some() && depth > impl_depth;
            let kind = if in_impl {
                WorkspaceSymbolKind::Method
            } else {
                WorkspaceSymbolKind::Function
            };
            out.extend(item(name, kind, path, line_no, impl_name.as_deref()));
        } else if leading_keyword(declaration, "struct") {
            if let Some(name) = ident_after(declaration, "struct") {
                out.extend(item(name, WorkspaceSymbolKind::Struct, path, line_no, None));
            }
        } else if leading_keyword(declaration, "enum") {
            if let Some(name) = ident_after(declaration, "enum") {
                out.extend(item(name, WorkspaceSymbolKind::Enum, path, line_no, None));
            }
        } else if leading_keyword(declaration, "trait") {
            if let Some(name) = ident_after(declaration, "trait") {
                out.extend(item(name, WorkspaceSymbolKind::Trait, path, line_no, None));
            }
        } else if leading_keyword(declaration, "type") {
            if let Some(name) = ident_after(declaration, "type") {
                out.extend(item(name, WorkspaceSymbolKind::Type, path, line_no, None));
            }
        } else if leading_keyword(declaration, "const") || leading_keyword(declaration, "static") {
            let keyword = if declaration.starts_with("const") {
                "const"
            } else {
                "static"
            };
            if let Some(name) = ident_after(declaration, keyword) {
                out.extend(item(name, WorkspaceSymbolKind::Const, path, line_no, None));
            }
        } else if leading_keyword(declaration, "mod")
            && let Some(name) = ident_after(declaration, "mod")
        {
            out.extend(item(name, WorkspaceSymbolKind::Module, path, line_no, None));
        }
        let opens = line.chars().filter(|ch| *ch == '{').count() as i32;
        let closes = line.chars().filter(|ch| *ch == '}').count() as i32;
        depth += opens - closes;
        if impl_name.is_some() && depth <= impl_depth {
            impl_name = None;
        }
    }
    out
}

fn scan_typescript(path: &str, text: &str) -> Vec<WorkspaceSymbolItem> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut class_name: Option<String> = None;
    let mut class_depth = 0i32;
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        let trimmed = line
            .trim_start_matches("export ")
            .trim_start_matches("default ");
        if trimmed.starts_with("//") || trimmed.starts_with('*') {
            continue;
        }
        let line_no = index + 1;
        if trimmed.contains("class ") && !trimmed.starts_with("import ") {
            if let Some(name) = ident_after(trimmed, "class ") {
                out.extend(item(name, WorkspaceSymbolKind::Class, path, line_no, None));
                class_name = Some(name.to_owned());
                class_depth = depth;
            }
        } else if trimmed.starts_with("interface ") {
            if let Some(name) = ident_after(trimmed, "interface ") {
                out.extend(item(
                    name,
                    WorkspaceSymbolKind::Interface,
                    path,
                    line_no,
                    None,
                ));
            }
        } else if trimmed.starts_with("enum ") {
            if let Some(name) = ident_after(trimmed, "enum ") {
                out.extend(item(name, WorkspaceSymbolKind::Enum, path, line_no, None));
            }
        } else if trimmed.starts_with("type ") {
            if let Some(name) = ident_after(trimmed, "type ") {
                out.extend(item(name, WorkspaceSymbolKind::Type, path, line_no, None));
            }
        } else if trimmed.starts_with("function ") || trimmed.starts_with("async function ") {
            if let Some(name) = ident_after(trimmed, "function ") {
                out.extend(item(
                    name,
                    WorkspaceSymbolKind::Function,
                    path,
                    line_no,
                    None,
                ));
            }
        } else if trimmed.starts_with("const ")
            || trimmed.starts_with("let ")
            || trimmed.starts_with("var ")
        {
            let keyword = if trimmed.starts_with("const ") {
                "const "
            } else if trimmed.starts_with("let ") {
                "let "
            } else {
                "var "
            };
            if let Some(name) = ident_after(trimmed, keyword) {
                out.extend(item(name, WorkspaceSymbolKind::Const, path, line_no, None));
            }
        } else if let Some(container) = class_name.as_deref()
            && depth > class_depth
            && trimmed.contains('(')
            && !trimmed.starts_with("if ")
            && !trimmed.starts_with("for ")
            && !trimmed.starts_with("while ")
            && !trimmed.starts_with("switch ")
            && !trimmed.starts_with("return ")
            && !trimmed.starts_with("function ")
            && !trimmed.starts_with("constructor")
        {
            let name_end = trimmed
                .find(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '$'))
                .unwrap_or(0);
            if name_end > 0 {
                out.extend(item(
                    &trimmed[..name_end],
                    WorkspaceSymbolKind::Method,
                    path,
                    line_no,
                    Some(container),
                ));
            }
        }
        let opens = line.chars().filter(|ch| *ch == '{').count() as i32;
        let closes = line.chars().filter(|ch| *ch == '}').count() as i32;
        depth += opens - closes;
        if class_name.is_some() && depth <= class_depth {
            class_name = None;
        }
    }
    out
}

fn scan_python(path: &str, text: &str) -> Vec<WorkspaceSymbolItem> {
    let mut out = Vec::new();
    let mut class_name: Option<String> = None;
    let mut class_indent = 0usize;
    for (index, raw) in text.lines().enumerate() {
        let trimmed = raw.trim_start();
        if trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.len() - trimmed.len();
        let line_no = index + 1;
        if let Some(name) = trimmed.strip_prefix("class ") {
            let name = name
                .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .next()
                .unwrap_or_default();
            if !name.is_empty() {
                out.extend(item(name, WorkspaceSymbolKind::Class, path, line_no, None));
                class_name = Some(name.to_owned());
                class_indent = indent;
            }
        } else if let Some(rest) = trimmed
            .strip_prefix("async def ")
            .or_else(|| trimmed.strip_prefix("def "))
        {
            let name = rest
                .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .next()
                .unwrap_or_default();
            let container = class_name.as_deref().filter(|_| indent > class_indent);
            let kind = if container.is_some() {
                WorkspaceSymbolKind::Method
            } else {
                WorkspaceSymbolKind::Function
            };
            out.extend(item(name, kind, path, line_no, container));
        } else if indent == 0
            && !trimmed.is_empty()
            && !trimmed.starts_with("def ")
            && !trimmed.starts_with("class ")
            && let Some((name, _)) = trimmed.split_once('=')
        {
            let name = name.trim();
            if !name.is_empty()
                && name
                    .chars()
                    .all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_')
            {
                out.extend(item(name, WorkspaceSymbolKind::Const, path, line_no, None));
            }
        }
        if class_name.is_some()
            && !trimmed.is_empty()
            && indent <= class_indent
            && !trimmed.starts_with("class ")
        {
            class_name = None;
        }
    }
    out
}

fn scan_go(path: &str, text: &str) -> Vec<WorkspaceSymbolItem> {
    let mut out = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        let line_no = index + 1;
        if let Some(rest) = line.strip_prefix("func ") {
            if rest.starts_with('(') {
                let close = rest.find(')').unwrap_or(0);
                let receiver = &rest[1..close];
                let container = receiver
                    .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                    .rfind(|part| !part.is_empty());
                let after = rest[close + 1..].trim_start();
                let name = after
                    .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                    .next()
                    .unwrap_or_default();
                out.extend(item(
                    name,
                    WorkspaceSymbolKind::Method,
                    path,
                    line_no,
                    container,
                ));
            } else {
                let name = rest
                    .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                    .next()
                    .unwrap_or_default();
                out.extend(item(
                    name,
                    WorkspaceSymbolKind::Function,
                    path,
                    line_no,
                    None,
                ));
            }
        } else if let Some(rest) = line.strip_prefix("type ") {
            let name = rest
                .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .next()
                .unwrap_or_default();
            let kind = if rest.contains(" struct") {
                WorkspaceSymbolKind::Struct
            } else if rest.contains(" interface") {
                WorkspaceSymbolKind::Interface
            } else {
                WorkspaceSymbolKind::Type
            };
            out.extend(item(name, kind, path, line_no, None));
        }
    }
    out
}

fn scan_generic(path: &str, text: &str) -> Vec<WorkspaceSymbolItem> {
    let mut out = Vec::new();
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        let line_no = index + 1;
        if line.starts_with("//") || line.starts_with('*') || line.starts_with('#') {
            continue;
        }
        let line = line
            .trim_start_matches("public ")
            .trim_start_matches("private ")
            .trim_start_matches("protected ")
            .trim_start_matches("static ")
            .trim_start_matches("final ")
            .trim_start_matches("abstract ");
        if line.starts_with("class ") {
            if let Some(name) = ident_after(line, "class ") {
                out.extend(item(name, WorkspaceSymbolKind::Class, path, line_no, None));
            }
        } else if line.starts_with("interface ") {
            if let Some(name) = ident_after(line, "interface ") {
                out.extend(item(
                    name,
                    WorkspaceSymbolKind::Interface,
                    path,
                    line_no,
                    None,
                ));
            }
        } else if line.starts_with("enum ") {
            if let Some(name) = ident_after(line, "enum ") {
                out.extend(item(name, WorkspaceSymbolKind::Enum, path, line_no, None));
            }
        } else if line.starts_with("struct ")
            && let Some(name) = ident_after(line, "struct ")
        {
            out.extend(item(name, WorkspaceSymbolKind::Struct, path, line_no, None));
        }
        if line.contains('(')
            && !line.starts_with("if ")
            && !line.starts_with("for ")
            && !line.starts_with("while ")
            && !line.starts_with("switch ")
            && !line.starts_with("return ")
        {
            let name = line
                .split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
                .find(|part| {
                    !part.is_empty()
                        && !matches!(
                            *part,
                            "public"
                                | "private"
                                | "static"
                                | "void"
                                | "int"
                                | "String"
                                | "bool"
                                | "fn"
                        )
                });
            if let Some(name) = name
                && line
                    .find('(')
                    .is_some_and(|paren| line.find(name).is_some_and(|at| at < paren))
            {
                out.extend(item(
                    name,
                    WorkspaceSymbolKind::Function,
                    path,
                    line_no,
                    None,
                ));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::symbol_relative_path;

    #[test]
    fn symbol_path_filter_matches_workspace_symbol_item_rules() {
        let boundary = "a".repeat(1024);
        let oversized = "a".repeat(1025);
        for good in [
            "src/lib.rs",
            "设计/草案.rs",
            "a b/.hidden",
            boundary.as_str(),
        ] {
            assert!(symbol_relative_path(good).is_some(), "{good:?} 应被接受");
        }
        for bad in [
            "",
            "/etc/passwd",
            "src/",
            "a//b",
            "src/lib.rs\\",
            "src\\lib.rs",
            "\\\\server\\share",
            "src/a:b",
            ".",
            "..",
            "src/./lib.rs",
            "src/../../secret",
            "bad\u{7f}.rs",
            "src/a\tb",
            "src/a\nb",
            "src/a\u{85}b",
            oversized.as_str(),
        ] {
            assert!(
                symbol_relative_path(bad).is_none(),
                "{bad:?} 不得进入符号结果"
            );
        }
    }
}

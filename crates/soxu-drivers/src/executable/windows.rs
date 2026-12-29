use super::{ResolvedExecutable, resolve_executable_in_path};
use crate::DriverError;
use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path};

const MAX_WRAPPER_BYTES: u64 = 64 * 1024;
const MAX_SHIM_DEPTH: usize = 4;

pub(super) fn in_path(name: &str, path: &OsStr) -> Result<ResolvedExecutable, DriverError> {
    for dir in std::env::split_paths(path).filter(|dir| dir.is_absolute()) {
        let candidate = dir.join(name);
        let program = candidate.with_extension("exe");
        if program.is_file() {
            return exe(&program);
        }
        let wrapper = candidate.with_extension("cmd");
        if wrapper.is_file() && name != "node" {
            return cmd(&wrapper, path);
        }
        if ["cmd", "bat", "ps1"]
            .iter()
            .any(|ext| candidate.with_extension(ext).is_file())
        {
            return Err(DriverError::ScriptShim);
        }
    }
    Err(DriverError::BinaryNotFound)
}

pub(super) fn exe(program: &Path) -> Result<ResolvedExecutable, DriverError> {
    unwrap_exe(program, MAX_SHIM_DEPTH)
}

fn unwrap_exe(program: &Path, depth: usize) -> Result<ResolvedExecutable, DriverError> {
    if !has_ext(program, &["exe"]) || is_shell(program) {
        return Err(DriverError::ScriptShim);
    }
    if !program.is_file() {
        return Err(DriverError::BinaryNotFound);
    }
    // 也复核链接实际指向的路径，避免可执行文件别名绕过后缀或伴随 shim 检查。
    let canonical = program
        .canonicalize()
        .map_err(|_| DriverError::BinaryNotFound)?;
    if !has_ext(&canonical, &["exe"]) || is_shell(&canonical) {
        return Err(DriverError::ScriptShim);
    }
    for path in [program, canonical.as_path()] {
        let shim = path.with_extension("shim");
        match fs::symlink_metadata(&shim) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Ok(metadata) if metadata.is_file() && depth > 0 => {}
            _ => return Err(DriverError::ScriptShim),
        }
        let text = read_wrapper(&shim)?;
        let (target, args) = scoop(&text)?;
        let dir = shim.parent().ok_or(DriverError::ScriptShim)?;
        let target = static_path(dir, target)?;
        let mut resolved = unwrap_exe(&target, depth - 1)?;
        resolved.prefix.extend(args);
        return Ok(resolved);
    }
    Ok(ResolvedExecutable::direct(canonical))
}

fn read_wrapper(path: &Path) -> Result<String, DriverError> {
    let file = File::open(path).map_err(|_| DriverError::ScriptShim)?;
    let mut text = String::new();
    file.take(MAX_WRAPPER_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|_| DriverError::ScriptShim)?;
    if text.len() as u64 > MAX_WRAPPER_BYTES || text.contains('\0') {
        return Err(DriverError::ScriptShim);
    }
    Ok(text)
}

fn scoop(text: &str) -> Result<(&str, Vec<OsString>), DriverError> {
    let mut target = None;
    let mut args = None;
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.is_empty() {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or(DriverError::ScriptShim)?;
        let value = value.trim();
        match key.trim() {
            "path" if target.is_none() => {
                target = Some(
                    value
                        .strip_prefix('"')
                        .and_then(|part| part.strip_suffix('"'))
                        .unwrap_or(value),
                );
            }
            "args" if args.is_none() => args = Some(scoop_args(value)?),
            _ => return Err(DriverError::ScriptShim),
        }
    }
    Ok((
        target.ok_or(DriverError::ScriptShim)?,
        args.unwrap_or_default(),
    ))
}

/// 拆分 Scoop 的固定 Windows argv：引号分组，反斜杠只在紧邻引号时转义。
fn scoop_args(raw: &str) -> Result<Vec<OsString>, DriverError> {
    let mut chars = raw.chars().peekable();
    let mut args = Vec::new();
    while chars.next_if(|ch| ch.is_ascii_whitespace()).is_some() || chars.peek().is_some() {
        if chars.peek().is_none_or(|ch| ch.is_ascii_whitespace()) {
            continue;
        }
        let mut quoted = false;
        let mut arg = String::new();
        while let Some(ch) = chars.next_if(|ch| quoted || !ch.is_ascii_whitespace()) {
            if ch == '\\' {
                let mut count = 1;
                while chars.next_if_eq(&'\\').is_some() {
                    count += 1;
                }
                if chars.next_if_eq(&'"').is_some() {
                    arg.extend(std::iter::repeat_n('\\', count / 2));
                    if count % 2 == 0 {
                        quoted = !quoted;
                    } else {
                        arg.push('"');
                    }
                } else {
                    arg.extend(std::iter::repeat_n('\\', count));
                }
            } else if ch == '"' {
                quoted = !quoted;
            } else {
                arg.push(ch);
            }
        }
        if quoted {
            return Err(DriverError::ScriptShim);
        }
        args.push(arg.into());
    }
    Ok(args)
}

fn cmd(wrapper: &Path, path: &OsStr) -> Result<ResolvedExecutable, DriverError> {
    let dir = wrapper.parent().ok_or(DriverError::ScriptShim)?;
    let text = read_wrapper(wrapper)?;
    let mut entry = None;
    for line in text.trim_start_matches('\u{feff}').lines() {
        let line = line.trim().trim_start_matches('@').trim_start();
        let lower = line.to_ascii_lowercase();
        if lower.is_empty() || boilerplate(&lower) {
            continue;
        }
        // npm cmd-shim 的固定转发前缀。不会解释任意命令连接符或转义。
        const NPM_PREFIX: &str = "endlocal & goto #_undefined_# 2>nul || title %comspec% & ";
        let invocation = if lower.starts_with(NPM_PREFIX) {
            &line[NPM_PREFIX.len()..]
        } else {
            line
        };
        let (program, tail) = word(invocation)?;
        let program_lower = program.to_ascii_lowercase();
        let (target, is_js) = if matches!(program_lower.as_str(), "node" | "node.exe" | "%_prog%")
            || dp0(&program_lower).is_some_and(|rest| rest == "node.exe")
        {
            let (target, rest) = word(tail)?;
            if rest != "%*" && !rest.is_empty() {
                return Err(DriverError::ScriptShim);
            }
            (target, true)
        } else {
            if tail != "%*" && !tail.is_empty() {
                return Err(DriverError::ScriptShim);
            }
            (program, false)
        };
        let local = dp0(target);
        // 包管理器入口必须锚定到包装器所在目录；不接受任意环境变量或动态相对路径。
        if is_js && local.is_none() {
            return Err(DriverError::ScriptShim);
        }
        if local.is_some_and(|rest| {
            Path::new(rest)
                .components()
                .any(|component| matches!(component, Component::Prefix(_) | Component::RootDir))
        }) {
            return Err(DriverError::ScriptShim);
        }
        let target = static_path(dir, local.unwrap_or(target))?;
        let allowed = if is_js {
            &["js", "mjs", "cjs"][..]
        } else {
            &["exe"][..]
        };
        if !has_ext(&target, allowed) || (!is_js && is_shell(&target)) {
            return Err(DriverError::ScriptShim);
        }
        let target = target
            .canonicalize()
            .map_err(|_| DriverError::BinaryNotFound)?;
        if !has_ext(&target, allowed) || !target.is_file() {
            return Err(DriverError::ScriptShim);
        }
        let next = (target, is_js);
        if entry.as_ref().is_some_and(|existing| existing != &next) {
            return Err(DriverError::ScriptShim);
        }
        entry = Some(next);
    }
    let (target, is_js) = entry.ok_or(DriverError::ScriptShim)?;
    if !is_js {
        return exe(&target);
    }
    let local_node = dir.join("node.exe");
    let mut node = if local_node.is_file() {
        exe(&local_node)?
    } else {
        resolve_executable_in_path("node", Some(path))?
    };
    if !node.prefix.is_empty()
        || !node
            .program
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case("node.exe"))
    {
        return Err(DriverError::ScriptShim);
    }
    node.prefix.push(target.into_os_string());
    Ok(node)
}

/// 已知 npm/pnpm 模板的非执行性样板。跳过，不运行，也不求值或继承变量赋值。
fn boilerplate(line: &str) -> bool {
    matches!(
        line,
        "echo off"
            | "goto start"
            | ":find_dp0"
            | ":start"
            | "exit /b"
            | "setlocal"
            | "call :find_dp0"
            | "set dp0=%~dp0"
            | ")"
            | ") else ("
            | "if not defined node_path ("
            | r#"if exist "%dp0%\node.exe" ("#
            | r#"if exist "%~dp0\node.exe" ("#
            | r#"set "_prog=%dp0%\node.exe""#
            | r#"set "_prog=node""#
    ) || line.starts_with("set pathext=")
        || (line.starts_with("set \"node_path=") && line.ends_with('"'))
        || line.starts_with("rem ")
        || line.starts_with("::")
}

fn word(line: &str) -> Result<(&str, &str), DriverError> {
    let line = line.trim_start();
    let (word, tail) = if let Some(quoted) = line.strip_prefix('"') {
        let (word, tail) = quoted.split_once('"').ok_or(DriverError::ScriptShim)?;
        if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
            return Err(DriverError::ScriptShim);
        }
        (word, tail)
    } else {
        line.split_at(line.find(char::is_whitespace).unwrap_or(line.len()))
    };
    if word.is_empty() {
        return Err(DriverError::ScriptShim);
    }
    Ok((word, tail.trim_start()))
}

fn dp0(token: &str) -> Option<&str> {
    ["%dp0%", "%~dp0"].into_iter().find_map(|prefix| {
        let (begin, rest) = token.split_at_checked(prefix.len())?;
        begin
            .eq_ignore_ascii_case(prefix)
            .then(|| rest.trim_start_matches(['\\', '/']))
    })
}

fn static_path(dir: &Path, path: &str) -> Result<std::path::PathBuf, DriverError> {
    if path.is_empty()
        || path.chars().any(char::is_control)
        || path.contains(['%', '!', '^', '&', '|', '<', '>', '"', '*', '?'])
    {
        return Err(DriverError::ScriptShim);
    }
    let path = Path::new(path);
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else if path
        .components()
        .any(|component| matches!(component, Component::Prefix(_) | Component::RootDir))
    {
        Err(DriverError::ScriptShim)
    } else {
        Ok(dir.join(path))
    }
}

fn has_ext(path: &Path, extensions: &[&str]) -> bool {
    path.extension().is_some_and(|ext| {
        extensions
            .iter()
            .any(|allowed| ext.eq_ignore_ascii_case(allowed))
    })
}

fn is_shell(path: &Path) -> bool {
    path.file_stem().is_some_and(|name| {
        [
            "cmd",
            "powershell",
            "pwsh",
            "wscript",
            "cscript",
            "mshta",
            "rundll32",
            "regsvr32",
            "bash",
            "sh",
        ]
        .iter()
        .any(|shell| name.eq_ignore_ascii_case(shell))
    })
}

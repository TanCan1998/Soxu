//! 原生 CLI 入口静态发现；解析阶段不启动进程。

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::DriverError;

#[cfg(windows)]
mod windows;

/// 已解析的程序与固定参数。Windows 上最终程序只能是原生 EXE。
#[derive(Debug, PartialEq, Eq)]
pub struct ResolvedExecutable {
    pub(crate) program: PathBuf,
    pub(crate) prefix: Vec<OsString>,
}

impl ResolvedExecutable {
    pub fn program(&self) -> &Path {
        &self.program
    }

    /// 参数作为独立 argv 传递，不是 shell 命令行。
    pub fn prefix(&self) -> &[OsString] {
        &self.prefix
    }

    pub(crate) fn direct(program: PathBuf) -> Self {
        Self {
            program,
            prefix: Vec::new(),
        }
    }
}

/// 在宿主提供的 PATH 中查找单个裸命令名。只扫描绝对目录，不信任当前工作目录。
/// Windows 同目录优先 EXE；有包装器但无法解包时不再越过它搜索其他安装。
pub fn resolve_executable_in_path(
    name: &str,
    path: Option<&OsStr>,
) -> Result<ResolvedExecutable, DriverError> {
    if name.is_empty()
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        return Err(DriverError::BinaryNotFound);
    }
    let path = path.ok_or(DriverError::BinaryNotFound)?;
    #[cfg(windows)]
    {
        windows::in_path(name, path)
    }
    #[cfg(not(windows))]
    {
        std::env::split_paths(path)
            .filter(|dir| dir.is_absolute())
            .find_map(|dir| resolve_executable(&dir.join(name)).ok())
            .ok_or(DriverError::BinaryNotFound)
    }
}

/// 校验显式原生程序路径；Windows 上只对已存在的 EXE 解包 Scoop 伴随文件。
pub fn resolve_executable(program: &Path) -> Result<ResolvedExecutable, DriverError> {
    if !program.is_absolute() {
        return Err(DriverError::RelativePath);
    }
    #[cfg(windows)]
    {
        windows::exe(program)
    }
    #[cfg(not(windows))]
    {
        let metadata = program
            .metadata()
            .map_err(|_| DriverError::BinaryNotFound)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            if metadata.permissions().mode() & 0o111 == 0 {
                return Err(DriverError::BinaryNotFound);
            }
        }
        if !metadata.is_file() {
            return Err(DriverError::BinaryNotFound);
        }
        Ok(ResolvedExecutable::direct(program.to_path_buf()))
    }
}

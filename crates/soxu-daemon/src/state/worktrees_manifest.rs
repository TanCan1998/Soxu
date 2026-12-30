//! 复核后的清单封印：有界内容摘要与同进程普通文件身份。

use sha2::{Digest, Sha256};
use soxu_magpie::{
    WORKTREE_CONTEXT_FILE, WorktreeContext, WorktreeContextError, WorktreeDirectory,
};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read},
};

const MAX_MANIFEST_BYTES: u64 = 16 * 1024;

pub(super) struct CheckedWorktree {
    pub directory: WorktreeDirectory,
    seal: Option<(File, Metadata, [u8; 32])>,
}

impl CheckedWorktree {
    pub(super) fn capture(
        directory: WorktreeDirectory,
        context: &WorktreeContext,
    ) -> Result<Self, WorktreeContextError> {
        let expected = context.expected_manifest()?;
        directory.recheck()?;
        let actual = read_manifest(&directory, false)?;
        let seal = match (expected, actual) {
            (Some(bytes), Some((file, sha))) if <[u8; 32]>::from(Sha256::digest(&bytes)) == sha => {
                Some((file.try_clone()?, file.metadata()?, sha))
            }
            (None, None) => None,
            _ => return Err(WorktreeContextError::Conflict),
        };
        Ok(Self { directory, seal })
    }

    /// Windows 在检查至派生期间持有禁止写入和替换的句柄；Linux 限定目录句柄链并复核 inode。
    pub(super) fn recheck(&self) -> Result<Option<File>, WorktreeContextError> {
        self.directory.recheck()?;
        match (&self.seal, read_manifest(&self.directory, true)?) {
            (None, None) => Ok(None),
            (Some((_original, identity, expected)), Some((current, digest)))
                if *expected == digest && same_file(identity, &current.metadata()?) =>
            {
                Ok(Some(current))
            }
            _ => Err(WorktreeContextError::Conflict),
        }
    }
}

fn read_manifest(
    directory: &WorktreeDirectory,
    _launch: bool,
) -> Result<Option<(File, [u8; 32])>, WorktreeContextError> {
    let path = directory.anchored_path().join(WORKTREE_CONTEXT_FILE);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !plain_manifest(&metadata) {
        return Err(WorktreeContextError::Conflict);
    }
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options
            .share_mode(if _launch { 1 } else { 7 })
            .custom_flags(0x0020_0000); // FILE_SHARE_READ + OPEN_REPARSE_POINT
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(0o4000 | 0o400000); // O_NONBLOCK | O_NOFOLLOW
    }
    let mut file = options.open(&path)?;
    let opened = file.metadata()?;
    if !same_file(&metadata, &opened) {
        return Err(WorktreeContextError::Conflict);
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_MANIFEST_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 != opened.len() || !same_file(&opened, &fs::symlink_metadata(&path)?) {
        return Err(WorktreeContextError::Conflict);
    }
    directory.recheck()?;
    Ok(Some((file, Sha256::digest(&bytes).into())))
}

fn plain_manifest(metadata: &Metadata) -> bool {
    metadata.is_file()
        && !crate::native_assets::is_link(metadata)
        && metadata.len() <= MAX_MANIFEST_BYTES
}

fn same_file(a: &Metadata, b: &Metadata) -> bool {
    if !plain_manifest(a) || !plain_manifest(b) {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (a.dev(), a.ino(), a.ctime(), a.ctime_nsec())
            != (b.dev(), b.ino(), b.ctime(), b.ctime_nsec())
        {
            return false;
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if (a.creation_time(), a.file_attributes()) != (b.creation_time(), b.file_attributes()) {
            return false;
        }
    }
    a.len() == b.len() && a.modified().ok() == b.modified().ok()
}

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use super::git::{self, Git};
use super::platform::{self, Directory, Entry};
use super::*;

pub(in crate::checkpoint) mod encoding;

const MAX_RECORD: u64 = 48 * 1024 * 1024;

pub(super) struct Operation {
    pub(super) id: String,
    state: Directory,
    dir: Directory,
    index: PathBuf,
    hooks: PathBuf,
}

impl Operation {
    pub(super) fn new(state: Directory) -> Result<Self, CheckpointError> {
        let id = git::id();
        private_dir(&state.anchored().join(&id))?;
        let dir = state.child(id.as_ref())?;
        private_dir(&dir.anchored().join("hooks"))?;
        let index = dir.path().join("index");
        let hooks = dir.path().join("hooks");
        state.sync()?;
        dir.sync()?;
        Ok(Self {
            id,
            state,
            dir,
            index,
            hooks,
        })
    }

    pub(super) fn git<'a>(
        &'a self,
        probe: &'a GitProbe,
        root: &'a Path,
        policy: &CheckpointPolicy,
    ) -> Git<'a> {
        Git {
            probe,
            root,
            index: &self.index,
            hooks: &self.hooks,
            deadline: Instant::now() + policy.total_timeout,
            max_output: policy.max_output_bytes,
            timeout: policy.command_timeout,
        }
    }

    pub(super) fn index(&self) -> &Path {
        &self.index
    }

    pub(super) fn hooks(&self) -> &Path {
        &self.hooks
    }

    pub(super) fn directory(&self) -> &Directory {
        &self.dir
    }

    pub(super) fn lock(&self, digest: &str) -> Result<File, CheckpointError> {
        self.lock_kind("worktree", digest)
    }

    /// 同一工作树的不同写操作按用途各自独占，锁文件仍留在应用状态目录。
    pub(super) fn lock_kind(&self, kind: &str, digest: &str) -> Result<File, CheckpointError> {
        // 系统锁随进程退出释放，保留文件以避免两个进程锁住不同 inode。
        let path = self.state.anchored().join(format!("{kind}-{digest}.lock"));
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600).custom_flags(0o400000 | 0o4000);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(3).custom_flags(0x0020_0000);
        }
        let lock = options.open(path)?;
        if !platform::is_regular(&lock.metadata()?) {
            return Err(CheckpointError::Invalid("无效的工作树锁"));
        }
        lock.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => CheckpointError::Busy,
            std::fs::TryLockError::Error(error) => error.into(),
        })?;
        Ok(lock)
    }

    pub(super) fn intent(&self, record: &CheckpointRecord) -> Result<(), CheckpointError> {
        self.write("intent", record)
    }
    pub(super) fn publish(&self, record: &CheckpointRecord) -> Result<(), CheckpointError> {
        self.write("record", record)
    }

    fn write(&self, label: &str, record: &CheckpointRecord) -> Result<(), CheckpointError> {
        self.write_payload(label, &encoding::encode(record)?)
    }

    /// 临时文件 → fsync → 原子重命名 → 同步目录；中断只留前一阶段完整记录。
    pub(super) fn write_payload(&self, label: &str, payload: &[u8]) -> Result<(), CheckpointError> {
        self.state.verify()?;
        self.dir.verify()?;
        if payload.len() as u64 > MAX_RECORD {
            return Err(CheckpointError::Budget("Checkpoint 记录大小"));
        }
        let temporary = self.dir.anchored().join(format!("{label}.pending"));
        let destination = self.dir.anchored().join(label);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(payload)?;
        file.sync_all()?;
        drop(file);
        fs::rename(temporary, destination)?;
        self.dir.sync()?;
        Ok(())
    }
}

pub(super) fn state_directory(path: &Path) -> Result<Directory, CheckpointError> {
    if !path.is_absolute() {
        return Err(CheckpointError::Invalid("应用状态目录必须为绝对路径"));
    }
    let state = Directory::open(path)?;
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::MetadataExt;
        if state.anchored().metadata()?.mode() & 0o077 != 0 {
            return Err(CheckpointError::Invalid("应用状态目录必须为独占权限"));
        }
    }
    Ok(state)
}

fn private_dir(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(target_os = "linux"))]
    fs::create_dir(path)
}

pub(super) async fn inspect(
    probe: &GitProbe,
    repository: &Path,
    operation: &Path,
) -> Result<CheckpointRecord, CheckpointError> {
    platform::platform_observation()?;
    let dir = Directory::open(operation)?;
    let path_id = dir
        .path()
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or(CheckpointError::Invalid("操作目录 ID"))?;
    let mut intent = read(&dir, "intent")?.ok_or(CheckpointError::Invalid("缺少持久 Intent"))?;
    if intent.lifecycle != CheckpointLifecycle::Intent || path_id != intent.checkpoint_id {
        return Err(CheckpointError::Invalid("Intent 绑定不一致"));
    }
    let root = Directory::open(repository)?;

    let index = dir.path().join("index");
    let hooks = dir.path().join("hooks");
    let _hooks = Directory::open(&hooks)?;
    let p = CheckpointPolicy::default();
    let git = Git {
        probe,
        root: root.path(),
        index: &index,
        hooks: &hooks,
        deadline: Instant::now() + p.total_timeout,
        max_output: p.max_output_bytes,
        timeout: p.command_timeout,
    };
    let (root, admin, common, identity) = super::capture::repository_paths(&git, &root).await?;
    if root != intent.before.worktree_root
        || admin != intent.before.git_dir
        || common != intent.before.common_dir
        || identity != intent.before.directory_identity
    {
        return Err(CheckpointError::Invalid("Intent 属于不同的工作树"));
    }
    let reference = intent.reference();
    git.text(&["check-ref-format", &reference]).await?;
    if !git
        .accepted(
            &git::strings(&["symbolic-ref", "-q", &reference]),
            None,
            &[1],
        )
        .await?
        .is_empty()
    {
        return Err(CheckpointError::CasConflict);
    }
    let actual = git
        .accepted(
            &git::strings(&["rev-parse", "--verify", "--quiet", &reference]),
            None,
            &[1],
        )
        .await?;
    if !actual.is_empty() && git::oid(&actual)? != intent.commit_oid {
        return Err(CheckpointError::CasConflict);
    }
    let commit = git
        .text(&["cat-file", "commit", &intent.commit_oid])
        .await?;
    let mut headers = commit.split(|b| *b == b'\n');
    if headers.next() != Some(format!("tree {}", intent.worktree_tree_oid).as_bytes()) {
        return Err(CheckpointError::Invalid("Intent 的树对象不匹配"));
    }
    match intent.parent_oid.as_ref() {
        Some(parent) if headers.next() != Some(format!("parent {parent}").as_bytes()) => {
            return Err(CheckpointError::Invalid("Intent 的父对象不匹配"));
        }
        None if headers
            .next()
            .is_some_and(|line| line.starts_with(b"parent ")) =>
        {
            return Err(CheckpointError::Invalid("Intent 的根提交不匹配"));
        }
        _ => {}
    }
    if let Some(published) = read(&dir, "record")? {
        intent.lifecycle = CheckpointLifecycle::Published;
        if actual.is_empty() || published != intent {
            return Err(CheckpointError::Invalid("发布记录与 Intent 或 ref 不一致"));
        }
    } else if !actual.is_empty() {
        intent.lifecycle = CheckpointLifecycle::Published;
    }
    Ok(intent)
}

/// `list_checkpoints` 的只读结果：跳过计数让损坏记录可见，但不使整次列表失败。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckpointListing {
    /// 已发布且作用域匹配的记录，按 `(turn_index, created_at)` 升序。
    pub records: Vec<CheckpointRecord>,
    /// 存在 `record` 却读不出完整记录的操作目录数量（无法解码、身份矛盾或读取失败）。
    pub skipped: u32,
}

/// 只读枚举状态目录下已发布的 Checkpoint 记录。
///
/// 只读红线：只做目录枚举与记录读取，不打开仓库、不派生 Git 子进程，也不写任何文件。
/// 枚举口径是「含 `record` 的操作目录」：只有 Intent 的在途操作目录直接略过、不计入
/// `skipped`；已存在 `record` 却取不出完整记录的一律计入 `skipped`，不牵连其它记录，
/// 也不让整次列表失败。调用方负责把 `skipped` 作为诊断呈现，而不是当成错误。
pub fn list_checkpoints(
    state_directory: &Path,
    workspace_id: &str,
    session_id: &str,
) -> Result<CheckpointListing, CheckpointError> {
    let state = self::state_directory(state_directory)?;
    let mut names: Vec<OsString> = Vec::new();
    for entry in fs::read_dir(state.anchored())? {
        names.push(entry?.file_name());
        if names.len() >= MAX_ENUMERATED_PATHS {
            break;
        }
    }
    // 目录枚举顺序由文件系统给出，先排序才能让 `skipped` 与结果顺序可复现。
    names.sort();
    let mut records = Vec::new();
    let mut skipped = 0u32;
    for name in names {
        // 锁文件等非目录条目不是操作目录，静默略过。
        let is_directory = platform::metadata_if_present(&state.anchored().join(&name))?
            .is_some_and(|meta| platform::is_plain_directory(&meta));
        if !is_directory {
            continue;
        }
        let dir = match state.child(name.as_os_str()) {
            Ok(dir) => dir,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => {
                skipped = skipped.saturating_add(1);
                continue;
            }
        };
        let payload = match read_payload(&dir, "record") {
            Ok(Some(payload)) => payload,
            Ok(None) => continue,
            Err(_) => {
                skipped = skipped.saturating_add(1);
                continue;
            }
        };
        let record = match encoding::decode(&payload) {
            Ok(record) => record,
            Err(_) => {
                skipped = skipped.saturating_add(1);
                continue;
            }
        };
        // 记录必须与所在操作目录同名：改名或错放的记录不是一条可信记录。
        let bound =
            platform::git_name(&name).is_some_and(|id| id == record.checkpoint_id.as_bytes());
        if !bound {
            skipped = skipped.saturating_add(1);
            continue;
        }
        if record.lifecycle != CheckpointLifecycle::Published
            || record.workspace_id != workspace_id
            || record.session_id != session_id
        {
            continue;
        }
        records.push(record);
    }
    records.sort_by(|left, right| {
        (
            left.turn_index,
            left.created_at.as_str(),
            left.checkpoint_id.as_str(),
        )
            .cmp(&(
                right.turn_index,
                right.created_at.as_str(),
                right.checkpoint_id.as_str(),
            ))
    });
    Ok(CheckpointListing { records, skipped })
}

fn read(dir: &Directory, label: &str) -> Result<Option<CheckpointRecord>, CheckpointError> {
    read_payload(dir, label)?
        .map(|bytes| encoding::decode(&bytes))
        .transpose()
}

pub(super) fn read_payload(
    dir: &Directory,
    label: &str,
) -> Result<Option<Vec<u8>>, CheckpointError> {
    match dir.entry(Path::new(label))? {
        Entry::Absent => Ok(None),
        Entry::Special => Err(CheckpointError::Invalid("记录必须为普通文件")),
        Entry::Regular(mut file) => {
            let (bytes, _) = platform::read_bounded(&mut file, MAX_RECORD)?
                .ok_or(CheckpointError::Budget("Checkpoint 记录大小"))?;
            Ok(Some(bytes))
        }
    }
}

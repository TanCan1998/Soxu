//! 原生历史动作：不透明句柄签发、目标工作区权限边界与续接/分叉内部绑定。

use super::{DaemonState, internal_err, lock_err};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use soxu_core::ReconcileRequest;
use soxu_drivers::NativeCliKind;
use soxu_protocol::{
    ActionableError, ActiveTurnBehavior, DaemonEvent, DaemonFeature, ErrorCode,
    NativeHistoryActionRequest, PermissionLevel, QuickChatSummary, RpcResultData, SessionSummary,
    SessionTarget, TurnLifecycleState, WorkspaceBucket,
};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use uuid::Uuid;

/// 内容前段指纹上限：与驱动历史发现读取上限一致，避免为历史列表做无界磁盘读取。
const SOURCE_FINGERPRINT_PREFIX_BYTES: u64 = 256 * 1024;

/// 原生历史源文件指纹：大小、修改时间、平台文件身份与内容前段 SHA-256。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SourceFingerprint {
    len: u64,
    modified: Option<SystemTime>,
    identity: Option<(u64, u64)>,
    digest: [u8; 32],
}

impl SourceFingerprint {
    /// 重新读取磁盘现场并比对指纹；任何缺失、替换、链接或内容变化均视为失效。
    pub(super) fn matches_source(&self, path: &Path) -> bool {
        capture_source_fingerprint(path).is_some_and(|current| current == *self)
    }
}

/// 进程内已签发历史句柄对应的内部绑定（绝不跨线缆）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HistoryEntryHandle {
    pub entry_id: String,
    pub agent_id: String,
    pub native_id: String,
    pub selector: String,
    pub directory: Option<PathBuf>,
    pub source: PathBuf,
    pub title: String,
    pub can_fork: bool,
    pub fingerprint: SourceFingerprint,
}

fn metadata_is_link(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn metadata_identity(metadata: &std::fs::Metadata) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        Some((metadata.dev(), metadata.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        // 稳定元数据：创建时间与最后写入时间；替换文件会改变该组合。
        Some((metadata.creation_time(), metadata.last_write_time()))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = metadata;
        None
    }
}

/// 捕获历史源文件指纹；符号链接、重解析点、非普通文件或读取期间被改写均拒绝。
pub(super) fn capture_source_fingerprint(path: &Path) -> Option<SourceFingerprint> {
    let before = std::fs::symlink_metadata(path).ok()?;
    if !before.is_file() || metadata_is_link(&before) {
        return None;
    }
    let len = before.len();
    let modified = before.modified().ok();
    let identity = metadata_identity(&before);
    let file = std::fs::File::open(path).ok()?;
    let opened = file.metadata().ok()?;
    if !opened.is_file()
        || metadata_is_link(&opened)
        || opened.len() != len
        || opened.modified().ok() != modified
        || metadata_identity(&opened) != identity
    {
        return None;
    }
    let mut prefix =
        Vec::with_capacity(usize::try_from(len.min(SOURCE_FINGERPRINT_PREFIX_BYTES)).unwrap_or(0));
    file.take(SOURCE_FINGERPRINT_PREFIX_BYTES)
        .read_to_end(&mut prefix)
        .ok()?;
    // 读取后再次核对路径元数据，避免把并发改写中的混合内容记为稳定指纹。
    let after = std::fs::symlink_metadata(path).ok()?;
    if !after.is_file()
        || metadata_is_link(&after)
        || after.len() != len
        || after.modified().ok() != modified
        || metadata_identity(&after) != identity
    {
        return None;
    }
    let mut hasher = Sha256::new();
    hasher.update(b"soxu-native-history-source-v1\0");
    hasher.update(len.to_le_bytes());
    hasher.update((prefix.len() as u64).to_le_bytes());
    hasher.update(&prefix);
    let digest: [u8; 32] = hasher.finalize().into();
    Some(SourceFingerprint {
        len,
        modified,
        identity,
        digest,
    })
}

/// SQLite 内部原生绑定：恢复或分叉模式及驱动使用的选择器。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct NativeBinding {
    pub kind: NativeBindingKind,
    pub agent_id: String,
    pub native_id: String,
    pub selector: String,
    pub directory: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum NativeBindingKind {
    Resume,
    Fork,
}

/// 由驱动、选择器与源指纹派生确定性不透明句柄：`nh_` + 32 位小写十六进制。
#[must_use]
pub(super) fn history_handle_id(
    agent_id: &str,
    selector: &str,
    fingerprint: &SourceFingerprint,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"soxu-native-history-v2\0");
    hasher.update(agent_id.as_bytes());
    hasher.update(b"\0");
    hasher.update((selector.len() as u64).to_le_bytes());
    hasher.update(selector.as_bytes());
    hasher.update(fingerprint.len.to_le_bytes());
    match fingerprint.modified {
        Some(time) => {
            let (tag, duration) = match time.duration_since(SystemTime::UNIX_EPOCH) {
                Ok(duration) => (1u8, duration),
                Err(error) => (2u8, error.duration()),
            };
            hasher.update([tag]);
            hasher.update(duration.as_secs().to_le_bytes());
            hasher.update(duration.subsec_nanos().to_le_bytes());
        }
        None => hasher.update([0]),
    }
    match fingerprint.identity {
        Some((first, second)) => {
            hasher.update([1]);
            hasher.update(first.to_le_bytes());
            hasher.update(second.to_le_bytes());
        }
        None => hasher.update([0]),
    }
    hasher.update(fingerprint.digest);
    let digest = hasher.finalize();
    let mut id = String::from("nh_");
    for byte in digest.iter().take(16) {
        use std::fmt::Write as _;
        let _ = write!(&mut id, "{byte:02x}");
    }
    id
}

/// 历史条目的目录只有在绝对、存在、目录且可表示为 UTF-8 时才视为验证通过。
#[must_use]
pub(super) fn verified_history_directory(cwd: Option<&Path>) -> Option<PathBuf> {
    let path = cwd?;
    if !path.is_absolute() || path.to_str().is_none() {
        return None;
    }
    let canonical = std::fs::canonicalize(path).ok()?;
    if !canonical.is_dir() || canonical.to_str().is_none() {
        return None;
    }
    Some(canonical)
}

pub(super) fn same_directory(left: &Path, right: &Path) -> bool {
    if left == right {
        return true;
    }
    match (std::fs::canonicalize(left), std::fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => {
            #[cfg(windows)]
            {
                left.to_string_lossy()
                    .eq_ignore_ascii_case(&right.to_string_lossy())
            }
            #[cfg(not(windows))]
            {
                left == right
            }
        }
        _ => false,
    }
}

fn history_action_error(code: ErrorCode, summary: &str, remediation: &str) -> ActionableError {
    ActionableError::new(
        code,
        summary,
        "该请求未执行，未创建或修改任何会话与事件",
        remediation,
    )
}

fn sanitize_title(requested: Option<&str>, fallback: &str) -> String {
    let cleaned: String = requested
        .unwrap_or_default()
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.chars().take(80).collect()
    }
}

fn binding_for(handle: &HistoryEntryHandle, kind: NativeBindingKind) -> NativeBinding {
    NativeBinding {
        kind,
        agent_id: handle.agent_id.clone(),
        native_id: handle.native_id.clone(),
        selector: handle.selector.clone(),
        directory: handle
            .directory
            .as_ref()
            .and_then(|directory| directory.to_str())
            .map(str::to_owned),
    }
}

impl DaemonState {
    pub(super) fn resume_native_history(
        &self,
        request: NativeHistoryActionRequest,
    ) -> Result<RpcResultData, ActionableError> {
        self.create_session_from_history(request, NativeBindingKind::Resume)
    }

    pub(super) fn fork_native_history(
        &self,
        request: NativeHistoryActionRequest,
    ) -> Result<RpcResultData, ActionableError> {
        self.create_session_from_history(request, NativeBindingKind::Fork)
    }

    fn create_session_from_history(
        &self,
        request: NativeHistoryActionRequest,
        binding_kind: NativeBindingKind,
    ) -> Result<RpcResultData, ActionableError> {
        self.feature_gate
            .require(DaemonFeature::NativeHistoryActions)?;
        let handle = self
            .discovery
            .native_handle(request.entry_id.as_str())
            .filter(|handle| handle.fingerprint.matches_source(&handle.source))
            .ok_or_else(|| {
                history_action_error(
                    ErrorCode::NotFound,
                    "找不到该原生历史条目或条目已失效",
                    "请重新列出原生历史后选择仍可用的条目再重试",
                )
            })?;
        let kind = NativeCliKind::ALL
            .into_iter()
            .find(|kind| kind.binary_name() == handle.agent_id)
            .ok_or_else(|| {
                history_action_error(
                    ErrorCode::NotFound,
                    "原生历史条目所属驱动不可用",
                    "请重新列出原生历史后重试",
                )
            })?;
        let capabilities = kind.capabilities();
        let supported = match binding_kind {
            NativeBindingKind::Resume => capabilities.resume,
            NativeBindingKind::Fork => capabilities.fork,
        };
        if !supported {
            return Err(history_action_error(
                ErrorCode::Unsupported,
                "该原生驱动不支持所选历史动作",
                "请改用恢复动作或选择其他驱动支持的条目",
            ));
        }

        // 目标工作区权限边界：显式工作区必须与条目验证目录完全一致；
        // 未指定时优先匹配已登记的同一目录工作区，否则落入无项目快速对话。
        let (target, quick_chat) = match request.workspace_id.as_deref() {
            Some(workspace_id) => {
                let root = self.resolve_workspace_root(workspace_id)?;
                let directory = handle.directory.as_deref().ok_or_else(|| {
                    history_action_error(
                        ErrorCode::PolicyDenied,
                        "历史条目缺少可验证的工作目录",
                        "请先核对目标工作区目录或选择其他历史条目",
                    )
                })?;
                if !same_directory(directory, &root) {
                    return Err(history_action_error(
                        ErrorCode::PolicyDenied,
                        "历史条目的工作目录与目标工作区不一致",
                        "请选择与该历史条目目录一致的工作区，或不指定工作区后重试",
                    ));
                }
                (
                    SessionTarget::Workspace {
                        workspace_id: workspace_id.to_owned(),
                    },
                    None,
                )
            }
            None => {
                if let Some(matched) = self.matching_workspace(handle.directory.as_deref()) {
                    (
                        SessionTarget::Workspace {
                            workspace_id: matched,
                        },
                        None,
                    )
                } else {
                    let chat_id = format!("qc_{}", Uuid::new_v4().simple());
                    let title = sanitize_title(
                        request.title.as_deref(),
                        if handle.title.is_empty() {
                            match binding_kind {
                                NativeBindingKind::Resume => "恢复的历史会话",
                                NativeBindingKind::Fork => "分叉的历史会话",
                            }
                        } else {
                            &handle.title
                        },
                    );
                    (
                        SessionTarget::QuickChat {
                            chat_id: chat_id.clone(),
                        },
                        Some(QuickChatSummary {
                            chat_id,
                            title,
                            agent_id: handle.agent_id.clone(),
                            model_id: String::new(),
                            bucket: WorkspaceBucket::Done,
                            archived: false,
                            updated_at: Utc::now(),
                        }),
                    )
                }
            }
        };

        let reconciled = {
            let orchestrator = self
                .orchestrator
                .lock()
                .map_err(|_| lock_err("orchestrator"))?;
            orchestrator.reconcile(ReconcileRequest {
                agent_id: handle.agent_id.clone(),
                current_model: None,
                current_perm: Some(PermissionLevel::ReadOnly),
                current_thinking: None,
                current_behavior: ActiveTurnBehavior::Queue,
            })
        };
        let model_id = reconciled.model;
        let mut quick_chat = quick_chat;
        if let Some(chat) = quick_chat.as_mut() {
            chat.model_id = model_id.clone();
        }

        let now = Utc::now();
        let fallback_title = if handle.title.is_empty() {
            match binding_kind {
                NativeBindingKind::Resume => "恢复的历史会话",
                NativeBindingKind::Fork => "分叉的历史会话",
            }
        } else {
            &handle.title
        };
        let session = SessionSummary {
            session_id: format!("sess_{}", Uuid::new_v4().simple()),
            title: sanitize_title(request.title.as_deref(), fallback_title),
            target,
            agent_id: handle.agent_id.clone(),
            model_id,
            thinking: None,
            permission: PermissionLevel::ReadOnly,
            lifecycle: TurnLifecycleState::Idle,
            bucket: WorkspaceBucket::Done,
            archived: false,
            native_session_id: match binding_kind {
                NativeBindingKind::Resume => Some(handle.native_id.clone()),
                NativeBindingKind::Fork => None,
            },
            created_at: now,
            updated_at: now,
        };
        let binding = binding_for(&handle, binding_kind);
        let binding_json = serde_json::to_string(&binding).map_err(|error| {
            ActionableError::new(
                ErrorCode::InternalError,
                "无法编码原生历史内部绑定",
                "该请求未执行，未创建或修改任何会话与事件",
                "请升级守护进程后重试",
            )
            .with_diagnostic(error.to_string())
        })?;
        self.store
            .create_native_history_session(&session, &binding_json, quick_chat.as_ref())
            .map_err(internal_err)?;

        if let Some(chat) = quick_chat {
            self.emit(DaemonEvent::QuickChatUpdated(chat))?;
        }
        let mut projected = session.clone();
        projected.native_session_id = None;
        self.emit(DaemonEvent::SessionUpdated(projected.clone()))?;
        let mut result = session;
        result.native_session_id = None;
        Ok(RpcResultData::NativeHistoryActioned(result))
    }

    fn matching_workspace(&self, directory: Option<&Path>) -> Option<String> {
        let directory = directory?;
        let snapshot = self.snapshot().ok()?;
        for workspace in snapshot.workspaces {
            if workspace.archived || workspace.needs_recovery {
                continue;
            }
            let Ok(root) = self.resolve_workspace_root(&workspace.workspace_id) else {
                continue;
            };
            if same_directory(directory, &root) {
                return Some(workspace.workspace_id);
            }
        }
        None
    }
}

/// 读取并解析某会话的内部原生绑定（损坏时视为没有绑定）。
pub(super) fn load_binding(
    store: &crate::store::SqliteStore,
    session_id: &str,
) -> Option<NativeBinding> {
    let raw = store.read_native_binding(session_id).ok()??;
    serde_json::from_str(&raw).ok()
}

/// 将内部绑定写回 SQLite（例如分叉首回合成功后转为续接新会话）。
pub(super) fn store_binding(
    store: &crate::store::SqliteStore,
    session_id: &str,
    binding: &NativeBinding,
) -> Result<(), ActionableError> {
    let json = serde_json::to_string(binding).map_err(|error| {
        ActionableError::new(
            ErrorCode::InternalError,
            "无法编码原生历史内部绑定",
            "当前绑定未落盘",
            "请升级守护进程后重试",
        )
        .with_diagnostic(error.to_string())
    })?;
    store
        .write_native_binding(session_id, &json)
        .map_err(internal_err)
}

//! 提交和回退的预演工作状态。

use std::collections::BTreeSet;

use soxu_protocol::{
    CheckpointId, CommitPlanPreview, RewindPlanPreview, RewindTargetAction, RewindWorktreeTarget,
    SafetyId,
};

use super::Load;
use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use crate::modals::commit::{CommitDraft, CommitFile};

/// 结构化提交草稿与当前预演。
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::shell) struct CommitData {
    pub workspace_id: Option<String>,
    pub draft: CommitDraft,
    pub preview: Load<CommitPlanPreview>,
    pub error: Option<String>,
    /// `error` 的显式 UI 结构化来源；外部文本为 `None`。
    pub error_source: Option<crate::i18n::LocalizedSource>,
    pub revision: u64,
    pub execution: Option<(String, u64)>,
}

impl CommitData {
    pub(in crate::shell) fn prepare(
        &mut self,
        workspace_id: &str,
        mut files: Vec<CommitFile>,
    ) -> bool {
        if self.execution.is_some() {
            return false;
        }
        let same_workspace = self.workspace_id.as_deref() == Some(workspace_id);
        if same_workspace {
            let deselected: BTreeSet<_> = self
                .draft
                .files
                .iter()
                .filter(|file| !file.staged)
                .map(|file| file.path.as_str())
                .collect();
            for file in &mut files {
                file.staged = !deselected.contains(file.path.as_str());
            }
            if self.draft.files == files {
                return false;
            }
        }
        self.workspace_id = Some(workspace_id.to_owned());
        self.draft.files = files;
        self.invalidate();
        true
    }

    pub(in crate::shell) fn sync_emoji_prefix(&mut self, enabled: bool) -> bool {
        if self.execution.is_some() {
            return false;
        }
        if self.draft.emoji_prefix == enabled {
            return false;
        }
        self.draft.emoji_prefix = enabled;
        self.invalidate();
        true
    }

    pub(in crate::shell) fn sync_text(&mut self, summary: &str, scope: &str, body: &str) -> bool {
        if self.execution.is_some() {
            return false;
        }
        if self.draft.summary == summary && self.draft.scope == scope && self.draft.body == body {
            return false;
        }
        self.draft.summary = summary.to_owned();
        self.draft.scope = scope.to_owned();
        self.draft.body = body.to_owned();
        self.invalidate();
        true
    }

    pub(in crate::shell) fn invalidate(&mut self) {
        if self.execution.is_some() {
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        self.preview = Load::Idle;
        self.error = None;
        self.error_source = None;
    }

    pub(in crate::shell) fn toggle(&mut self, path: &str) -> bool {
        if self.execution.is_some() {
            return false;
        }
        let Some(index) = self.draft.files.iter().position(|file| file.path == path) else {
            return false;
        };
        self.draft.toggle_file(index);
        self.invalidate();
        true
    }

    pub(in crate::shell) fn selected_paths(&self) -> Vec<String> {
        self.draft
            .staged_files()
            .into_iter()
            .map(|file| file.path.clone())
            .collect()
    }

    pub(in crate::shell) fn message(&self) -> String {
        self.draft.message()
    }

    pub(in crate::shell) fn can_preview(&self) -> bool {
        self.execution.is_none()
            && self.workspace_id.is_some()
            && !self.preview.is_loading()
            && self.draft.can_submit()
    }

    pub(in crate::shell) fn begin_preview(&mut self) {
        if self.execution.is_some() {
            return;
        }
        self.invalidate();
        self.preview = Load::Loading;
    }
}

/// 回退候选检查点行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::shell) struct CheckpointRow {
    pub id: String,
    pub turn_index: u32,
    pub changed_files: u32,
    pub created_at: String,
}

impl CheckpointRow {
    pub(in crate::shell) fn label(&self) -> String {
        e2::rewind_checkpoint_label(self.turn_index, self.changed_files)
    }
}

/// 协议接受的三类回退来源，具体路径由预演返回。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::shell) enum RewindScope {
    #[default]
    Checkpoint,
    SafetyWorktree,
    SafetyIndex,
}

impl RewindScope {
    pub(in crate::shell) const ALL: [Self; 3] =
        [Self::Checkpoint, Self::SafetyWorktree, Self::SafetyIndex];

    pub(in crate::shell) const fn label(self) -> LocalizedStr {
        match self {
            Self::Checkpoint => e2::REWIND_SCOPE_CHECKPOINT,
            Self::SafetyWorktree => e2::REWIND_SCOPE_SAFETY_TREE,
            Self::SafetyIndex => e2::REWIND_SCOPE_SAFETY_INDEX,
        }
    }
}

/// 检查点回退与计划确认。
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::shell) struct RewindData {
    pub workspace_id: Option<String>,
    pub session_id: Option<String>,
    pub checkpoints: Load<Vec<CheckpointRow>>,
    pub selected: Option<String>,
    pub scope: RewindScope,
    pub preview: Load<RewindPlanPreview>,
    pub error: Option<String>,
    /// `error` 的显式 UI 结构化来源；外部文本为 `None`。
    pub error_source: Option<crate::i18n::LocalizedSource>,
    pub revision: u64,
    pub execution: Option<(String, u64)>,
    pub target_generation: u64,
    safety_id: String,
    acknowledged: Option<(String, String)>,
}

impl RewindData {
    pub(in crate::shell) fn set_target(&mut self, target: Option<(&str, &str)>) -> bool {
        if self.execution.is_some() {
            return false;
        }
        let current = self.workspace_id.as_deref().zip(self.session_id.as_deref());
        if current == target {
            return false;
        }
        (self.workspace_id, self.session_id) = target
            .map_or((None, None), |(workspace, session)| {
                (Some(workspace.to_owned()), Some(session.to_owned()))
            });
        self.target_generation = self.target_generation.wrapping_add(1);
        self.checkpoints = Load::Idle;
        self.selected = None;
        self.invalidate();
        true
    }

    pub(in crate::shell) fn select(&mut self, id: &str) -> bool {
        if self.execution.is_some() {
            return false;
        }
        if self.selected.as_deref() == Some(id) {
            return false;
        }
        self.selected = Some(id.to_owned());
        self.invalidate();
        true
    }

    pub(in crate::shell) fn set_scope(&mut self, scope: RewindScope) -> bool {
        if self.execution.is_some() {
            return false;
        }
        if self.scope == scope {
            return false;
        }
        self.scope = scope;
        self.invalidate();
        true
    }

    pub(in crate::shell) fn set_safety_id(&mut self, id: &str) -> bool {
        if self.execution.is_some() {
            return false;
        }
        if self.safety_id == id {
            return false;
        }
        self.safety_id = id.to_owned();
        self.invalidate();
        true
    }

    pub(in crate::shell) fn action(&self) -> Option<RewindTargetAction> {
        let safety = || (!self.safety_id.is_empty()).then(|| SafetyId(self.safety_id.clone()));
        Some(match self.scope {
            RewindScope::Checkpoint => RewindTargetAction::RestoreWorktree {
                target: RewindWorktreeTarget::Checkpoint {
                    checkpoint_id: CheckpointId(self.selected.clone()?),
                },
            },
            RewindScope::SafetyWorktree => RewindTargetAction::RestoreWorktree {
                target: RewindWorktreeTarget::Safety {
                    safety_id: safety()?,
                },
            },
            RewindScope::SafetyIndex => RewindTargetAction::RestoreIndex {
                safety_id: safety()?,
            },
        })
    }

    pub(in crate::shell) fn can_preview(&self) -> bool {
        self.execution.is_none()
            && !self.preview.is_loading()
            && self.workspace_id.is_some()
            && self.session_id.is_some()
            && self.action().is_some()
    }

    pub(in crate::shell) fn invalidate(&mut self) {
        if self.execution.is_some() {
            return;
        }
        self.revision = self.revision.wrapping_add(1);
        self.preview = Load::Idle;
        self.acknowledged = None;
        self.error = None;
        self.error_source = None;
    }

    pub(in crate::shell) fn begin_preview(&mut self) {
        if self.execution.is_some() {
            return;
        }
        self.invalidate();
        self.preview = Load::Loading;
    }

    pub(in crate::shell) fn acknowledge(&mut self) -> bool {
        if self.execution.is_some() {
            return false;
        }
        let Some(plan) = self.preview.ready() else {
            return false;
        };
        self.acknowledged = if self.is_acknowledged() {
            None
        } else {
            Some((plan.operation_id.0.clone(), plan.plan_digest.clone()))
        };
        true
    }

    pub(in crate::shell) fn is_acknowledged(&self) -> bool {
        self.preview
            .ready()
            .zip(self.acknowledged.as_ref())
            .is_some_and(|(plan, (id, digest))| {
                plan.operation_id.0 == *id && plan.plan_digest == *digest
            })
    }
}

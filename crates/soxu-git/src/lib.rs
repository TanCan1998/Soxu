//! Git Worktree 隔离池、对话轮次级 Checkpoint 快照、Rewind 回退与结构化 Diff。

use serde::{Deserialize, Serialize};

mod checkpoint;
mod commit;
mod diff;
mod probe;
mod project;
mod repository_create;
mod status;
mod tree;
mod worktree_checkout;
mod worktree_lifecycle;
mod worktree_recovery;
mod worktrees;

pub use checkpoint::{
    CheckpointError, CheckpointLifecycle, CheckpointListing, CheckpointObservation,
    CheckpointOptions, CheckpointPolicy, CheckpointRecord, CheckpointScope, CheckpointStage,
    CoverageManifest, CoveredPath, Omission, OmissionReason, RewindActionOutcome,
    RewindActionScope, RewindApplyError, RewindApplyOptions, RewindApplyReport, RewindApplyStage,
    RewindApplyStatus, RewindApproval, RewindApprovalTicket, RewindBlocker, RewindBlockerCode,
    RewindChangeKind, RewindConsumption, RewindError, RewindObservationDrift, RewindObserved,
    RewindOptions, RewindPathOutcome, RewindPathPreview, RewindPathResult, RewindPlan,
    RewindPlanBindings, RewindPolicy, RewindPreviewRequest, RewindStage, RewindTargetAction,
    RewindWorktreeTarget, SafetyBlockReason, SafetyDomain, SafetyError, SafetyIncomplete,
    SafetyLifecycle, SafetyOptions, SafetyPolicy, SafetyProtectionState, SafetyRetentionPolicy,
    SafetySnapshotRecord, SafetyStage, SafetyUntrackedPolicy, SafetyVerificationState,
    list_checkpoints, rewind_consumed_safety, rewind_plan_digest, verify_rewind_approval,
};
pub use commit::{
    CommitBlocker, CommitBlockerCode, CommitChangeKind, CommitConfigSource, CommitContentSource,
    CommitHookPresence, CommitHooksSummary, CommitIndexAction, CommitIndexEntryChange,
    CommitIndexInstall, CommitIndexInstallState, CommitIndexSuccessor, CommitIndexSyncPlan,
    CommitIndexUpdate, CommitPathPreview, CommitPlanBindings, CommitPlanPreview, CommitPlanTotals,
    CommitPolicy, CommitPreviewError, CommitPreviewRequest, CommitPublishError, CommitPublishFault,
    CommitPublishIntent, CommitPublishReport, CommitPublishStage, CommitPublishTicket,
    CommitRenameConfirmation, CommitRenamePreview, CommitRisk, CommitSelectedTreeEntry,
    CommitSelection, CommitSigningSummary, CommitStagedChange, CommitStagedLeftover,
    CommitTreeEntry, CommitTreeError, CommitTreePreview, CommitTreeScope, commit_plan_digest,
    verify_commit_plan,
};
pub use diff::{
    DiffBaseline, DiffChange, DiffError, DiffFileMode, DiffKind, DiffObservation, DiffOutput,
    DiffRequest, DiffResult, DiffReview, FixedDiffChange, FixedDiffCoverage, FixedDiffEndpoint,
    FixedDiffError, FixedDiffHunk, FixedDiffIdentity, FixedDiffIncomplete, FixedDiffKind,
    FixedDiffRequest, FixedDiffResult, MAX_DIFF_PATH_BYTES, MAX_DIFF_PATHS,
};
pub use probe::{GitError, GitProbe, HeadState, RepositorySnapshot};
pub use project::{LocalProject, ProjectOpenError, WorktreeIdentity};
pub use repository_create::{
    InitMode, RepositoryCreateCoordinator, RepositoryCreateError, RepositoryCreateOutcome,
    RepositoryCreateRequest, RepositoryCreateResult, RepositoryCreateStage, RepositoryObservation,
    RepositoryOperation, RepositoryOperationRecord, RepositorySource, RepositoryTargetState,
    RepositoryTerminalState,
};
pub use status::{
    ChangeStatus, GitPath, OrdinaryChange, ParseError, RenameChange, StatusEntry, StatusHeader,
    StatusSnapshot, SubmoduleStatus, UnmergedChange, parse_status,
};
pub use tree::{
    MAX_TREE_DEPTH, MAX_TREE_ENTRIES, MAX_TREE_PATH_BYTES, MAX_TREE_SINGLE_PATH_BYTES, TreeEntry,
    TreeEntryKind, TreeError, TreeIncomplete, TreeRequest, TreeResult,
};

pub use worktree_checkout::{CheckoutError, CheckoutStage, CheckoutStatus};
pub use worktree_lifecycle::{
    ExecutionRecord, ExecutionResult, ExecutionStage, PersistentIntent, RegistrationObservation,
    RegistrationOutcome, TargetState, VerifiedRegistration, WorktreeLifecycleError,
    WorktreeRegistrationCoordinator, WorktreeRegistrationRequest,
};

pub use worktree_recovery::{
    EvidenceGap, ObservedWorktreeState, PartialCleanupPreview, PartialCleanupRejection,
    PartialCleanupScope, PreviewObservation, PreviewOutcome, PrunePreview, PrunePreviewCandidate,
    PruneRejection, RecoveryCancellation, RecoveryConfirmation, RecoveryExecuteError,
    RecoveryExecutionOutcome, RecoveryExecutionPreview, RecoveryExecutionRecord, RecoveryNote,
    RecoveryObservation, RecoveryOperation, RecoveryPreviewDigest, RecoveryPreviewError,
    RecoveryPreviewRequest, RemoveRegistrationPreview, RemoveRegistrationRejection,
    RemoveRegistrationScope, RepairPreview, RepairPreviewCandidate, RepairRejection, UnlockPreview,
    UnlockPreviewCandidate, UnlockRejection, WorktreeObservationKind, recovery_preview_digest,
};

pub use worktrees::{
    WorktreeAnnotation, WorktreeEntry, WorktreeHead, WorktreeInventory, WorktreeInventoryError,
    WorktreeKind, WorktreeParseError, WorktreePath, parse_worktrees,
};

/// 与对话轮次绑定的 Git 检查点摘要。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointSummary {
    pub checkpoint_id: String,
    pub turn_index: u32,
    pub commit_oid: String,
    pub changed_files: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructs_checkpoint_summary() {
        let cp = CheckpointSummary {
            checkpoint_id: "cp_01".to_owned(),
            turn_index: 1,
            commit_oid: "01234567".to_owned(),
            changed_files: 3,
        };
        assert_eq!(cp.turn_index, 1);
    }
}

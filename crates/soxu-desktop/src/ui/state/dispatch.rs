//! 工作台动作的连接检查与分派。

use super::*;
use crate::i18n::text::state as copy;

impl WorkbenchState {
    /// 应用一条动作，返回需要壳层执行的副作用。
    pub fn dispatch(&mut self, action: WorkbenchAction, ctx: &ActionContext<'_>) -> Vec<Effect> {
        self.reconcile_close_confirmation(ctx.connected, ctx.snapshot, ctx.now_ms);
        if !ctx.connected
            && matches!(
                action,
                WorkbenchAction::RefreshSnapshot
                    | WorkbenchAction::RetryDiff
                    | WorkbenchAction::RetryDiffReview
                    | WorkbenchAction::RetryFiles
                    | WorkbenchAction::RetryScripts
                    | WorkbenchAction::RetryTerminal
            )
        {
            self.toasts.push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(copy::OFFLINE),
                Some(crate::i18n::LocalizedSource::from_localized(
                    copy::CONNECT_HINT,
                )),
                ctx.now_ms,
            );
            return Vec::new();
        }

        match action {
            WorkbenchAction::ToggleSidebar
            | WorkbenchAction::ToggleInspector
            | WorkbenchAction::SetPanelWidth { .. }
            | WorkbenchAction::ResetPanelWidth(..)
            | WorkbenchAction::ToggleTreeNode(..)
            | WorkbenchAction::ActivateWorkspace(..)
            | WorkbenchAction::ActivateSession(..)
            | WorkbenchAction::OpenTab(..)
            | WorkbenchAction::CloseTab(..)
            | WorkbenchAction::CloseTabs(..)
            | WorkbenchAction::CloseActiveTab
            | WorkbenchAction::CycleTab(..)
            | WorkbenchAction::RefreshSnapshot => self.dispatch_navigation(action, ctx),
            WorkbenchAction::OpenSearch
            | WorkbenchAction::CloseSearch
            | WorkbenchAction::SetSearchQuery(..)
            | WorkbenchAction::PollSearch
            | WorkbenchAction::SearchMove(..)
            | WorkbenchAction::SearchSectionJump(..)
            | WorkbenchAction::SearchConfirm
            | WorkbenchAction::OpenSettings
            | WorkbenchAction::CloseSettings
            | WorkbenchAction::SelectSettingsSection(..)
            | WorkbenchAction::SettingsNavigate(..)
            | WorkbenchAction::SetSettingsQuery(..)
            | WorkbenchAction::OpenModal(..)
            | WorkbenchAction::CloseModal
            | WorkbenchAction::ToggleDrawer(..)
            | WorkbenchAction::Escape
            | WorkbenchAction::Notify { .. }
            | WorkbenchAction::DismissToast(..)
            | WorkbenchAction::TickToasts
            | WorkbenchAction::RunSearchAction(..)
            | WorkbenchAction::SetPairingInput(..)
            | WorkbenchAction::SetPairingMode(..)
            | WorkbenchAction::PairingSubmit => self.dispatch_overlays(action, ctx),
            WorkbenchAction::CycleTheme
            | WorkbenchAction::SetTheme(..)
            | WorkbenchAction::SetLocale(..)
            | WorkbenchAction::CycleDensity
            | WorkbenchAction::ToggleCodeFollowsUi
            | WorkbenchAction::ToggleReduceMotion
            | WorkbenchAction::SetUiFontSize(..)
            | WorkbenchAction::SetAccentPreset(..)
            | WorkbenchAction::SetSurfaceMaterial(..)
            | WorkbenchAction::PersistPreferences => self.dispatch_preferences(action, ctx),
            WorkbenchAction::ToggleInbox
            | WorkbenchAction::ToggleImportHistory
            | WorkbenchAction::SetWorkspaceArchived { .. }
            | WorkbenchAction::SetSessionArchived { .. }
            | WorkbenchAction::SetArchived { .. }
            | WorkbenchAction::ForgetWorkspace(..)
            | WorkbenchAction::DetachSubagent(..)
            | WorkbenchAction::CreateQuickChat
            | WorkbenchAction::OpenWorkspace
            | WorkbenchAction::RevealWorkspace { .. } => self.dispatch_workspace(action, ctx),
            WorkbenchAction::ActivateRightPanelTab(..)
            | WorkbenchAction::CycleRightPanelTab(..)
            | WorkbenchAction::RightPanelTabBoundary { .. }
            | WorkbenchAction::CycleDiffBase(..)
            | WorkbenchAction::ToggleDiffViewMode
            | WorkbenchAction::FocusDiffFilter
            | WorkbenchAction::SetDiffFilter(..)
            | WorkbenchAction::EscapeDiffFilter
            | WorkbenchAction::MoveDiffSelection(..)
            | WorkbenchAction::DiffSelectionBoundary { .. }
            | WorkbenchAction::SelectDiffFile(..)
            | WorkbenchAction::FocusFileFilter
            | WorkbenchAction::SetFileFilter(..)
            | WorkbenchAction::EscapeFileFilter
            | WorkbenchAction::MoveFileSelection(..)
            | WorkbenchAction::FileSelectionBoundary { .. }
            | WorkbenchAction::SelectFileRow(..)
            | WorkbenchAction::RetryDiff
            | WorkbenchAction::RetryDiffReview
            | WorkbenchAction::RetryFiles
            | WorkbenchAction::RetryScripts
            | WorkbenchAction::InspectScriptRow(..)
            | WorkbenchAction::CloseScriptDetail
            | WorkbenchAction::FocusScriptFilter
            | WorkbenchAction::SetScriptFilter(..)
            | WorkbenchAction::MoveScriptSelection(..)
            | WorkbenchAction::TerminalResize { .. }
            | WorkbenchAction::SelectScriptRow(..)
            | WorkbenchAction::RequestScriptRun(..)
            | WorkbenchAction::RequestScriptStop { .. }
            | WorkbenchAction::ConfirmScriptPending
            | WorkbenchAction::CancelScriptPending
            | WorkbenchAction::ReconnectDaemon
            | WorkbenchAction::RetryTerminal
            | WorkbenchAction::CloseTerminal
            | WorkbenchAction::ClearTerminal
            | WorkbenchAction::CopyTerminal
            | WorkbenchAction::PasteTerminal
            | WorkbenchAction::TerminalKey(..)
            | WorkbenchAction::SyncTerminalSession(..)
            | WorkbenchAction::RevealDiff { .. }
            | WorkbenchAction::RevealCheckpointDiff { .. } => self.dispatch_inspector(action, ctx),
        }
    }
}

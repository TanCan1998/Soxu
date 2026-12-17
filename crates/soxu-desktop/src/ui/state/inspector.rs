//! 右侧检视器、脚本及终端动作。

use super::*;
use crate::i18n::text::state as copy;

impl WorkbenchState {
    pub(super) fn dispatch_inspector(
        &mut self,
        action: WorkbenchAction,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        match action {
            WorkbenchAction::ActivateRightPanelTab(tab) => {
                let changed = self.right_panel.active != tab;
                self.right_panel.activate(tab);
                if changed {
                    self.ensure_active_tab_loaded()
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::CycleRightPanelTab(delta) => {
                self.right_panel.cycle_tab(delta);
                Vec::new()
            }
            WorkbenchAction::RightPanelTabBoundary { last } => {
                self.right_panel.activate_boundary(last);
                Vec::new()
            }
            WorkbenchAction::CycleDiffBase(delta) => {
                self.right_panel.diff.cycle_base(delta);
                // 换基准必须重取：旧清单属于旧基准，不得继续展示。
                self.reload_diff()
            }
            WorkbenchAction::ToggleDiffViewMode => {
                self.right_panel.diff.mode = self.right_panel.diff.mode.toggled();
                Vec::new()
            }
            WorkbenchAction::FocusDiffFilter => self.focus_filter(FilterFocus::Diff),
            WorkbenchAction::SetDiffFilter(text) => {
                self.right_panel.diff.set_filter(text);
                Vec::new()
            }
            WorkbenchAction::EscapeDiffFilter => self.escape_filter(FilterFocus::Diff),
            WorkbenchAction::MoveDiffSelection(delta) => {
                let before = self.right_panel.diff.selected;
                self.right_panel.diff.select_step(delta);
                if self.right_panel.diff.selected != before {
                    self.begin_review()
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::DiffSelectionBoundary { last } => {
                let before = self.right_panel.diff.selected;
                self.right_panel.diff.select_boundary(last);
                if self.right_panel.diff.selected != before {
                    self.begin_review()
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::SelectDiffFile(index) => {
                let before = self.right_panel.diff.selected;
                self.right_panel.diff.select(index);
                if self.right_panel.diff.selected != before {
                    self.begin_review()
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::FocusFileFilter => self.focus_filter(FilterFocus::Files),
            WorkbenchAction::SetFileFilter(text) => {
                self.right_panel.set_filter(text);
                Vec::new()
            }
            WorkbenchAction::EscapeFileFilter => self.escape_filter(FilterFocus::Files),
            WorkbenchAction::MoveFileSelection(delta) => {
                self.right_panel.move_selection(delta);
                Vec::new()
            }
            WorkbenchAction::FileSelectionBoundary { last } => {
                self.right_panel.selection_boundary(last);
                Vec::new()
            }
            WorkbenchAction::SelectFileRow(index) => self.activate_file_row(index, ctx),
            WorkbenchAction::RetryDiff => self.reload_diff(),
            WorkbenchAction::RetryDiffReview => self.begin_review(),
            WorkbenchAction::RetryFiles => self.reload_files(),
            WorkbenchAction::RetryScripts => self.reload_scripts(),
            WorkbenchAction::InspectScriptRow(index) => {
                match self.right_panel.scripts.open_detail(index) {
                    Some(run_id) => vec![Effect::InspectScript { run_id }],
                    None => Vec::new(),
                }
            }
            WorkbenchAction::CloseScriptDetail => {
                self.right_panel.scripts.close_detail();
                Vec::new()
            }
            WorkbenchAction::FocusScriptFilter => self.focus_filter(FilterFocus::Scripts),
            WorkbenchAction::SetScriptFilter(text) => {
                self.right_panel.scripts.filter = text;
                self.right_panel.scripts.selected = None;
                Vec::new()
            }
            WorkbenchAction::MoveScriptSelection(delta) => {
                self.right_panel.scripts.select_step(delta);
                Vec::new()
            }
            WorkbenchAction::TerminalResize { columns, rows } => {
                let Some(session_id) = self.right_panel.terminal.active_key().map(str::to_owned)
                else {
                    return Vec::new();
                };
                match self
                    .right_panel
                    .terminal
                    .begin_resize(&session_id, columns, rows)
                {
                    Some((columns, rows)) => vec![Effect::ResizePty { columns, rows }],
                    // 同一尺寸不重复下发（去抖）。
                    None => Vec::new(),
                }
            }
            WorkbenchAction::SelectScriptRow(index) => {
                if index < self.right_panel.scripts.entries.len() {
                    self.right_panel.scripts.selected = Some(index);
                    self.right_panel.scripts.confirm = None;
                }
                Vec::new()
            }
            WorkbenchAction::RequestScriptRun(index) => {
                match self.right_panel.scripts.request_start(index, now_dt(ctx)) {
                    StartDecision::Start { script_id } => vec![Effect::RunScript { script_id }],
                    StartDecision::NeedsConfirm => Vec::new(),
                    StartDecision::AlreadyRunning => {
                        self.toasts.push_ui(
                            ToastLevel::Info,
                            crate::i18n::LocalizedSource::from_localized(
                                copy::SCRIPT_ALREADY_RUNNING,
                            ),
                            Some(crate::i18n::LocalizedSource::from_localized(
                                copy::SCRIPT_ALREADY_RUNNING_HINT,
                            )),
                            ctx.now_ms,
                        );
                        Vec::new()
                    }
                    StartDecision::Missing => {
                        self.toasts.push_ui(
                            ToastLevel::Warning,
                            crate::i18n::LocalizedSource::from_localized(copy::SCRIPT_MISSING),
                            Some(crate::i18n::LocalizedSource::from_localized(
                                copy::SCRIPT_MISSING_HINT,
                            )),
                            ctx.now_ms,
                        );
                        Vec::new()
                    }
                }
            }
            WorkbenchAction::RequestScriptStop { index, force } => {
                if force {
                    match self.right_panel.scripts.request_force_stop(index) {
                        crate::right_panel::StopDecision::NeedsConfirm => Vec::new(),
                        _ => {
                            self.toasts.push_ui(
                                ToastLevel::Warning,
                                crate::i18n::LocalizedSource::from_localized(
                                    copy::NO_SCRIPT_FORCE_STOP,
                                ),
                                Some(crate::i18n::LocalizedSource::from_localized(
                                    copy::NO_SCRIPT_RUNNING,
                                )),
                                ctx.now_ms,
                            );
                            Vec::new()
                        }
                    }
                } else {
                    match self.right_panel.scripts.request_stop(index) {
                        crate::right_panel::StopDecision::Stop { run_id } => {
                            vec![Effect::StopScript {
                                run_id,
                                force: false,
                            }]
                        }
                        _ => {
                            self.toasts.push_ui(
                                ToastLevel::Warning,
                                crate::i18n::LocalizedSource::from_localized(copy::NO_SCRIPT_STOP),
                                Some(crate::i18n::LocalizedSource::from_localized(
                                    copy::SCRIPT_WAIT_FOR_START,
                                )),
                                ctx.now_ms,
                            );
                            Vec::new()
                        }
                    }
                }
            }
            WorkbenchAction::ConfirmScriptPending => {
                if let Some(script_id) = self.right_panel.scripts.confirm_start(now_dt(ctx)) {
                    vec![Effect::RunScript { script_id }]
                } else if let Some(run_id) = self.right_panel.scripts.confirm_force_stop() {
                    vec![Effect::StopScript {
                        run_id,
                        force: true,
                    }]
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::CancelScriptPending => {
                self.right_panel.scripts.cancel_confirm();
                Vec::new()
            }
            WorkbenchAction::ReconnectDaemon => vec![Effect::ReconnectDaemon],
            WorkbenchAction::RetryTerminal => {
                if let Some(session_id) = self.right_panel.terminal.active_key().map(str::to_owned)
                {
                    self.right_panel.terminal.begin_reconnect(&session_id);
                    vec![Effect::OpenPty]
                } else {
                    Vec::new()
                }
            }
            WorkbenchAction::CloseTerminal => vec![Effect::ClosePty],
            WorkbenchAction::ClearTerminal => {
                if let Some(session_id) = self.right_panel.terminal.active_key().map(str::to_owned)
                {
                    self.right_panel.terminal.clear(&session_id);
                }
                Vec::new()
            }
            WorkbenchAction::CopyTerminal => vec![Effect::CopyTerminalBuffer],
            WorkbenchAction::PasteTerminal => vec![Effect::PasteIntoTerminal],
            WorkbenchAction::TerminalKey(action) => self.terminal_key(action, ctx),
            WorkbenchAction::SyncTerminalSession(session_id) => {
                self.sync_terminal_session(session_id)
            }
            WorkbenchAction::RevealDiff { path } => self.reveal_diff(path, ctx),
            WorkbenchAction::RevealCheckpointDiff { checkpoint_id } => {
                self.reveal_checkpoint_diff(checkpoint_id, ctx)
            }
            _ => unreachable!("action routed to the wrong domain"),
        }
    }
}

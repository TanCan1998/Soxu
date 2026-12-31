//! 命令面板、设置、模态、抽屉及配对。

use super::*;
use crate::i18n::text::state as copy;

impl WorkbenchState {
    pub(super) fn dispatch_overlays(
        &mut self,
        action: WorkbenchAction,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        match action {
            WorkbenchAction::OpenSearch => {
                match self
                    .overlay
                    .open_palette(ctx.catalog, FocusReturn::SearchTrigger)
                {
                    OverlayOpen::Opened => Vec::new(),
                    OverlayOpen::AlreadyOpen => Vec::new(),
                    OverlayOpen::RejectedModalLock => {
                        self.warn_locked(copy::SEARCH_PANEL, ctx.now_ms);
                        Vec::new()
                    }
                }
            }
            WorkbenchAction::CloseSearch => {
                if self.overlay.palette().is_open() {
                    let outcome = self.overlay.escape(ctx.catalog);
                    return focus_effect(outcome);
                }
                Vec::new()
            }
            WorkbenchAction::SetSearchQuery(query) => {
                self.overlay.palette_mut().set_query(query, ctx.now_ms);
                Vec::new()
            }
            WorkbenchAction::PollSearch => {
                self.overlay.palette_mut().poll(ctx.now_ms, ctx.catalog);
                Vec::new()
            }
            WorkbenchAction::SearchMove(delta) => {
                self.overlay.palette_mut().move_selection(delta);
                Vec::new()
            }
            WorkbenchAction::SearchSectionJump(delta) => {
                self.overlay.palette_mut().jump_section(delta);
                Vec::new()
            }
            WorkbenchAction::SearchConfirm => match self.overlay.confirm_palette() {
                Some(action) => {
                    let focus = self
                        .overlay
                        .take_focus_return()
                        .map_or_else(Vec::new, |target| vec![Effect::RestoreFocus(target)]);
                    let mut effects = focus;
                    effects.extend(self.run_search_action(action, ctx));
                    effects
                }
                None => {
                    self.toasts.push_ui(
                        ToastLevel::Warning,
                        crate::i18n::LocalizedSource::from_localized(copy::SEARCH_NO_ACTION),
                        Some(crate::i18n::LocalizedSource::from_localized(
                            copy::SEARCH_NO_ACTION_HINT,
                        )),
                        ctx.now_ms,
                    );
                    Vec::new()
                }
            },
            WorkbenchAction::OpenSettings => {
                match self.overlay.open_settings(FocusReturn::SettingsButton) {
                    OverlayOpen::Opened => Vec::new(),
                    OverlayOpen::AlreadyOpen => Vec::new(),
                    OverlayOpen::RejectedModalLock => {
                        self.warn_locked(copy::SETTINGS, ctx.now_ms);
                        Vec::new()
                    }
                }
            }
            WorkbenchAction::CloseSettings => {
                if self.overlay.settings().is_open() {
                    let outcome = self.overlay.escape(ctx.catalog);
                    return focus_effect(outcome);
                }
                Vec::new()
            }
            WorkbenchAction::SelectSettingsSection(section) => {
                self.overlay.activate_settings_section(section);
                Vec::new()
            }
            WorkbenchAction::SettingsNavigate(delta) => {
                self.overlay.settings_mut().navigate(delta);
                Vec::new()
            }
            WorkbenchAction::SetSettingsQuery(query) => {
                self.overlay.settings_mut().set_query(query);
                Vec::new()
            }
            WorkbenchAction::OpenModal(kind) => self.open_modal(kind, ctx),
            WorkbenchAction::CloseModal => {
                if self.overlay.modals().is_open() {
                    let outcome = self.overlay.escape(ctx.catalog);
                    return focus_effect(outcome);
                }
                Vec::new()
            }
            WorkbenchAction::ToggleDrawer(OverlayKind::LeftDrawer) if ctx.sidebar_narrow => {
                self.toggle_sidebar_drawer(ctx.now_ms)
            }
            WorkbenchAction::ToggleDrawer(kind) => {
                if kind == OverlayKind::RightDrawer {
                    self.overlay
                        .toggle_right_drawer(FocusReturn::InspectorToggle);
                }
                Vec::new()
            }
            WorkbenchAction::Escape => {
                self.cancel_close_confirmation();
                let outcome = self.overlay.escape(ctx.catalog);
                focus_effect(outcome)
            }
            WorkbenchAction::Notify {
                level,
                title,
                detail,
            } => {
                self.toasts.push_ui(
                    level,
                    crate::i18n::LocalizedSource::from_localized(title),
                    detail.map(crate::i18n::LocalizedSource::from_localized),
                    ctx.now_ms,
                );
                Vec::new()
            }
            WorkbenchAction::DismissToast(id) => {
                self.dismiss_close_confirmation(id);
                self.toasts.dismiss(id);
                Vec::new()
            }
            WorkbenchAction::TickToasts => {
                self.toasts.tick(ctx.now_ms);
                Vec::new()
            }
            WorkbenchAction::RunSearchAction(action) => self.run_search_action(action, ctx),
            WorkbenchAction::SetPairingInput(text) => {
                self.pairing.input = text;
                self.pairing.error = None;
                Vec::new()
            }
            WorkbenchAction::SetPairingMode(mode) => {
                self.pairing.set_mode(mode);
                Vec::new()
            }
            WorkbenchAction::PairingSubmit => self.pairing_submit(ctx),
            _ => unreachable!("action routed to the wrong domain"),
        }
    }

    /// 提交配对：本地校验通过后真正发起 `ClaimPairing`（不得静默，也不得发错的命令）。
    pub(super) fn pairing_submit(&mut self, ctx: &ActionContext<'_>) -> Vec<Effect> {
        if self.pairing.claim_pending {
            self.toasts.push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(
                    crate::i18n::wave_e2_text::PAIRING_CLAIM_PENDING,
                ),
                Some(crate::i18n::LocalizedSource::from_localized(
                    crate::i18n::wave_e2_text::PAIRING_CLAIM_PENDING_HINT,
                )),
                ctx.now_ms,
            );
            return Vec::new();
        }
        let transport = self.pairing.mode;
        match self.pairing.claim_request() {
            Ok(request) => {
                if !ctx.connected {
                    self.pairing.claim_settled_with_source(
                        Err(copy::PAIRING_OFFLINE_HINT.to_owned()),
                        Some(crate::i18n::LocalizedSource::from_localized(
                            copy::PAIRING_OFFLINE_HINT,
                        )),
                    );
                    self.toasts.push_ui(
                        ToastLevel::Danger,
                        crate::i18n::LocalizedSource::from_localized(copy::PAIRING_OFFLINE),
                        Some(crate::i18n::LocalizedSource::from_localized(
                            copy::PAIRING_OFFLINE_HINT,
                        )),
                        ctx.now_ms,
                    );
                    return Vec::new();
                }
                let credential_kind = match &request.credential {
                    soxu_protocol::PairingCredentialInput::OfferToken(_) => {
                        crate::ui::requests::ClaimCredentialKind::OfferToken
                    }
                    soxu_protocol::PairingCredentialInput::SixDigitCode(_) => {
                        crate::ui::requests::ClaimCredentialKind::SixDigitCode
                    }
                };
                self.toasts.push_ui(
                    ToastLevel::Info,
                    crate::i18n::LocalizedSource::from_localized(copy::PAIRING_REQUEST_SENT),
                    Some(copy::pairing_wait_source(transport)),
                    ctx.now_ms,
                );
                vec![Effect::DaemonWithContext {
                    kind: PendingRequestKind::ClaimPairing,
                    command: RpcCommand::ClaimPairing(request),
                    context: RequestContext::ClaimPairing {
                        transport,
                        credential_kind,
                    },
                }]
            }
            Err(error) => {
                let message = error.message();
                self.toasts.push_ui(
                    ToastLevel::Danger,
                    crate::i18n::LocalizedSource::from_localized(copy::PAIRING_INVALID),
                    Some(crate::i18n::LocalizedSource::from_localized(message)),
                    ctx.now_ms,
                );
                Vec::new()
            }
        }
    }

    pub(super) fn warn_locked(&mut self, what: crate::i18n::LocalizedStr, now_ms: u64) {
        self.toasts.push_ui(
            ToastLevel::Warning,
            copy::modal_unavailable_source(what),
            Some(crate::i18n::LocalizedSource::from_localized(
                copy::MODAL_UNAVAILABLE_HINT,
            )),
            now_ms,
        );
    }

    pub(super) fn open_modal(&mut self, kind: ModalKind, ctx: &ActionContext<'_>) -> Vec<Effect> {
        match self.overlay.open_modal(kind, FocusReturn::WorkspaceRow) {
            OverlayOpen::Opened => {
                // #359 E2：提交/回退已接真实预演与票据，不再发占位警告。
                Vec::new()
            }
            OverlayOpen::AlreadyOpen => Vec::new(),
            OverlayOpen::RejectedModalLock => {
                self.warn_locked(kind.label(), ctx.now_ms);
                Vec::new()
            }
        }
    }

    /// 执行命令面板返回的语义动作。
    pub(super) fn run_search_action(
        &mut self,
        action: SearchAction,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        match action {
            SearchAction::OpenSession { session_id } => self.activate_session(&session_id, ctx),
            SearchAction::OpenFile { path } => {
                self.inspector.visible = true;
                self.toasts.push_ui(
                    ToastLevel::Info,
                    copy::file_revealed_source(path),
                    Some(crate::i18n::LocalizedSource::from_localized(
                        copy::FILE_REVEALED_HINT,
                    )),
                    ctx.now_ms,
                );
                Vec::new()
            }
            SearchAction::InsertSymbol { name, path } => {
                self.toasts.push_ui(
                    ToastLevel::Warning,
                    copy::symbol_missing_source(name),
                    Some(copy::symbol_missing_hint_source(path)),
                    ctx.now_ms,
                );
                Vec::new()
            }
            SearchAction::RunCommand { command } => match command.as_str() {
                "sug.schedules" => vec![Effect::OpenSchedules],
                "sug.pair-mobile" => {
                    self.overlay
                        .open_modal(ModalKind::Pairing, FocusReturn::SearchTrigger);
                    Vec::new()
                }
                "cmd.settings" => {
                    self.overlay.open_settings(FocusReturn::SearchTrigger);
                    Vec::new()
                }
                "cmd.toggle-theme" => self.dispatch_preferences(WorkbenchAction::CycleTheme, ctx),
                other => {
                    self.toasts.push_ui(
                        ToastLevel::Warning,
                        copy::command_unavailable_source(other),
                        Some(crate::i18n::LocalizedSource::from_localized(
                            copy::COMMAND_UNAVAILABLE_HINT,
                        )),
                        ctx.now_ms,
                    );
                    Vec::new()
                }
            },
        }
    }

    /// 打开搜索面板时构建目录（命令与推荐动作来自 `SearchCatalog::seeded`，
    /// 会话项由壳层按快照追加）。
    pub fn open_search_with(&mut self, ctx: &ActionContext<'_>) -> Vec<Effect> {
        self.dispatch(WorkbenchAction::OpenSearch, ctx)
    }

    /// 命令面板分区顺序（渲染用，来自搜索模型）。
    pub fn palette_sections(&self) -> [SearchSection; crate::search::SECTION_COUNT] {
        SearchSection::ALL
    }
}

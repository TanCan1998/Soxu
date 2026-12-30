//! 工作区注册与会话生命周期。

use super::*;
use crate::i18n::text::state as copy;

impl WorkbenchState {
    pub(super) fn dispatch_workspace(
        &mut self,
        action: WorkbenchAction,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        match action {
            WorkbenchAction::ToggleInbox => {
                self.inbox_open = !self.inbox_open;
                Vec::new()
            }
            WorkbenchAction::ToggleImportHistory => {
                self.import_history_open = !self.import_history_open;
                Vec::new()
            }
            WorkbenchAction::SetWorkspaceArchived {
                workspace_id,
                archived,
            } => self.set_archived(
                soxu_protocol::SessionTarget::Workspace {
                    workspace_id: workspace_id.clone(),
                },
                archived,
                ctx,
            ),
            WorkbenchAction::SetSessionArchived {
                session_id,
                archived,
            } => {
                let target = ctx.snapshot.and_then(|snapshot| {
                    snapshot
                        .sessions
                        .iter()
                        .find(|session| session.session_id == session_id || matches!(&session.target, soxu_protocol::SessionTarget::QuickChat { chat_id } if chat_id == &session_id))
                        .map(|session| session.target.clone())
                });
                match target {
                    Some(target) => self.set_archived(target, archived, ctx),
                    None => {
                        self.toasts.push_ui(
                            ToastLevel::Warning,
                            crate::i18n::LocalizedSource::from_localized(
                                crate::i18n::text::SESSION_MISSING,
                            ),
                            Some(crate::i18n::LocalizedSource::from_localized(
                                crate::i18n::text::SESSION_MISSING_HINT,
                            )),
                            ctx.now_ms,
                        );
                        Vec::new()
                    }
                }
            }
            WorkbenchAction::SetArchived { target, archived } => {
                self.set_archived(target, archived, ctx)
            }
            WorkbenchAction::ForgetWorkspace(workspace_id) => {
                let workspace = ctx.snapshot.and_then(|snapshot| {
                    snapshot
                        .workspaces
                        .iter()
                        .find(|workspace| workspace.workspace_id == workspace_id)
                });
                if let Some(reason) =
                    forget_workspace_reason(ctx.connected, ctx.capabilities, workspace)
                {
                    self.toasts.push_ui(
                        ToastLevel::Danger,
                        crate::i18n::LocalizedSource::new(
                            crate::i18n::MsgKey::WorkspaceForgetAction.as_str(),
                        ),
                        Some(crate::i18n::LocalizedSource::new(reason.as_str())),
                        ctx.now_ms,
                    );
                    return Vec::new();
                }
                if !self.allow_forget_workspace(&workspace_id, ctx) {
                    return Vec::new();
                }
                vec![Effect::DaemonWithContext {
                    kind: PendingRequestKind::ForgetWorkspace,
                    command: RpcCommand::ForgetWorkspace {
                        workspace_id: workspace_id.clone(),
                    },
                    context: RequestContext::ForgetWorkspace {
                        workspace_id: workspace_id.clone(),
                    },
                }]
            }
            WorkbenchAction::DetachSubagent(subagent_id) => {
                if !ctx.connected {
                    self.toasts.push_ui(
                        ToastLevel::Danger,
                        crate::i18n::LocalizedSource::from_localized(
                            crate::i18n::text::DETACH_OFFLINE,
                        ),
                        Some(crate::i18n::LocalizedSource::from_localized(
                            crate::i18n::text::OFFLINE_HINT,
                        )),
                        ctx.now_ms,
                    );
                    return Vec::new();
                }
                vec![Effect::DaemonWithContext {
                    kind: PendingRequestKind::DetachSubagent,
                    command: RpcCommand::DetachSubagent {
                        subagent_id: subagent_id.clone(),
                    },
                    context: RequestContext::DetachSubagent {
                        subagent_id: subagent_id.clone(),
                    },
                }]
            }
            WorkbenchAction::CreateQuickChat => self.create_quick_chat(ctx),
            WorkbenchAction::OpenWorkspace => self.open_workspace(ctx),
            WorkbenchAction::RevealWorkspace {
                project_id,
                workspace_id,
            } => {
                self.expanded.insert(format!("project:{project_id}"));
                // 选中即权威目标：右栏旧数据与在途请求必须同时失效（阻断 5）。
                self.select_workspace(workspace_id)
            }
            _ => unreachable!("action routed to the wrong domain"),
        }
    }

    /// 激活会话；若它属于另一个工作区，选中与右栏绑定**同步切过去**。
    ///
    /// 阻断 4：旧实现只切页签、不动 `active_workspace`，于是跨工作区切会话后右栏仍按
    /// 旧选中取数（Files/Scripts 读旧数据，Diff 落到「没有可用会话」空态）。
    /// 现在会话激活与「选中 → rebind」走同一个权威写入口 [`Self::select_workspace`]。
    pub(super) fn activate_session(
        &mut self,
        session_id: &str,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        let session = ctx.snapshot.and_then(|snapshot| {
            snapshot
                .sessions
                .iter()
                .find(|session| !session.archived && (session.session_id == session_id || matches!(&session.target, soxu_protocol::SessionTarget::QuickChat { chat_id } if chat_id == session_id)))
        });
        let workspace_id = session.and_then(|session| match &session.target {
            soxu_protocol::SessionTarget::Workspace { workspace_id } => Some(workspace_id.clone()),
            soxu_protocol::SessionTarget::QuickChat { .. } => None,
        });
        let mut effects = Vec::new();
        if let Some(workspace_id) = workspace_id
            && self.active_workspace.as_deref() != Some(workspace_id.as_str())
        {
            effects.extend(self.select_workspace(workspace_id));
        }
        if self.tabs.activate(session_id) {
            return effects;
        }
        if let Some(session) = session {
            self.tabs
                .open(crate::ui::tabs::SessionTab::from_summary(session));
            return effects;
        }
        // 会话还不在快照里（例如左栏尚未同步快照）：给出可执行反馈。
        self.toasts.push_ui(
            ToastLevel::Warning,
            copy::session_unopened_source(session_id),
            Some(crate::i18n::LocalizedSource::from_localized(
                copy::SESSION_UNOPENED_HINT,
            )),
            0,
        );
        effects
    }

    /// 归档/恢复的准入与请求构造（工作区与会话共用）。
    pub(super) fn set_archived(
        &mut self,
        target: soxu_protocol::SessionTarget,
        archived: bool,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        if !ctx.connected {
            self.toasts.push_ui(
                ToastLevel::Danger,
                crate::i18n::LocalizedSource::from_localized(crate::i18n::text::ARCHIVE_OFFLINE),
                Some(crate::i18n::LocalizedSource::from_localized(
                    crate::i18n::text::OFFLINE_HINT,
                )),
                ctx.now_ms,
            );
            return Vec::new();
        }
        vec![Effect::DaemonWithContext {
            kind: PendingRequestKind::Archive,
            command: RpcCommand::ArchiveTarget {
                target: target.clone(),
                archived,
            },
            context: RequestContext::Archive { target, archived },
        }]
    }

    pub(super) fn create_quick_chat(&mut self, ctx: &ActionContext<'_>) -> Vec<Effect> {
        if !ctx.connected {
            self.toasts.push_ui(
                ToastLevel::Danger,
                crate::i18n::LocalizedSource::from_localized(copy::QUICK_CHAT_OFFLINE),
                Some(crate::i18n::LocalizedSource::from_localized(
                    copy::WORKSPACE_OFFLINE_HINT,
                )),
                ctx.now_ms,
            );
            return Vec::new();
        }
        vec![Effect::Daemon {
            kind: PendingRequestKind::CreateQuickChat,
            command: crate::ui::commands::create_quick_chat(),
        }]
    }

    /// 打开工作区入口：连接态 + 能力位前置校验后请求壳层弹出目录选择器。
    ///
    /// 能力门控在**菜单入口**就生效：旧版守护进程不发 `capabilities`（`None`）时
    /// 不得弹出选择器，也不得发出 `OpenWorkspace` 请求——否则用户选完目录只会拿到
    /// `Unsupported` 错误，属于「静默失败」。
    pub(super) fn open_workspace(&mut self, ctx: &ActionContext<'_>) -> Vec<Effect> {
        if !ctx.connected {
            self.toasts.push_ui(
                ToastLevel::Danger,
                crate::i18n::LocalizedSource::from_localized(copy::OPEN_WORKSPACE_OFFLINE),
                Some(crate::i18n::LocalizedSource::from_localized(
                    copy::WORKSPACE_OFFLINE_HINT,
                )),
                ctx.now_ms,
            );
            return Vec::new();
        }
        if !workspace_registry_available(ctx) {
            self.toasts.push_ui(
                ToastLevel::Danger,
                crate::i18n::LocalizedSource::from_localized(copy::WORKSPACE_REGISTRY_DISABLED),
                Some(crate::i18n::LocalizedSource::from_localized(
                    copy::WORKSPACE_REGISTRY_HINT,
                )),
                ctx.now_ms,
            );
            return Vec::new();
        }
        vec![Effect::PickWorkspaceDirectory]
    }

    /// 对账：选中的工作区已不在快照里时，清选中并让右栏失效。
    ///
    /// `ForgetWorkspace` 只删注册行、不级联会话，因此工作区行消失后仍可能有旧会话；
    /// 若不在此对账，选中会悬空指向一个不存在的行，Files/Scripts 读旧数据、
    /// Diff 卡在「没有可用会话」空态。返回 `true` 表示发生了对账。
    pub fn reconcile_workspaces(&mut self, known: &[String]) -> bool {
        let Some(selected) = self.active_workspace.clone() else {
            return false;
        };
        if known.iter().any(|workspace_id| workspace_id == &selected) {
            return false;
        }
        self.active_workspace = None;
        self.right_panel.rebind_workspace(None);
        true
    }

    /// 选中工作区：**工作区级请求的权威目标**。
    ///
    /// 切换选中时只做两件事：改写权威目标 + 让右栏旧数据与在途令牌失效，
    /// 然后按当前页签重新取数。旧数据不得跟随新选中显示，迟到响应也会因令牌失效被丢弃。
    pub(super) fn select_workspace(&mut self, workspace_id: String) -> Vec<Effect> {
        self.active_workspace = Some(workspace_id.clone());
        if self.right_panel.rebind_workspace(Some(&workspace_id)) {
            return self.ensure_active_tab_loaded();
        }
        Vec::new()
    }
}

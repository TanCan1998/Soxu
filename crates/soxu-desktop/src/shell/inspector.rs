//! 右栏数据面请求与失败回填。

pub(super) mod checkpoints;

use super::*;
use crate::i18n::text::shell as copy;

impl WorkbenchShell {
    /// 当前活动工作区会话 `(workspace_id, session_id)`。
    ///
    /// 会话 → 工作区的唯一映射是 `SessionTarget::Workspace`：协议要求
    /// `GetWorkspaceDiff` 同时带 `workspace_id` 与 `session_id`，缺一个就如实降级，
    /// 不猜、不伪造一个不存在的会话身份。
    pub(super) fn active_workspace_session(&self) -> Option<(String, String)> {
        let snapshot = self.daemon.projection.snapshot()?;
        let tab_id = self.state.tabs.active_id()?.to_owned();
        let session_id = self.chat_sessions.get(&tab_id).cloned().unwrap_or(tab_id);
        let session = snapshot
            .sessions
            .iter()
            .find(|session| session.session_id == session_id)?;
        session_workspace_pair(
            &session.target,
            &session.session_id,
            self.state.active_workspace.as_deref(),
        )
    }

    /// 本帧布局计划（仅供 reducer 上下文与渲染共用同一判定）。
    pub(super) fn current_plan(&self) -> crate::layout::LayoutPlan {
        let viewport = self.last_viewport;
        WorkbenchGeometry::for_logical_size(viewport.0, viewport.1).plan
    }

    /// 当前权威工作区的请求作用域：`(workspace_id, 会话 id)`。
    ///
    /// 会话 id 只有在「当前页签会话属于该工作区」时才非空；否则返回**空串**，
    /// 由 #332 契约按工作区维度解析（空串只对 `Uncommitted` / `BaseRef` 合法）。
    pub(super) fn active_workspace_scope(&self) -> Option<(String, String)> {
        let workspace_id = self.active_workspace_id()?;
        let session_id = self
            .active_workspace_session()
            .map(|(_, session_id)| session_id)
            .unwrap_or_default();
        Some((workspace_id, session_id))
    }

    /// 当前工作区 ID（文件清单只需要工作区，不需要会话）。
    pub(super) fn active_workspace_id(&self) -> Option<String> {
        // 工作区级请求（文件清单 / 脚本 / 终端）只看选中，不靠会话推断：
        // `RevealWorkspace` 之后即使该工作区还没有会话，选中也必须就是权威目标。
        self.state.active_workspace.clone().or_else(|| {
            self.active_workspace_session()
                .map(|(workspace_id, _)| workspace_id)
        })
    }

    /// 发起 Diff 清单请求；无工作区会话时降级为可执行空态。
    ///
    /// 两道前置门控：能力位（`workspace_diff`）+ 契约（当前协议要求 `workspace_id +
    /// session_id` 同时存在）。无会话工作区的普通 Diff 由独立契约 PR 提供，
    /// 这里不自行降级成其他接口，只给出如实的可执行空态。
    pub(super) fn request_diff_list(&mut self, cx: &mut Context<Self>) {
        let base = self.state.right_panel.diff.base.clone();
        if !self.daemon.status.supports(DaemonFeature::WorkspaceDiff) {
            self.state.right_panel.diff.begin_list(None);
            self.state.right_panel.diff.fail_list(
                &base,
                None,
                crate::right_panel::DiffLoadState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::DIFF_UNAVAILABLE,
                        copy::DIFF_UNAVAILABLE_LEGACY_HINT,
                    ),
                ),
            );
            cx.notify();
            return;
        }
        let Some((workspace_id, session_id)) = self.active_workspace_scope() else {
            self.state.right_panel.diff.begin_list(None);
            self.state.right_panel.diff.fail_list(
                &base,
                None,
                crate::right_panel::DiffLoadState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::NO_WORKSPACE,
                        copy::DIFF_WORKSPACE_REQUIRED,
                    ),
                ),
            );
            cx.notify();
            return;
        };
        // 契约（#332）：空会话只适用于不依赖会话作用域的基准；Checkpoint 仍需会话。
        if session_id.is_empty() && matches!(base, crate::right_panel::DiffBase::Checkpoint(_)) {
            self.state.right_panel.diff.begin_list(None);
            self.state.right_panel.diff.fail_list(
                &base,
                None,
                crate::right_panel::DiffLoadState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::CHECKPOINT_SESSION_REQUIRED,
                        copy::DIFF_CHECKPOINT_HINT,
                    ),
                ),
            );
            cx.notify();
            return;
        }
        let command =
            crate::daemon::inspector::workspace_diff_command(&workspace_id, &session_id, &base);
        let generation = self.overlay_host.read(cx).connection_generation();
        let context = RequestContext::DiffList {
            workspace_id,
            session_id,
            base: base.clone(),
            generation,
        };
        self.state.right_panel.diff.begin_list(None);
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::WorkspaceDiff, command, context, cx)
        {
            self.state
                .right_panel
                .diff
                .begin_list(Some(crate::right_panel::DiffListToken { request_id, base }));
        }
        cx.notify();
    }

    /// 发起当前选中文件的补丁请求。
    pub(super) fn request_diff_review(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self
            .state
            .right_panel
            .diff
            .selected_path()
            .map(str::to_owned)
        else {
            return;
        };
        let base = self.state.right_panel.diff.base.clone();
        if !self.daemon.status.supports(DaemonFeature::WorkspaceDiff) {
            self.state.right_panel.diff.fail_review_unbound(
                &base,
                &path,
                crate::right_panel::PatchState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::DIFF_UNAVAILABLE,
                        copy::DIFF_UNAVAILABLE_HINT,
                    ),
                ),
            );
            cx.notify();
            return;
        }
        let Some((workspace_id, session_id)) = self.active_workspace_scope() else {
            self.state.right_panel.diff.fail_review_unbound(
                &base,
                &path,
                crate::right_panel::PatchState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::NO_WORKSPACE,
                        copy::SELECT_WORKSPACE,
                    ),
                ),
            );
            cx.notify();
            return;
        };
        if session_id.is_empty() && matches!(base, crate::right_panel::DiffBase::Checkpoint(_)) {
            self.state.right_panel.diff.fail_review_unbound(
                &base,
                &path,
                crate::right_panel::PatchState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::CHECKPOINT_SESSION_REQUIRED,
                        copy::PATCH_CHECKPOINT_HINT,
                    ),
                ),
            );
            cx.notify();
            return;
        }
        let command =
            crate::daemon::inspector::diff_review_command(&workspace_id, &session_id, &base, &path);
        let generation = self.overlay_host.read(cx).connection_generation();
        let context = RequestContext::DiffReview {
            workspace_id,
            session_id,
            base: base.clone(),
            path: path.clone(),
            generation,
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::DiffReview, command, context, cx)
        {
            self.state
                .right_panel
                .diff
                .begin_review(crate::right_panel::DiffReviewToken {
                    request_id,
                    base,
                    path,
                });
        }
        cx.notify();
    }

    /// 按目录前缀发起文件清单请求（`""` 为根）。
    pub(super) fn request_directory(&mut self, prefix: String, cx: &mut Context<Self>) {
        if !self
            .daemon
            .status
            .supports(DaemonFeature::WorkspaceFileTree)
        {
            self.state.right_panel.files.set_state(
                &prefix,
                crate::right_panel::ListingState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::FILE_TREE_UNAVAILABLE,
                        copy::FILE_TREE_UNAVAILABLE_HINT,
                    ),
                ),
            );
            cx.notify();
            return;
        }
        let Some(workspace_id) = self.active_workspace_id() else {
            self.state.right_panel.files.set_state(
                &prefix,
                crate::right_panel::ListingState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::NO_WORKSPACE,
                        copy::FILE_TREE_WORKSPACE_REQUIRED,
                    ),
                ),
            );
            cx.notify();
            return;
        };
        let command = crate::daemon::inspector::workspace_files_command(&workspace_id, &prefix);
        let context = RequestContext::DirectoryListing {
            workspace_id,
            prefix: prefix.clone(),
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::WorkspaceFiles, command, context, cx)
        {
            self.state.right_panel.files.begin(&prefix, request_id);
        }
        cx.notify();
    }

    /// 发送一条右栏只读请求：成功时把 `request_id` 登记进在途表（供陈旧响应比对）。
    /// 弹出工作区目录选择器并提交 `open_workspace`（#322）。
    ///
    /// 选择器与输入舱 `+` → 「选择目录」完全同源（`cx.prompt_for_paths` 的原生
    /// 目录对话框），不引入第二套选择器。成功后只走 `ActivateWorkspace` 选中，
    /// 再用既有快照刷新通道收敛左栏，不重建工作台状态。
    pub(super) fn prompt_workspace_directory(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from(copy::PICK_WORKSPACE_DIRECTORY)),
        });
        cx.spawn_in(window, async move |this, window| {
            let result = receiver.await;
            let _ = this.update_in(window, |this, window, cx| {
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            let path_text = path.to_string_lossy().into_owned();
                            this.send_request_with_context(
                                PendingRequestKind::OpenWorkspace,
                                RpcCommand::OpenWorkspace {
                                    path: path_text.clone(),
                                    label: None,
                                },
                                Some(RequestContext::OpenWorkspace { path: path_text }),
                                cx,
                            );
                        }
                    }
                    // 用户取消：不产生请求、不打扰。
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        this.push_error_toast_ui(
                            PendingRequestKind::OpenWorkspace.failure_title(),
                            copy::workspace_picker_failed_source(error),
                            crate::i18n::LocalizedSource::from_localized(
                                copy::WORKSPACE_PICKER_HINT,
                            ),
                            cx,
                        );
                    }
                    Err(error) => {
                        this.push_error_toast_ui(
                            PendingRequestKind::OpenWorkspace.failure_title(),
                            copy::workspace_picker_lost_source(error),
                            crate::i18n::LocalizedSource::from_localized(
                                copy::WORKSPACE_PICKER_RETRY,
                            ),
                            cx,
                        );
                    }
                }
                let _ = window;
            });
        })
        .detach();
    }

    pub(super) fn send_inspector_request(
        &mut self,
        kind: PendingRequestKind,
        command: RpcCommand,
        context: RequestContext,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let Some(connection) = &self.connection else {
            let text = crate::i18n::LocalizedErrorText::from_strs(
                copy::DAEMON_THREAD_MISSING,
                copy::DAEMON_THREAD_HINT,
            );
            let error = soxu_protocol::ActionableError::new(
                soxu_protocol::ErrorCode::InternalError,
                text.summary.clone(),
                crate::i18n::LocalizedSource::from_localized(
                    crate::i18n::wave_f1_text::daemon::NOT_APPLIED,
                )
                .render(),
                text.remediation.clone(),
            );
            self.apply_inspector_failure_with_source(&context, None, &error, Some(&text), cx);
            return None;
        };
        match connection.request(command) {
            Ok(request_id) => {
                self.requests
                    .begin_with_context(request_id.clone(), kind, Some(context));
                Some(request_id)
            }
            Err(error) => {
                let text = crate::i18n::LocalizedErrorText::new(
                    error.summary_source(),
                    error.remediation_source(),
                );
                let actionable = error.actionable();
                self.apply_inspector_failure_with_source(
                    &context,
                    None,
                    &actionable,
                    Some(&text),
                    cx,
                );
                None
            }
        }
    }

    /// 右栏响应的权威校验：上下文里的工作区若已不是当前选中，判为陈旧并丢弃。
    ///
    /// 请求令牌只能挡住「同一工作区内的旧请求」；用户刚切换选中、新请求尚未发出时，
    /// 旧工作区的响应仍可能先到，因此必须再按**权威目标**兜一层，迟到响应不得覆盖新选择。
    pub(super) fn context_is_stale(&self, context: &RequestContext, cx: &gpui::App) -> bool {
        if request_is_stale(context, self.active_workspace_id().as_deref()) {
            return true;
        }
        let generation = self.overlay_host.read(cx).connection_generation();
        match context {
            RequestContext::GitOperationStatus { query, .. } => {
                self.active_workspace_id().as_ref() != Some(&query.workspace_id)
                    || (query.session_id.is_some()
                        && self
                            .active_workspace_session()
                            .as_ref()
                            .map(|(_, session)| session)
                            != query.session_id.as_ref())
                    || !self.overlay_host.read(cx).current_git_status(Some(context))
            }
            RequestContext::DiffList {
                generation: request_generation,
                ..
            }
            | RequestContext::DiffReview {
                generation: request_generation,
                ..
            }
            | RequestContext::CheckpointList {
                generation: request_generation,
                ..
            }
            | RequestContext::CheckpointCompare {
                generation: request_generation,
                ..
            } => *request_generation != generation,
            _ => false,
        }
    }

    /// 把右栏请求失败写回视图状态（能力缺失 → 可执行降级，其余 → 失败）。
    #[allow(dead_code)]
    pub(super) fn apply_inspector_failure(
        &mut self,
        context: &RequestContext,
        request_id: Option<&str>,
        error: &soxu_protocol::ActionableError,
        cx: &mut Context<Self>,
    ) {
        self.apply_inspector_failure_with_source(context, request_id, error, None, cx);
    }

    /// 把右栏请求失败写回视图状态；`source=Some` 表示 UI 生成错误（随语言重渲染），
    /// `None` 表示外部 Daemon/协议原始错误（逐字保留）。
    pub(super) fn apply_inspector_failure_with_source(
        &mut self,
        context: &RequestContext,
        request_id: Option<&str>,
        error: &soxu_protocol::ActionableError,
        source: Option<&crate::i18n::LocalizedErrorText>,
        cx: &mut Context<Self>,
    ) {
        use crate::daemon::inspector;
        if self.context_is_stale(context, cx) {
            cx.notify();
            return;
        }
        match context {
            RequestContext::DiffList { base, .. } => {
                let state = match source {
                    Some(text) => crate::right_panel::DiffLoadState::Localized(text.clone()),
                    None => inspector::diff_load_state(error),
                };
                self.state
                    .right_panel
                    .diff
                    .fail_list(base, request_id, state);
            }
            RequestContext::DiffReview { base, path, .. } => {
                let state = match source {
                    Some(text) => crate::right_panel::PatchState::Localized(text.clone()),
                    None => inspector::patch_state(error),
                };
                match request_id {
                    Some(id) => {
                        let token = crate::right_panel::DiffReviewToken {
                            request_id: id.to_owned(),
                            base: base.clone(),
                            path: path.clone(),
                        };
                        self.state.right_panel.diff.fail_review(&token, state);
                    }
                    None => {
                        self.state
                            .right_panel
                            .diff
                            .fail_review_unbound(base, path, state);
                    }
                }
            }
            RequestContext::DirectoryListing { prefix, .. } => {
                let state = match source {
                    Some(text) => crate::right_panel::ListingState::Localized(text.clone()),
                    None => inspector::listing_state(error),
                };
                match request_id {
                    Some(id) => {
                        self.state.right_panel.files.settle(id, state);
                    }
                    None => {
                        self.state.right_panel.files.set_state(prefix, state);
                    }
                }
            }
            RequestContext::CheckpointList { .. } => {
                use crate::right_panel::CheckpointListState;
                if self.checkpoint_failure_is_stale(context, request_id) {
                    cx.notify();
                    return;
                }
                let state = if let Some(text) = source {
                    CheckpointListState::Localized(text.clone())
                } else if inspector::capability_missing(error) {
                    CheckpointListState::Unavailable {
                        summary: error.summary_zh.clone(),
                        remediation: error.remediation_zh.clone(),
                    }
                } else {
                    CheckpointListState::Failed {
                        summary: error.summary_zh.clone(),
                        remediation: error.remediation_zh.clone(),
                    }
                };
                let scope = self.state.right_panel.diff.checkpoint_scope.clone();
                self.state
                    .right_panel
                    .diff
                    .fail_checkpoints(request_id, scope.as_ref(), state);
            }
            RequestContext::CheckpointCompare { .. } => {
                if !self.checkpoint_compare_is_current(context, request_id) {
                    cx.notify();
                    return;
                }
                match source {
                    Some(text) => self
                        .state
                        .right_panel
                        .diff
                        .fail_compare_source(text.summary_source.clone()),
                    None => self
                        .state
                        .right_panel
                        .diff
                        .fail_compare(error.summary_zh.clone()),
                }
            }
            RequestContext::ScriptList { .. } => {
                let state = match source {
                    Some(text) => crate::right_panel::ScriptsLoadState::Localized(text.clone()),
                    None => inspector::scripts_state_from_error(error),
                };
                self.state.right_panel.scripts.fail_list(request_id, state);
            }
            RequestContext::ScriptAction { script_id } => {
                // 乐观态收敛为失败终态，并给出可执行 Toast（脚本动作必须可见）。
                match source {
                    Some(text) => {
                        self.state
                            .right_panel
                            .scripts
                            .mark_failed_source(script_id, text.summary_source.clone());
                        self.push_error_toast_ui(
                            copy::SCRIPT_ACTION_FAILED,
                            text.summary_source.clone(),
                            text.remediation_source.clone(),
                            cx,
                        );
                    }
                    None => {
                        self.state
                            .right_panel
                            .scripts
                            .mark_failed(script_id, error.summary_zh.clone());
                        self.push_error_toast_external(
                            copy::SCRIPT_ACTION_FAILED,
                            &error.summary_zh,
                            &error.remediation_zh,
                            cx,
                        );
                    }
                }
            }
            RequestContext::PtyOpen { session_id } | RequestContext::PtyWrite { session_id } => {
                let state = match source {
                    Some(text) => crate::right_panel::PtyState::Localized(text.clone()),
                    None => inspector::pty_state_from_error(error),
                };
                self.state.right_panel.terminal.fail(session_id, state);
            }
            RequestContext::PtyResize { session_id } => {
                // 尺寸同步是次要能力：失败**不**把终端打成 Failed，
                // 只清掉去抖并留一条软提示，输入与进程保持可用。
                self.state
                    .right_panel
                    .terminal
                    .fail_resize(session_id, request_id);
                let detail = match source {
                    Some(text) => copy::pty_resize_retry_ui_source(text.summary_source.clone()),
                    None => copy::pty_resize_retry_source(error.summary_zh.clone()),
                };
                self.toasts_push_ui(
                    ToastLevel::Info,
                    crate::i18n::LocalizedSource::from_localized(copy::PTY_RESIZE_FAILED),
                    Some(detail),
                    cx,
                );
            }
            RequestContext::ScriptInspect { .. } => match source {
                Some(text) => {
                    self.state
                        .right_panel
                        .scripts
                        .fail_inspected_source(request_id, text.clone());
                }
                None => {
                    self.state.right_panel.scripts.fail_inspected(
                        request_id,
                        error.summary_zh.clone(),
                        error.remediation_zh.clone(),
                    );
                }
            },
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn apply_inspector_unexpected_result(
        &mut self,
        context: &RequestContext,
        request_id: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let text = crate::i18n::LocalizedErrorText::new(
            crate::i18n::LocalizedSource::new("legacy.shell.unexpected_rpc_result"),
            crate::i18n::LocalizedSource::new("legacy.shell.unexpected_rpc_hint"),
        );
        let error = soxu_protocol::ActionableError::new(
            soxu_protocol::ErrorCode::InternalError,
            text.summary.clone(),
            crate::i18n::LocalizedSource::from_localized(
                crate::i18n::wave_f1_text::daemon::NOT_APPLIED,
            )
            .render(),
            text.remediation.clone(),
        );
        self.apply_inspector_failure_with_source(context, request_id, &error, Some(&text), cx);
    }
}

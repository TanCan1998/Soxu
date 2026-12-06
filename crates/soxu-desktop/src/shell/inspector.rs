//! 右栏数据面请求与失败回填。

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
                crate::right_panel::DiffLoadState::Unavailable {
                    summary: copy::DIFF_UNAVAILABLE.to_owned(),
                    remediation: copy::DIFF_UNAVAILABLE_LEGACY_HINT.to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let Some((workspace_id, session_id)) = self.active_workspace_scope() else {
            self.state.right_panel.diff.begin_list(None);
            self.state.right_panel.diff.fail_list(
                &base,
                crate::right_panel::DiffLoadState::Unavailable {
                    summary: copy::NO_WORKSPACE.to_owned(),
                    remediation: copy::DIFF_WORKSPACE_REQUIRED.to_owned(),
                },
            );
            cx.notify();
            return;
        };
        // 契约（#332）：空会话只适用于不依赖会话作用域的基准；Checkpoint 仍需会话。
        if session_id.is_empty() && matches!(base, crate::right_panel::DiffBase::Checkpoint(_)) {
            self.state.right_panel.diff.begin_list(None);
            self.state.right_panel.diff.fail_list(
                &base,
                crate::right_panel::DiffLoadState::Unavailable {
                    summary: copy::CHECKPOINT_SESSION_REQUIRED.to_owned(),
                    remediation: copy::DIFF_CHECKPOINT_HINT.to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let command =
            crate::daemon::inspector::workspace_diff_command(&workspace_id, &session_id, &base);
        let context = RequestContext::DiffList {
            workspace_id,
            session_id,
            base: base.clone(),
        };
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
                crate::right_panel::PatchState::Unavailable {
                    summary: copy::DIFF_UNAVAILABLE.to_owned(),
                    remediation: copy::DIFF_UNAVAILABLE_HINT.to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let Some((workspace_id, session_id)) = self.active_workspace_scope() else {
            self.state.right_panel.diff.fail_review_unbound(
                &base,
                &path,
                crate::right_panel::PatchState::Unavailable {
                    summary: copy::NO_WORKSPACE.to_owned(),
                    remediation: copy::SELECT_WORKSPACE.to_owned(),
                },
            );
            cx.notify();
            return;
        };
        if session_id.is_empty() && matches!(base, crate::right_panel::DiffBase::Checkpoint(_)) {
            self.state.right_panel.diff.fail_review_unbound(
                &base,
                &path,
                crate::right_panel::PatchState::Unavailable {
                    summary: copy::CHECKPOINT_SESSION_REQUIRED.to_owned(),
                    remediation: copy::PATCH_CHECKPOINT_HINT.to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let command =
            crate::daemon::inspector::diff_review_command(&workspace_id, &session_id, &base, &path);
        let context = RequestContext::DiffReview {
            workspace_id,
            session_id,
            base: base.clone(),
            path: path.clone(),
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
            let token = format!("capability:{prefix}");
            self.state.right_panel.files.begin(&prefix, token.clone());
            self.state.right_panel.files.settle(
                &token,
                crate::right_panel::ListingState::Unavailable {
                    summary: copy::FILE_TREE_UNAVAILABLE.to_owned(),
                    remediation: copy::FILE_TREE_UNAVAILABLE_HINT.to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let Some(workspace_id) = self.active_workspace_id() else {
            self.state.right_panel.files.settle(
                "",
                crate::right_panel::ListingState::Unavailable {
                    summary: copy::NO_WORKSPACE.to_owned(),
                    remediation: copy::FILE_TREE_WORKSPACE_REQUIRED.to_owned(),
                },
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
                        this.push_error_toast(
                            PendingRequestKind::OpenWorkspace.failure_title(),
                            copy::workspace_picker_failed(error),
                            copy::WORKSPACE_PICKER_HINT.to_owned(),
                            cx,
                        );
                    }
                    Err(error) => {
                        this.push_error_toast(
                            PendingRequestKind::OpenWorkspace.failure_title(),
                            copy::workspace_picker_lost(error),
                            copy::WORKSPACE_PICKER_RETRY.to_owned(),
                            cx,
                        );
                    }
                }
                let _ = window;
            });
        })
        .detach();
    }

    /// 检查点清单（`ListCheckpoints`）：Diff 页签需要基准候选时拉一次。
    ///
    /// 能力/工作区/会话三重门控都落到 Diff 状态机的可执行降级态，不伪造空清单。
    pub(super) fn request_checkpoints(&mut self, cx: &mut Context<Self>) {
        use crate::i18n::right_panel_text as cp;
        use crate::right_panel::CheckpointListState;
        let gate = if !self.daemon.status.supports(DaemonFeature::WorkspaceDiff) {
            Some((
                cp::CHECKPOINTS_UNAVAILABLE,
                cp::CHECKPOINTS_UNAVAILABLE_HINT,
            ))
        } else {
            match self.active_workspace_scope() {
                None => Some((
                    crate::i18n::text::shell::NO_WORKSPACE,
                    cp::CHECKPOINTS_WORKSPACE_REQUIRED,
                )),
                Some((_, session_id)) if session_id.is_empty() => Some((
                    crate::i18n::text::shell::CHECKPOINT_SESSION_REQUIRED,
                    crate::i18n::text::shell::DIFF_CHECKPOINT_HINT,
                )),
                Some(_) => None,
            }
        };
        if let Some((summary, remediation)) = gate {
            self.state.right_panel.diff.fail_checkpoints(
                None,
                None,
                CheckpointListState::Unavailable {
                    summary: summary.to_owned(),
                    remediation: remediation.to_owned(),
                },
            );
            cx.notify();
            return;
        }
        let Some((workspace_id, session_id)) = self.active_workspace_scope() else {
            return;
        };
        let command = RpcCommand::ListCheckpoints(soxu_protocol::ListCheckpointsRequest {
            workspace_id: workspace_id.clone(),
            session_id: session_id.clone(),
        });
        let scope = (workspace_id.clone(), session_id.clone());
        let context = RequestContext::CheckpointList {
            workspace_id,
            session_id,
        };
        self.state
            .right_panel
            .diff
            .begin_checkpoints(None, Some(&scope));
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::CheckpointsList, command, context, cx)
        {
            self.state
                .right_panel
                .diff
                .begin_checkpoints(Some(request_id), Some(&scope));
        }
        cx.notify();
    }

    /// 检查点对比概览（`CompareCheckpoints`）：两端都必须是已发布检查点。
    ///
    /// 只用于工具栏下方的一行概览，不覆盖工作树 Diff 清单（两种基准语义不同）。
    pub(super) fn request_checkpoint_compare(
        &mut self,
        from: String,
        to: String,
        cx: &mut Context<Self>,
    ) {
        use crate::i18n::right_panel_text as cp;
        let Some((workspace_id, session_id)) = self
            .active_workspace_scope()
            .filter(|(_, session_id)| !session_id.is_empty())
        else {
            let message = if self.active_workspace_id().is_some() {
                cp::CP_MISSING_SESSION
            } else {
                cp::CP_MISSING_WORKSPACE
            };
            self.state.right_panel.diff.fail_compare(message.to_owned());
            cx.notify();
            return;
        };
        self.state.right_panel.diff.compare_request = Some((from.clone(), to.clone()));
        use soxu_protocol::{CheckpointBaseline, CheckpointDiffCompareRequest, CheckpointId};
        let endpoint = |id: &str| CheckpointBaseline::Checkpoint {
            checkpoint_id: CheckpointId(id.to_owned()),
        };
        let command = RpcCommand::CompareCheckpoints(CheckpointDiffCompareRequest {
            workspace_id: workspace_id.clone(),
            session_id: session_id.clone(),
            from: endpoint(&from),
            to: endpoint(&to),
        });
        let context = RequestContext::CheckpointCompare {
            workspace_id,
            session_id,
            from: from.clone(),
            to: to.clone(),
        };
        self.state.right_panel.diff.compare = crate::right_panel::diff::CheckpointCompareState {
            loading: true,
            endpoints: Some((from.clone(), to.clone())),
            ..crate::right_panel::diff::CheckpointCompareState::default()
        };
        if let Some(request_id) = self.send_inspector_request(
            PendingRequestKind::CheckpointsCompare,
            command,
            context,
            cx,
        ) {
            self.state.right_panel.diff.compare.token = Some(request_id);
        }
        cx.notify();
    }

    pub(super) fn send_inspector_request(
        &mut self,
        kind: PendingRequestKind,
        command: RpcCommand,
        context: RequestContext,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let Some(connection) = &self.connection else {
            let error = crate::daemon::transport_error(
                copy::DAEMON_THREAD_MISSING,
                copy::DAEMON_THREAD_HINT,
            );
            self.apply_inspector_failure(&context, None, &error, cx);
            return None;
        };
        match connection.request(command) {
            Ok(request_id) => {
                self.requests
                    .begin_with_context(request_id.clone(), kind, Some(context));
                Some(request_id)
            }
            Err(error) => {
                let actionable = error.actionable();
                self.apply_inspector_failure(&context, None, &actionable, cx);
                None
            }
        }
    }

    /// 检查点清单响应是否已不属于当前作用域（换工作区、换会话或重新拉过清单）。
    fn checkpoint_failure_is_stale(
        &self,
        context: &RequestContext,
        request_id: Option<&str>,
    ) -> bool {
        let diff = &self.state.right_panel.diff;
        let session = self.active_workspace_session().map(|(_, session)| session);
        super::helpers::checkpoint_request_is_stale(
            context,
            self.active_workspace_id().as_deref(),
            session.as_deref(),
            diff.checkpoint_scope.as_ref(),
        ) || request_id.is_some_and(|id| diff.checkpoint_token.as_deref() != Some(id))
    }

    /// 右栏响应的权威校验：上下文里的工作区若已不是当前选中，判为陈旧并丢弃。
    ///
    /// 请求令牌只能挡住「同一工作区内的旧请求」；用户刚切换选中、新请求尚未发出时，
    /// 旧工作区的响应仍可能先到，因此必须再按**权威目标**兜一层，迟到响应不得覆盖新选择。
    pub(super) fn context_is_stale(&self, context: &RequestContext) -> bool {
        request_is_stale(context, self.active_workspace_id().as_deref())
    }

    /// 把右栏请求失败写回视图状态（能力缺失 → 可执行降级，其余 → 失败）。
    pub(super) fn apply_inspector_failure(
        &mut self,
        context: &RequestContext,
        request_id: Option<&str>,
        error: &soxu_protocol::ActionableError,
        cx: &mut Context<Self>,
    ) {
        use crate::daemon::inspector;
        if self.context_is_stale(context) {
            cx.notify();
            return;
        }
        match context {
            RequestContext::DiffList { base, .. } => {
                self.state
                    .right_panel
                    .diff
                    .fail_list(base, inspector::diff_load_state(error));
            }
            RequestContext::DiffReview { base, path, .. } => {
                let state = inspector::patch_state(error);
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
            RequestContext::DirectoryListing { .. } => {
                self.state
                    .right_panel
                    .files
                    .settle(request_id.unwrap_or(""), inspector::listing_state(error));
            }
            RequestContext::CheckpointList { .. } => {
                use crate::right_panel::CheckpointListState;
                if self.checkpoint_failure_is_stale(context, request_id) {
                    cx.notify();
                    return;
                }
                let detail = || (error.summary_zh.clone(), error.remediation_zh.clone());
                let state = if inspector::capability_missing(error) {
                    CheckpointListState::Unavailable {
                        summary: detail().0,
                        remediation: detail().1,
                    }
                } else {
                    CheckpointListState::Failed {
                        summary: detail().0,
                        remediation: detail().1,
                    }
                };
                let scope = self.state.right_panel.diff.checkpoint_scope.clone();
                self.state
                    .right_panel
                    .diff
                    .fail_checkpoints(request_id, scope.as_ref(), state);
            }
            RequestContext::CheckpointCompare { from, to, .. } => {
                if !self.state.right_panel.diff.compare_response_is_current(
                    request_id.unwrap_or_default(),
                    from,
                    to,
                ) {
                    cx.notify();
                    return;
                }
                self.state
                    .right_panel
                    .diff
                    .fail_compare(error.summary_zh.clone());
            }
            RequestContext::ScriptList { .. } => {
                self.state
                    .right_panel
                    .scripts
                    .fail_list(request_id, inspector::scripts_state_from_error(error));
            }
            RequestContext::ScriptAction { script_id } => {
                // 乐观态收敛为失败终态，并给出可执行 Toast（脚本动作必须可见）。
                self.state
                    .right_panel
                    .scripts
                    .mark_failed(script_id, error.summary_zh.clone());
                self.push_error_toast(
                    copy::SCRIPT_ACTION_FAILED,
                    error.summary_zh.clone(),
                    error.remediation_zh.clone(),
                    cx,
                );
            }
            RequestContext::PtyOpen { session_id } | RequestContext::PtyWrite { session_id } => {
                self.state
                    .right_panel
                    .terminal
                    .fail(session_id, inspector::pty_state_from_error(error));
            }
            RequestContext::PtyResize { session_id } => {
                // 尺寸同步是次要能力：失败**不**把终端打成 Failed，
                // 只清掉去抖并留一条软提示，输入与进程保持可用。
                self.state
                    .right_panel
                    .terminal
                    .fail_resize(session_id, request_id);
                self.toasts_push(
                    ToastLevel::Info,
                    copy::PTY_RESIZE_FAILED.to_owned(),
                    Some(copy::pty_resize_retry(&error.summary_zh)),
                    cx,
                );
            }
            RequestContext::ScriptInspect { .. } => {
                self.state.right_panel.scripts.fail_inspected(
                    request_id,
                    error.summary_zh.clone(),
                    error.remediation_zh.clone(),
                );
            }
            _ => {}
        }
        cx.notify();
    }
}

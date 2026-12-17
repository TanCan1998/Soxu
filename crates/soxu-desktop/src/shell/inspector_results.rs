//! 右栏结果应用与脚本动作。

use super::*;
use crate::i18n::text::shell as copy;

impl WorkbenchShell {
    /// 把右栏请求结果写回视图状态；陈旧结果一律丢弃且**不**回退当前选择。
    pub(super) fn apply_inspector_result(
        &mut self,
        context: &RequestContext,
        request_id: &str,
        result: &RpcResultData,
        cx: &mut Context<Self>,
    ) {
        use crate::daemon::inspector;
        if self.context_is_stale(context) {
            cx.notify();
            return;
        }
        match context {
            RequestContext::DiffList { base, .. } => {
                let RpcResultData::WorkspaceDiff(diff) = result else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                // 结果自报基准与请求基准不一致 → 串台/陈旧，直接丢弃。
                if !inspector::result_matches_base(diff, base) {
                    return;
                }
                let token = crate::right_panel::DiffListToken {
                    request_id: request_id.to_owned(),
                    base: base.clone(),
                };
                let files = inspector::diff_files(diff);
                let notice = inspector::list_notice(diff);
                if !self
                    .state
                    .right_panel
                    .diff
                    .apply_list(&token, files, notice)
                {
                    return;
                }
                if self.state.right_panel.diff.selected.is_some() {
                    self.request_diff_review(cx);
                }
            }
            RequestContext::DiffReview { base, path, .. } => {
                let RpcResultData::DiffReview(payload) = result else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                if !inspector::payload_matches_request(payload, base, path) {
                    return;
                }
                let token = crate::right_panel::DiffReviewToken {
                    request_id: request_id.to_owned(),
                    base: base.clone(),
                    path: path.clone(),
                };
                let view = inspector::review_view(payload);
                self.state.right_panel.diff.apply_review(&token, view);
            }
            RequestContext::DirectoryListing { .. } => {
                let RpcResultData::WorkspaceFileTree(tree) = result else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                self.state.right_panel.files.apply(request_id, tree);
            }
            RequestContext::CheckpointList {
                workspace_id,
                session_id,
            } => {
                if self.checkpoint_failure_is_stale(context, Some(request_id)) {
                    return;
                }
                let RpcResultData::CheckpointsListed(listed) = result else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                if &listed.workspace_id != workspace_id
                    || &listed.session_id != session_id
                    || listed.checkpoints.iter().any(|item| {
                        &item.workspace_id != workspace_id || &item.session_id != session_id
                    })
                {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                }
                let scope = (workspace_id.clone(), session_id.clone());
                let items: Vec<crate::right_panel::CheckpointCandidate> = listed
                    .checkpoints
                    .iter()
                    .map(|checkpoint| crate::right_panel::CheckpointCandidate {
                        id: checkpoint.checkpoint_id.0.clone(),
                        turn_index: checkpoint.turn_index,
                        changed_files: checkpoint.changed_files,
                        state: checkpoint.state,
                    })
                    .collect();
                self.state
                    .right_panel
                    .diff
                    .apply_checkpoints(request_id, &scope, items);
            }
            RequestContext::CheckpointCompare {
                workspace_id,
                session_id,
                from,
                to,
            } => {
                use super::inspector::checkpoints::checkpoint_endpoint;
                if !self.checkpoint_compare_is_current(context, Some(request_id)) {
                    return;
                }
                let RpcResultData::CheckpointsCompared(compared) = result else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                if &compared.workspace_id != workspace_id
                    || &compared.session_id != session_id
                    || compared.from.baseline != checkpoint_endpoint(from)
                    || compared.to.baseline != checkpoint_endpoint(to)
                {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                }
                let added: u32 = compared
                    .files
                    .iter()
                    .map(|file| file.added_lines.unwrap_or(0))
                    .sum();
                let deleted: u32 = compared
                    .files
                    .iter()
                    .map(|file| file.deleted_lines.unwrap_or(0))
                    .sum();
                let incomplete = compared.incomplete_reason.is_some();
                self.state.right_panel.diff.apply_compare(
                    compared.files.len(),
                    added,
                    deleted,
                    incomplete,
                );
            }
            RequestContext::ScriptList { .. } => {
                let RpcResultData::ManagedScript(soxu_protocol::ScriptCommandResult::Listed(
                    listing,
                )) = result
                else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                self.state
                    .right_panel
                    .scripts
                    .apply_listing(request_id, listing);
            }
            RequestContext::ScriptAction { .. } => {
                let snapshot = match result {
                    RpcResultData::ManagedScript(
                        soxu_protocol::ScriptCommandResult::Accepted(snapshot)
                        | soxu_protocol::ScriptCommandResult::Snapshot(snapshot),
                    ) => Some(snapshot),
                    _ => None,
                };
                let Some(snapshot) = snapshot else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                // 响应快照只是乐观态的第一次覆盖；后续以生命周期事件为准。
                self.state.right_panel.scripts.apply_run(snapshot);
            }
            RequestContext::PtyOpen { session_id } => {
                let RpcResultData::ControlledPty(soxu_protocol::PtyCommandResult::Opened(response)) =
                    result
                else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                self.state
                    .right_panel
                    .terminal
                    .apply_opened(session_id, &response.session);
            }
            RequestContext::PtyWrite { .. } => {
                // 写入/关闭的 ack 不需要回填：状态由事件与响应快照驱动。
            }
            RequestContext::PtyResize { session_id } => {
                if let RpcResultData::ControlledPty(soxu_protocol::PtyCommandResult::Resized(
                    response,
                )) = result
                {
                    // 只接受当前在途请求：旧尺寸的晚到响应不得覆盖新尺寸。
                    self.state.right_panel.terminal.apply_resized(
                        session_id,
                        request_id,
                        &response.session,
                    );
                }
            }
            RequestContext::ScriptInspect { .. } => {
                let RpcResultData::ManagedScript(soxu_protocol::ScriptCommandResult::Snapshot(
                    snapshot,
                )) = result
                else {
                    self.apply_inspector_failure(
                        context,
                        Some(request_id),
                        &unexpected_result_error(),
                        cx,
                    );
                    return;
                };
                self.state
                    .right_panel
                    .scripts
                    .apply_inspected(request_id, snapshot);
            }
            _ => {}
        }
        cx.notify();
    }

    /// 右栏数据的“首次进入即加载”触发器（渲染前调用，不阻塞）。
    ///
    /// 两条触发条件：
    /// 1. 从未加载过（`Idle` / 无根清单）；
    /// 2. 上次因「还没有工作区会话/工作区」而降级，但**现在有了** → 自动重试一次。
    ///    首屏快照可能晚于右栏渲染，不重试就会一直停在降级空态（真实缺陷，实机复现过）。
    pub(super) fn sidebar_is_docked(&self, plan: crate::layout::LayoutPlan) -> bool {
        rendered(plan.sidebar) && self.state.sidebar.visible
    }

    pub(super) fn inspector_is_docked(&self, plan: crate::layout::LayoutPlan) -> bool {
        rendered(plan.inspector)
            && self.state.inspector.visible
            && !self.state.overlay.right_drawer_open()
    }

    pub(super) fn inspector_is_visible(&self) -> bool {
        self.inspector_is_docked(self.current_plan()) || self.state.overlay.right_drawer_open()
    }

    pub(super) fn ensure_inspector_data(&mut self, cx: &mut Context<Self>) {
        let has_workspace_session = self.sync_checkpoint_scope();
        if !self.inspector_is_visible() {
            return;
        }
        let has_workspace = self.active_workspace_id().is_some();
        // 契约（#332）：Checkpoint 基准必须有会话，其余基准只看工作区。
        let diff_ready = if matches!(
            self.state.right_panel.diff.base,
            crate::right_panel::DiffBase::Checkpoint(_)
        ) {
            has_workspace_session
        } else {
            has_workspace
        };
        match self.state.right_panel.active {
            crate::right_panel::RightPanelTab::Diff
                if self.state.right_panel.diff.load == crate::right_panel::DiffLoadState::Idle
                    || (matches!(
                        self.state.right_panel.diff.load,
                        crate::right_panel::DiffLoadState::Unavailable { .. }
                            | crate::right_panel::DiffLoadState::Localized(_)
                    ) && diff_ready) =>
            {
                self.state.right_panel.diff.begin_list(None);
                self.request_diff_list(cx);
            }
            crate::right_panel::RightPanelTab::Diff
                if has_workspace_session
                    && self.state.right_panel.diff.checkpoint_load
                        == crate::right_panel::CheckpointListState::Idle =>
            {
                // 基准下拉需要候选：会话就绪且从未拉过时补一次（不阻塞渲染）。
                self.request_checkpoints(cx);
            }
            crate::right_panel::RightPanelTab::Files
                if self.state.right_panel.files.root().is_none()
                    || (self.state.right_panel.files.root().is_some_and(|root| {
                        matches!(
                            root.state,
                            crate::right_panel::ListingState::Unavailable { .. }
                                | crate::right_panel::ListingState::Localized(_)
                        )
                    }) && has_workspace) =>
            {
                self.request_directory(String::new(), cx);
            }
            crate::right_panel::RightPanelTab::Scripts
                if self.state.right_panel.scripts.load
                    == crate::right_panel::ScriptsLoadState::Idle
                    || (matches!(
                        self.state.right_panel.scripts.load,
                        crate::right_panel::ScriptsLoadState::Unavailable { .. }
                            | crate::right_panel::ScriptsLoadState::Localized(_)
                    ) && has_workspace) =>
            {
                self.state.right_panel.scripts.begin_list(None);
                self.request_scripts_list(cx);
            }
            crate::right_panel::RightPanelTab::Terminal
                if self.terminal_gate() == TerminalGate::Ready =>
            {
                if let Some((workspace_id, session_id)) = self.terminal_scope() {
                    // 工作区级终端不要求先发一轮对话。长度前缀隔离不同作用域；不进协议。
                    let key = format!("{}:{workspace_id}:{session_id}", workspace_id.len());
                    if self.state.right_panel.terminal.active_key() != Some(key.as_str()) {
                        self.pending_terminal_size = None;
                        self.state.right_panel.terminal.activate(&key);
                    }
                    if self
                        .state
                        .right_panel
                        .terminal
                        .active()
                        .is_some_and(|view| view.state == crate::right_panel::PtyState::Idle)
                    {
                        self.state.right_panel.terminal.begin_open(&key);
                        self.request_open_pty(cx);
                    }
                }
            }
            _ => {}
        }
    }

    /// 读取受管脚本清单。
    pub(super) fn request_scripts_list(&mut self, cx: &mut Context<Self>) {
        if !self.daemon.status.supports(DaemonFeature::ManagedScripts) {
            self.state.right_panel.scripts.fail_list(
                None,
                crate::right_panel::ScriptsLoadState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::SCRIPTS_UNAVAILABLE,
                        copy::SCRIPTS_UNAVAILABLE_HINT,
                    ),
                ),
            );
            cx.notify();
            return;
        }
        let Some(workspace_id) = self.active_workspace_id() else {
            self.state.right_panel.scripts.fail_list(
                None,
                crate::right_panel::ScriptsLoadState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::NO_WORKSPACE,
                        copy::SCRIPTS_WORKSPACE_REQUIRED,
                    ),
                ),
            );
            cx.notify();
            return;
        };
        let command = crate::daemon::inspector::list_scripts_command(&workspace_id);
        let context = RequestContext::ScriptList { workspace_id };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::ScriptsList, command, context, cx)
        {
            self.state.right_panel.scripts.list_token = Some(request_id);
        }
        cx.notify();
    }

    /// 启动脚本（高风险授权由服务端复核，客户端不伪造 `approval_id`）。
    pub(super) fn request_script_run(&mut self, script_id: String, cx: &mut Context<Self>) {
        let Some(workspace_id) = self.active_workspace_id() else {
            self.state
                .right_panel
                .scripts
                .mark_failed(&script_id, copy::SCRIPT_WORKSPACE_MISSING.to_owned());
            cx.notify();
            return;
        };
        let Some(command) = crate::daemon::inspector::run_script_command(&workspace_id, &script_id)
        else {
            self.state
                .right_panel
                .scripts
                .mark_failed(&script_id, copy::INVALID_SCRIPT_ID.to_owned());
            cx.notify();
            return;
        };
        let context = RequestContext::ScriptAction {
            script_id: script_id.clone(),
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::ScriptRun, command, context, cx)
        {
            self.state
                .right_panel
                .scripts
                .action_tokens
                .insert(script_id, request_id);
        }
        cx.notify();
    }

    /// 停止脚本：`force` 唯一决定温和 / 强制。
    pub(super) fn request_script_stop(
        &mut self,
        run_id: String,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let script_id = self
            .state
            .right_panel
            .scripts
            .entries
            .iter()
            .find(|entry| entry.run.as_ref().is_some_and(|run| run.run_id == run_id))
            .map(|entry| entry.script.script_id.as_str().to_owned())
            .unwrap_or_default();
        let command = crate::daemon::inspector::stop_script_command(&run_id, force);
        let context = RequestContext::ScriptAction {
            script_id: script_id.clone(),
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::ScriptStop, command, context, cx)
        {
            self.state
                .right_panel
                .scripts
                .action_tokens
                .insert(script_id, request_id);
        }
        cx.notify();
    }
}

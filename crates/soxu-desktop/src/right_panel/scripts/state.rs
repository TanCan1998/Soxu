//! `ScriptsState` 的状态机：清单回填、乐观态、确认与详情令牌校验。

use chrono::{DateTime, Utc};
use soxu_protocol::{
    ScriptLifecycleEvent, ScriptLifecyclePhase, ScriptManifestListing, ScriptRunSnapshot,
    ScriptRunState,
};

use crate::i18n::right_panel_text as copy;
use crate::right_panel::scripts::model::{
    ScriptConfirm, ScriptDetail, ScriptEntryView, ScriptRunView, ScriptsLoadState, ScriptsState,
    StartDecision, StopDecision,
};
use crate::right_panel::widgets::RightPanelEmpty;

impl ScriptsState {
    /// 登记一次清单请求。
    pub fn begin_list(&mut self, token: Option<String>) {
        self.load = ScriptsLoadState::Loading;
        self.list_token = token;
    }

    /// 权威工作区切换时的失效：清清单、选中、确认态与全部在途令牌。
    pub fn reset_for_workspace(&mut self) {
        self.load = ScriptsLoadState::Idle;
        self.entries.clear();
        self.selected = None;
        self.confirm = None;
        self.list_token = None;
        self.action_tokens.clear();
        self.detail = None;
    }

    /// 应用清单结果；`request_id` 不匹配当前代号时判为陈旧并丢弃。
    pub fn apply_listing(&mut self, request_id: &str, listing: &ScriptManifestListing) -> bool {
        if self.list_token.as_deref() != Some(request_id) {
            return false;
        }
        self.manifest_file = listing.manifest_file.clone();
        // 保留已存在的运行态：清单刷新不应清掉正在跑的脚本状态。
        let previous: std::collections::BTreeMap<&str, Option<ScriptRunView>> = self
            .entries
            .iter()
            .map(|entry| (entry.script.script_id.as_str(), entry.run.clone()))
            .collect();
        self.entries = listing
            .scripts
            .iter()
            .cloned()
            .map(|script| {
                let run = previous.get(script.script_id.as_str()).cloned().flatten();
                ScriptEntryView {
                    script,
                    run,
                    last_error: None,
                    last_error_source: None,
                }
            })
            .collect();
        self.load = ScriptsLoadState::Ready;
        if self.entries.is_empty() {
            self.selected = None;
        } else if self
            .selected
            .is_none_or(|index| index >= self.entries.len())
        {
            self.selected = Some(0);
        }
        true
    }

    /// 应用清单失败（陈旧请求的失败不覆盖新结果）。
    ///
    /// `request_id = None` 表示请求在发送阶段就失败（还没有登记 ID）。
    pub fn fail_list(&mut self, request_id: Option<&str>, state: ScriptsLoadState) -> bool {
        if let Some(id) = request_id
            && self.list_token.as_deref() != Some(id)
        {
            return false;
        }
        self.load = state;
        self.entries.clear();
        self.selected = None;
        self.confirm = None;
        true
    }

    /// 应用一次运行快照（响应或事件）：事件到达即覆盖乐观态。
    pub fn apply_run(&mut self, snapshot: &ScriptRunSnapshot) -> bool {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.script.script_id == snapshot.script_id)
        else {
            return false;
        };
        entry.run = Some(ScriptRunView::from_snapshot(snapshot));
        entry.last_error = None;
        entry.last_error_source = None;
        self.action_tokens.remove(snapshot.script_id.as_str());
        true
    }

    /// 应用生命周期事件：相位与快照必须一致，事件即事实。
    pub fn apply_event(&mut self, event: &ScriptLifecycleEvent) -> bool {
        let applied = self.apply_run(&event.run);
        if applied {
            // 事件到达后，任何与该脚本相关的确认都失效。
            if let Some(ScriptConfirm::Start { index }) = self.confirm
                && self
                    .entries
                    .get(index)
                    .is_some_and(|entry| entry.script.script_id == event.run.script_id)
            {
                self.confirm = None;
            }
            debug_assert_eq!(
                phase_of(event.phase),
                Some(event.run.state),
                "{}",
                copy::SCRIPT_PHASE_MISMATCH
            );
        }
        applied
    }

    /// 动作失败（外部/原始摘要）：把乐观态收敛为失败终态，并保留错误摘要供行内展示。
    pub fn mark_failed(&mut self, script_id: &str, summary: String) {
        self.mark_failed_marked(script_id, summary, None);
    }

    /// 动作失败（UI 结构化摘要）：切换语言时随当前语言重渲染。
    pub fn mark_failed_source(&mut self, script_id: &str, source: crate::i18n::LocalizedSource) {
        let summary = source.render();
        self.mark_failed_marked(script_id, summary, Some(source));
    }

    fn mark_failed_marked(
        &mut self,
        script_id: &str,
        summary: String,
        source: Option<crate::i18n::LocalizedSource>,
    ) {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.script.script_id.as_str() == script_id)
        else {
            return;
        };
        let mut run = entry.run.clone().unwrap_or(ScriptRunView {
            run_id: String::new(),
            state: ScriptRunState::Failed,
            exit_code: None,
            started_at: None,
            finished_at: None,
            optimistic: false,
        });
        run.state = ScriptRunState::Failed;
        run.optimistic = false;
        run.finished_at = Some(Utc::now());
        entry.run = Some(run);
        entry.last_error = Some(summary);
        entry.last_error_source = source;
    }

    /// 打开某条目的详情；有运行 ID 时返回它，由壳层发起 `InspectScript`。
    ///
    /// `detail.token` **不**在这里写入：它必须是 RPC `request_id`
    /// （由 [`Self::set_inspect_token`] 在请求发出后登记），`run_id` 只用于展示与查询。
    pub fn open_detail(&mut self, index: usize) -> Option<String> {
        let entry = self.entries.get(index)?;
        let run_id = entry
            .run
            .as_ref()
            .map(|run| run.run_id.clone())
            .filter(|run_id| !run_id.is_empty());
        self.selected = Some(index);
        self.detail = Some(ScriptDetail {
            index,
            snapshot: None,
            token: None,
            error: None,
            error_source: None,
        });
        run_id
    }

    /// 登记在途 `InspectScript` 的 `request_id`（陈旧响应按它丢弃）。
    pub fn set_inspect_token(&mut self, request_id: String) {
        if let Some(detail) = self.detail.as_mut() {
            detail.token = Some(request_id);
        }
    }

    /// 关闭详情面板。
    pub fn close_detail(&mut self) {
        self.detail = None;
    }

    /// 应用 `InspectScript` 结果；`request_id` 不匹配当前详情代号时丢弃。
    pub fn apply_inspected(&mut self, request_id: &str, snapshot: &ScriptRunSnapshot) -> bool {
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        if detail.token.as_deref() != Some(request_id) {
            return false;
        }
        detail.snapshot = Some(snapshot.clone());
        detail.error = None;
        detail.error_source = None;
        // 详情快照同时刷新列表里的运行态，保持两处一致。
        self.apply_run(snapshot);
        true
    }

    /// 详情请求失败（陈旧失败不覆盖新详情）。
    pub fn fail_inspected(
        &mut self,
        request_id: Option<&str>,
        summary: String,
        remediation: String,
    ) -> bool {
        self.fail_inspected_marked(request_id, summary, remediation, None)
    }

    /// 详情请求失败（UI 结构化来源）。
    pub fn fail_inspected_source(
        &mut self,
        request_id: Option<&str>,
        source: crate::i18n::LocalizedErrorText,
    ) -> bool {
        let summary = source.summary.clone();
        let remediation = source.remediation.clone();
        self.fail_inspected_marked(request_id, summary, remediation, Some(source))
    }

    fn fail_inspected_marked(
        &mut self,
        request_id: Option<&str>,
        summary: String,
        remediation: String,
        source: Option<crate::i18n::LocalizedErrorText>,
    ) -> bool {
        let Some(detail) = self.detail.as_mut() else {
            return false;
        };
        if let Some(id) = request_id
            && detail.token.as_deref() != Some(id)
        {
            return false;
        }
        detail.error = Some((summary, remediation));
        detail.error_source = source;
        true
    }

    /// 详情面板当前展示的运行快照（优先在途结果，其次列表运行态）。
    pub fn detail_run(&self) -> Option<ScriptRunSnapshot> {
        let detail = self.detail.as_ref()?;
        if let Some(snapshot) = &detail.snapshot {
            return Some(snapshot.clone());
        }
        let entry = self.entries.get(detail.index)?;
        let run = entry.run.as_ref()?;
        Some(ScriptRunSnapshot {
            run_id: run.run_id.clone(),
            workspace_id: String::new(),
            script_id: entry.script.script_id.clone(),
            state: run.state,
            exit_code: run.exit_code,
            started_at: run.started_at,
            finished_at: run.finished_at,
            idempotency_key: None,
        })
    }

    /// 选中条目。
    pub fn selected_entry(&self) -> Option<&ScriptEntryView> {
        self.selected.and_then(|index| self.entries.get(index))
    }

    /// 可见脚本在原始清单中的下标，供绘制与键盘导航共享。
    pub fn filtered_indices(&self) -> Vec<usize> {
        let needle = self.filter.trim().to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                (entry.name().to_lowercase().contains(&needle)
                    || entry
                        .script
                        .script_id
                        .as_str()
                        .to_lowercase()
                        .contains(&needle))
                .then_some(index)
            })
            .collect()
    }

    /// 选择移动（仅在可见结果中夹紧）。
    pub fn select_step(&mut self, delta: i32) {
        let visible = self.filtered_indices();
        if visible.is_empty() {
            self.selected = None;
            return;
        }
        let current = self
            .selected
            .and_then(|selected| visible.iter().position(|index| *index == selected));
        let next = match current {
            Some(current) => current
                .saturating_add_signed(delta as isize)
                .min(visible.len() - 1),
            None => (delta.max(0) as usize).min(visible.len() - 1),
        };
        self.selected = visible.get(next).copied();
    }

    /// 请求启动：高风险先进入确认态（**不**产生副作用），否则落乐观态并返回脚本标识。
    pub fn request_start(&mut self, index: usize, now: DateTime<Utc>) -> StartDecision {
        let Some(entry) = self.entries.get(index) else {
            return StartDecision::Missing;
        };
        if entry.run_active() {
            return StartDecision::AlreadyRunning;
        }
        if entry.requires_approval() {
            self.selected = Some(index);
            self.confirm = Some(ScriptConfirm::Start { index });
            return StartDecision::NeedsConfirm;
        }
        let script_id = entry.script.script_id.as_str().to_owned();
        let entry = &mut self.entries[index];
        entry.run = Some(ScriptRunView::optimistic_start(now));
        self.selected = Some(index);
        StartDecision::Start { script_id }
    }

    /// 确认高风险启动（返回脚本标识）。
    pub fn confirm_start(&mut self, now: DateTime<Utc>) -> Option<String> {
        let Some(ScriptConfirm::Start { index }) = self.confirm.clone() else {
            return None;
        };
        let entry = self.entries.get_mut(index)?;
        let script_id = entry.script.script_id.as_str().to_owned();
        entry.run = Some(ScriptRunView::optimistic_start(now));
        self.confirm = None;
        Some(script_id)
    }

    /// 请求温和停止：直接落乐观态。
    pub fn request_stop(&mut self, index: usize) -> StopDecision {
        let Some(entry) = self.entries.get(index) else {
            return StopDecision::NotRunning;
        };
        let Some(run) = entry.run.as_ref().filter(|run| run.is_active()) else {
            return StopDecision::NotRunning;
        };
        if run.run_id.is_empty() {
            // 乐观态还没拿到 run_id：不能伪造一个 ID 去停止。
            return StopDecision::NotRunning;
        }
        let run_id = run.run_id.clone();
        let stopping = run.optimistic_stopping();
        self.entries[index].run = Some(stopping);
        self.selected = Some(index);
        StopDecision::Stop { run_id }
    }

    /// 请求强制停止：先进入确认态。
    pub fn request_force_stop(&mut self, index: usize) -> StopDecision {
        let Some(entry) = self.entries.get(index) else {
            return StopDecision::NotRunning;
        };
        if !entry.run_active() {
            return StopDecision::NotRunning;
        }
        self.selected = Some(index);
        self.confirm = Some(ScriptConfirm::ForceStop { index });
        StopDecision::NeedsConfirm
    }

    /// 确认强制停止（返回运行 ID）。
    pub fn confirm_force_stop(&mut self) -> Option<String> {
        let Some(ScriptConfirm::ForceStop { index }) = self.confirm.clone() else {
            return None;
        };
        let run = self.entries.get(index)?.run.clone()?;
        if run.run_id.is_empty() {
            self.confirm = None;
            return None;
        }
        let stopping = run.optimistic_stopping();
        self.entries[index].run = Some(stopping);
        self.confirm = None;
        Some(run.run_id)
    }

    /// 取消确认。
    pub fn cancel_confirm(&mut self) {
        self.confirm = None;
    }

    /// 确认栏文案（标题、风险/后果说明）。
    pub fn confirm_copy(&self) -> Option<(String, String)> {
        let confirm = self.confirm.as_ref()?;
        match confirm {
            ScriptConfirm::Start { index } => {
                let entry = self.entries.get(*index)?;
                Some((
                    copy::script_confirm_start(entry.name()),
                    copy::script_confirm_start_detail(
                        entry.risk_label().text(),
                        &entry.workdir_label(),
                        &entry.command_label(),
                    ),
                ))
            }
            ScriptConfirm::ForceStop { index } => {
                let entry = self.entries.get(*index)?;
                Some((
                    copy::script_confirm_force(entry.name()),
                    copy::SCRIPT_CONFIRM_FORCE_DETAIL.to_owned(),
                ))
            }
        }
    }

    /// 空态（清单级）。
    pub fn empty_state(&self) -> Option<RightPanelEmpty> {
        match &self.load {
            ScriptsLoadState::Idle => Some(RightPanelEmpty {
                title: copy::SCRIPT_EMPTY_IDLE_TITLE.to_owned(),
                description: copy::SCRIPT_EMPTY_IDLE_DESC.to_owned(),
                is_error: false,
                remediation: Some(copy::SCRIPT_EMPTY_IDLE_HINT.to_owned()),
            }),
            ScriptsLoadState::Loading => Some(RightPanelEmpty {
                title: copy::SCRIPT_EMPTY_LOADING_TITLE.to_owned(),
                description: copy::SCRIPT_EMPTY_LOADING_DESC.to_owned(),
                is_error: false,
                remediation: None,
            }),
            ScriptsLoadState::Failed {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: copy::SCRIPT_EMPTY_FAILED_TITLE.to_owned(),
                description: summary.clone(),
                is_error: true,
                remediation: Some(remediation.clone()),
            }),
            ScriptsLoadState::Unavailable {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: copy::SCRIPT_EMPTY_UNAVAILABLE_TITLE.to_owned(),
                description: summary.clone(),
                is_error: false,
                remediation: Some(remediation.clone()),
            }),
            ScriptsLoadState::Denied {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: copy::SCRIPT_EMPTY_DENIED_TITLE.to_owned(),
                description: summary.clone(),
                is_error: true,
                remediation: Some(remediation.clone()),
            }),
            ScriptsLoadState::Localized(text) => Some(RightPanelEmpty {
                title: copy::SCRIPT_EMPTY_UNAVAILABLE_TITLE.to_owned(),
                description: text.summary.clone(),
                is_error: false,
                remediation: Some(text.remediation.clone()),
            }),
            ScriptsLoadState::Ready => {
                if self.entries.is_empty() {
                    Some(RightPanelEmpty {
                        title: copy::SCRIPT_EMPTY_NONE_TITLE.to_owned(),
                        description: if self.manifest_file.is_empty() {
                            copy::SCRIPT_EMPTY_NO_MANIFEST_TITLE.to_owned()
                        } else {
                            copy::script_manifest_empty(&self.manifest_file)
                        },
                        is_error: false,
                        remediation: Some(copy::SCRIPT_EMPTY_NO_MANIFEST_HINT.to_owned()),
                    })
                } else {
                    None
                }
            }
        }
    }

    /// 单条运行的附加信息（退出码 / 耗时），只在真正存在时返回。
    pub fn run_details(entry: &ScriptEntryView) -> Vec<String> {
        let Some(run) = &entry.run else {
            return Vec::new();
        };
        let mut details = Vec::new();
        if run.is_terminal() {
            match run.exit_code {
                Some(code) => details.push(copy::script_exit_code(code)),
                None => details.push(copy::SCRIPT_EXIT_UNKNOWN.to_owned()),
            }
            match run.duration_ms() {
                Some(ms) => details.push(copy::script_duration(&format_duration(ms))),
                None => details.push(copy::SCRIPT_DURATION_UNKNOWN.to_owned()),
            }
        } else if run.optimistic {
            details.push(copy::SCRIPT_PENDING_ACK.to_owned());
        }
        details
    }
}

/// 毫秒时长的人类可读格式（单位使用国际通用缩写，避免数字与中文单位混排歧义）。
pub fn format_duration(ms: i64) -> String {
    if ms < 1_000 {
        format!("{ms} ms")
    } else if ms < 60_000 {
        format!("{:.1} s", ms as f64 / 1_000.0)
    } else {
        let minutes = ms / 60_000;
        let seconds = (ms % 60_000) as f64 / 1_000.0;
        format!("{minutes}m {seconds:.0}s")
    }
}

/// 生命周期相位与其运行态是否一致（用于文档化断言）。
pub fn phase_of(phase: ScriptLifecyclePhase) -> Option<ScriptRunState> {
    match phase {
        ScriptLifecyclePhase::Queued => Some(ScriptRunState::Queued),
        ScriptLifecyclePhase::Started => Some(ScriptRunState::Running),
        ScriptLifecyclePhase::Exited => Some(ScriptRunState::Exited),
        ScriptLifecyclePhase::Failed => Some(ScriptRunState::Failed),
        // `Stopped` 在协议里对应 Cancelled 终态。
        ScriptLifecyclePhase::Stopped => Some(ScriptRunState::Cancelled),
    }
}

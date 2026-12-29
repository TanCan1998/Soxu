//! `DiffState` 的检查点、对比概览与空态投影（从 `state.rs` 拆分，保持单文件 ≤ 500 行）。

use crate::i18n::right_panel_text as copy;
use crate::right_panel::diff::model::{
    CheckpointCandidate, CheckpointCompareState, CheckpointListState, DiffLoadState,
};
use crate::right_panel::widgets::RightPanelEmpty;

impl crate::right_panel::diff::model::DiffState {
    /// 登记一次检查点清单请求；作用域或令牌变化即作废旧清单。
    pub fn begin_checkpoints(&mut self, token: Option<String>, scope: Option<&(String, String)>) {
        if scope.is_some() && self.checkpoint_scope.as_ref() != scope {
            self.checkpoints.clear();
            self.checkpoint_scope = scope.cloned();
        }
        self.checkpoint_load = CheckpointListState::Loading;
        self.checkpoint_token = token;
    }

    /// 应用检查点清单结果；请求 ID 与作用域任一不匹配即判为陈旧并丢弃。
    pub fn apply_checkpoints(
        &mut self,
        request_id: &str,
        scope: &(String, String),
        items: Vec<CheckpointCandidate>,
    ) -> bool {
        if self.checkpoint_token.as_deref() != Some(request_id)
            || self.checkpoint_scope.as_ref() != Some(scope)
        {
            return false;
        }
        self.checkpoints = items;
        self.checkpoint_load = CheckpointListState::Ready;
        self.checkpoint_token = None;
        true
    }

    /// 检查点清单失败/降级；同样校验在途令牌。
    pub fn fail_checkpoints(
        &mut self,
        request_id: Option<&str>,
        scope: Option<&(String, String)>,
        state: CheckpointListState,
    ) -> bool {
        if scope.is_some() && self.checkpoint_scope.as_ref() != scope {
            return false;
        }
        match (request_id, self.checkpoint_token.as_deref()) {
            (Some(id), Some(token)) if id != token => return false,
            (Some(_), None) => return false,
            _ => {}
        }
        self.checkpoint_load = state;
        self.checkpoint_token = None;
        self.checkpoints.clear();
        true
    }

    /// 对比响应是否仍是当前在途请求（请求 ID 与端点对同时匹配）。
    pub fn compare_response_is_current(&self, request_id: &str, from: &str, to: &str) -> bool {
        self.compare.token.as_deref() == Some(request_id)
            && self
                .compare_request
                .as_ref()
                .is_some_and(|(current_from, current_to)| current_from == from && current_to == to)
    }

    /// 写入检查点对比概览（覆盖不完整也如实展示）。
    pub fn apply_compare(&mut self, files: usize, added: u32, deleted: u32, incomplete: bool) {
        self.compare = CheckpointCompareState {
            endpoints: self.compare_request.clone(),
            loading: false,
            files,
            added,
            deleted,
            incomplete,
            error: None,
            error_source: None,
            token: None,
        };
    }

    /// 检查点对比失败（外部/原始摘要，只落一条摘要，不覆盖 Diff 清单）。
    pub fn fail_compare(&mut self, summary: impl Into<String>) {
        self.compare = CheckpointCompareState {
            loading: false,
            error: Some(summary.into()),
            error_source: None,
            ..CheckpointCompareState::default()
        };
    }

    /// 检查点对比失败（UI 结构化摘要）。
    pub fn fail_compare_source(&mut self, source: crate::i18n::LocalizedSource) {
        self.compare = CheckpointCompareState {
            loading: false,
            error: Some(source.render()),
            error_source: Some(source),
            ..CheckpointCompareState::default()
        };
    }

    /// 该页签是否需要渲染空态；返回 `None` 表示可直接渲染文件与行列表。
    pub fn empty_state(&self) -> Option<RightPanelEmpty> {
        match &self.load {
            DiffLoadState::Idle => Some(RightPanelEmpty {
                title: copy::DIFF_IDLE_TITLE.to_owned(),
                description: copy::DIFF_IDLE_DESC.to_owned(),
                is_error: false,
                remediation: Some(copy::DIFF_IDLE_HINT.to_owned()),
            }),
            DiffLoadState::Loading => Some(RightPanelEmpty {
                title: copy::DIFF_LOADING_TITLE.to_owned(),
                description: copy::DIFF_LOADING_DESC.to_owned(),
                is_error: false,
                remediation: None,
            }),
            DiffLoadState::Failed {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: copy::DIFF_FAILED_TITLE.to_owned(),
                description: summary.clone(),
                is_error: true,
                remediation: Some(remediation.clone()),
            }),
            DiffLoadState::Unavailable {
                summary,
                remediation,
            } => Some(RightPanelEmpty {
                title: copy::DIFF_UNAVAILABLE_TITLE.to_owned(),
                description: summary.clone(),
                is_error: false,
                remediation: Some(remediation.clone()),
            }),
            DiffLoadState::Localized(text) => Some(RightPanelEmpty {
                title: copy::DIFF_UNAVAILABLE_TITLE.to_owned(),
                description: text.summary.clone(),
                is_error: false,
                remediation: Some(text.remediation.clone()),
            }),
            DiffLoadState::Ready => {
                if self.files.is_empty() {
                    Some(RightPanelEmpty {
                        title: copy::DIFF_EMPTY_TITLE.to_owned(),
                        description: copy::DIFF_EMPTY_DESC.to_owned(),
                        is_error: false,
                        remediation: None,
                    })
                } else {
                    None
                }
            }
        }
    }
}

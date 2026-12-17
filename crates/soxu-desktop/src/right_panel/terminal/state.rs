//! 受控 PTY 的会话状态机（`pages/01` §4 `Terminal`）：单窗格、按会话隔离。
//!
//! 设计边界：**追加而非重建**；重连只按会话快照恢复状态，本地缓冲与新输出之间
//! 插一条明确分界线，绝不凭空补历史。序号缺口、缓冲截断、进程退出、主动关闭、
//! 权限不足都可见，绝不静默。

use std::collections::BTreeMap;

use soxu_protocol::{PtyCloseReason, PtyEvent, PtyExitStatus, PtyOutputChunk, PtySessionSnapshot};

use crate::i18n::LocalizedStr;
use crate::i18n::right_panel_text as copy;
use crate::right_panel::terminal::buffer::{AppendOutcome, TerminalBuffer};

/// PTY 会话状态（单窗格）。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum PtyState {
    /// 尚未打开。
    #[default]
    Idle,
    /// 正在打开。
    Opening,
    /// 运行中。
    Running,
    /// 进程已退出（会话可能仍在，缓冲保留）。
    Exited {
        /// 退出码（正常退出）。
        exit_code: Option<i32>,
        /// 终止信号（被信号杀死）。
        exit_signal: Option<i32>,
    },
    /// 已关闭（主动或服务端原因）。
    Closed {
        /// 关闭原因文案。
        reason: String,
    },
    /// 打开/写入失败。
    Failed {
        /// 脱敏错误摘要。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// 能力位未协商。
    Unavailable {
        /// 降级原因。
        summary: String,
        /// 可执行修复建议。
        remediation: String,
    },
    /// 权限不足。
    Denied {
        /// 拒绝原因。
        summary: String,
        /// 需要的权限。
        remediation: String,
    },
    /// UI 生成的结构化错误/降级态。
    Localized(crate::i18n::LocalizedErrorText),
    /// UI 生成的本地关闭态（带显式结构化来源）。
    ClosedLocalized {
        /// 当前语言关闭原因。
        reason: String,
        /// 关闭原因结构化来源。
        source: crate::i18n::LocalizedSource,
    },
}

impl PtyState {
    /// 语言切换后重渲染带显式来源的 UI 文案。
    pub fn relocalize(&mut self) {
        match self {
            Self::Localized(text) => text.relocalize(),
            Self::ClosedLocalized { reason, source } => *reason = source.render(),
            _ => {}
        }
    }

    /// 是否可写入。
    pub fn accepts_input(&self) -> bool {
        matches!(self, Self::Running)
    }

    /// 是否需要重新连接（终态/失败）。
    pub fn needs_reconnect(&self) -> bool {
        matches!(
            self,
            Self::Idle
                | Self::Exited { .. }
                | Self::Closed { .. }
                | Self::Failed { .. }
                | Self::Localized(_)
                | Self::ClosedLocalized { .. }
        )
    }

    /// 状态中文标签。
    pub fn label(&self) -> LocalizedStr {
        match self {
            Self::Idle => copy::TERM_STATUS_IDLE,
            Self::Opening => copy::TERM_STATUS_OPENING,
            Self::Running => copy::TERM_STATUS_RUNNING,
            Self::Exited { .. } => copy::TERM_STATUS_EXITED,
            Self::Closed { .. } | Self::ClosedLocalized { .. } => copy::TERM_STATUS_CLOSED,
            Self::Failed { .. } | Self::Localized(_) => copy::TERM_STATUS_FAILED,
            Self::Unavailable { .. } => copy::TERM_STATUS_CAPABILITY,
            Self::Denied { .. } => copy::TERM_STATUS_DENIED,
        }
    }

    /// 错误体（失败/降级/拒绝/关闭）。
    pub fn message(&self) -> Option<(&str, Option<&str>)> {
        match self {
            Self::Failed {
                summary,
                remediation,
            }
            | Self::Unavailable {
                summary,
                remediation,
            }
            | Self::Denied {
                summary,
                remediation,
            } => Some((summary.as_str(), Some(remediation.as_str()))),
            Self::Localized(text) => Some((text.summary.as_str(), Some(text.remediation.as_str()))),
            Self::Closed { reason } | Self::ClosedLocalized { reason, .. } => {
                Some((reason.as_str(), Some(copy::TERM_HINT_RECONNECT.text())))
            }
            Self::Exited { .. } => Some((
                copy::TERM_EXITED_SUMMARY.text(),
                Some(copy::TERM_EXITED_HINT.text()),
            )),
            Self::Idle | Self::Opening | Self::Running => None,
        }
    }
}

/// 单个会话的终端视图（缓冲 + 状态 + 尺寸）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PtySessionView {
    /// 服务端签发的 PTY 会话 ID（打开成功后才有）。
    pub pty_id: Option<String>,
    /// 会话状态。
    pub state: PtyState,
    /// 本地输出缓冲。
    pub buffer: TerminalBuffer,
    /// 列数。
    pub columns: u16,
    /// 行数。
    pub rows: u16,
    /// 需要贴在缓冲上方的说明（重连分界、清屏提示等）。
    pub notice: Option<String>,
    /// `notice` 的显式 UI 结构化来源；外部原始文本为 `None`。
    notice_source: Option<crate::i18n::LocalizedSource>,
    /// 最近一次已下发（或已在途）的栅格尺寸：同尺寸不重复发 `ResizePty`。
    pub last_sent_size: Option<(u16, u16)>,
    /// 在途 `ResizePty` 的 `request_id`（陈旧响应丢弃）。
    pub resize_token: Option<String>,
    /// 尺寸调整的软错误：只提示，不改变会话可用性。
    pub resize_notice: Option<String>,
    /// `resize_notice` 的显式 UI 结构化来源。
    resize_notice_source: Option<crate::i18n::LocalizedSource>,
}

impl Default for PtySessionView {
    fn default() -> Self {
        Self {
            pty_id: None,
            state: PtyState::Idle,
            buffer: TerminalBuffer::default(),
            columns: 80,
            rows: 24,
            notice: None,
            notice_source: None,
            last_sent_size: None,
            resize_token: None,
            resize_notice: None,
            resize_notice_source: None,
        }
    }
}

impl PtySessionView {
    /// 是否处于可交互态。
    pub fn is_running(&self) -> bool {
        self.state == PtyState::Running
    }

    /// 「重连」前的说明：不声称能回放服务端历史。
    pub const RECONNECT_NOTICE: crate::i18n::LocalizedStr = copy::TERM_REOPENED_NOTICE;
}

/// 终端页签：按会话隔离的多个单窗格视图。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalState {
    sessions: BTreeMap<String, PtySessionView>,
    active: Option<String>,
}

impl TerminalState {
    /// 语言切换后就地重渲染全部会话已存储的文案。
    pub fn relocalize(&mut self) {
        for view in self.sessions.values_mut() {
            view.state.relocalize();
            if let (Some(source), Some(notice)) = (&view.notice_source, &mut view.notice) {
                *notice = source.render();
            }
            if let (Some(source), Some(notice)) =
                (&view.resize_notice_source, &mut view.resize_notice)
            {
                *notice = source.render();
            }
        }
    }

    /// 切换到某个会话的终端视图（不存在则创建）。
    pub fn activate(&mut self, session_id: &str) -> bool {
        let created = !self.sessions.contains_key(session_id);
        if created {
            self.sessions
                .insert(session_id.to_owned(), PtySessionView::default());
        }
        self.active = Some(session_id.to_owned());
        created
    }

    /// 当前活动会话键。
    pub fn active_key(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// 当前活动视图。
    pub fn active(&self) -> Option<&PtySessionView> {
        self.active.as_ref().and_then(|key| self.sessions.get(key))
    }

    /// 当前活动视图（可变）。
    pub fn active_mut(&mut self) -> Option<&mut PtySessionView> {
        let key = self.active.clone()?;
        self.sessions.get_mut(&key)
    }

    /// 指定会话视图。
    pub fn view(&self, session_id: &str) -> Option<&PtySessionView> {
        self.sessions.get(session_id)
    }

    /// 指定会话视图（可变）。
    pub fn view_mut(&mut self, session_id: &str) -> Option<&mut PtySessionView> {
        self.sessions.get_mut(session_id)
    }

    /// 当前会话是否可写。
    pub fn accepts_input(&self) -> bool {
        self.active().is_some_and(|view| view.state.accepts_input())
    }

    /// 当前 PTY ID。
    pub fn active_pty_id(&self) -> Option<String> {
        self.active().and_then(|view| view.pty_id.clone())
    }

    /// 登记一次打开请求。
    pub fn begin_open(&mut self, session_id: &str) {
        self.activate(session_id);
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.state = PtyState::Opening;
            view.notice = None;
            view.notice_source = None;
        }
    }

    /// 打开成功：绑定 PTY ID 与尺寸。
    pub fn apply_opened(&mut self, session_id: &str, snapshot: &PtySessionSnapshot) -> bool {
        let Some(view) = self.sessions.get_mut(session_id) else {
            return false;
        };
        view.pty_id = Some(snapshot.pty_id.as_str().to_owned());
        view.state = match snapshot.state {
            soxu_protocol::PtySessionState::Starting => PtyState::Opening,
            soxu_protocol::PtySessionState::Running => PtyState::Running,
            soxu_protocol::PtySessionState::Exited => exit_state(snapshot.exit),
            soxu_protocol::PtySessionState::Closed => local_closed(copy::TERM_CLOSED_BY_SERVER),
            soxu_protocol::PtySessionState::Failed => {
                PtyState::Localized(crate::i18n::LocalizedErrorText::from_strs(
                    copy::TERM_FAILED_SUMMARY,
                    copy::TERM_FAILED_HINT,
                ))
            }
        };
        view.columns = snapshot.size.columns;
        view.rows = snapshot.size.rows;
        true
    }

    /// 应用一片输出（按 `pty_id` 定位会话，绝不串台）。
    pub fn apply_output(&mut self, chunk: &PtyOutputChunk) -> Option<AppendOutcome> {
        let target = self
            .sessions
            .values_mut()
            .find(|view| view.pty_id.as_deref() == Some(chunk.pty_id.as_str()))?;
        Some(target.buffer.append(chunk.sequence, chunk.data.as_str()))
    }

    /// 应用一次 PTY 事件。
    pub fn apply_event(&mut self, event: &PtyEvent) {
        match event {
            PtyEvent::Output(chunk) => {
                self.apply_output(chunk);
            }
            PtyEvent::Resized(snapshot) => {
                if let Some(view) = self
                    .sessions
                    .values_mut()
                    .find(|view| view.pty_id.as_deref() == Some(snapshot.pty_id.as_str()))
                {
                    view.columns = snapshot.size.columns;
                    view.rows = snapshot.size.rows;
                }
            }
            PtyEvent::Exited {
                pty_id,
                exit,
                last_sequence,
            } => {
                if let Some(view) = self
                    .sessions
                    .values_mut()
                    .find(|view| view.pty_id.as_deref() == Some(pty_id.as_str()))
                {
                    view.state = exit_state(Some(*exit));
                    let source = match view.buffer.last_sequence {
                        Some(seen) if *last_sequence > seen => {
                            copy::term_sequence_gap_source(*last_sequence, seen)
                        }
                        _ => crate::i18n::LocalizedSource::from_localized(copy::TERM_EXITED_SOFT),
                    };
                    view.notice = Some(source.render());
                    view.notice_source = Some(source);
                }
            }
            PtyEvent::Closed(snapshot) => {
                if let Some(view) = self
                    .sessions
                    .values_mut()
                    .find(|view| view.pty_id.as_deref() == Some(snapshot.pty_id.as_str()))
                {
                    view.state = local_closed(copy::TERM_STATUS_CLOSED);
                    let source =
                        crate::i18n::LocalizedSource::from_localized(copy::TERM_CLOSED_LOCAL_HINT);
                    view.notice = Some(source.render());
                    view.notice_source = Some(source);
                }
            }
        }
    }

    /// 打开/写入失败（按会话键定位）。
    pub fn fail(&mut self, session_id: &str, state: PtyState) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.state = state;
        }
    }

    /// 重置尺寸去抖（重连后新会话需要重新下发一次尺寸）。
    pub fn reset_size_debounce(&mut self, session_id: &str) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.last_sent_size = None;
        }
    }

    /// 重连：保留本地缓冲，插入分界线，回到 `Opening`。
    pub fn begin_reconnect(&mut self, session_id: &str) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.state = PtyState::Opening;
            view.pty_id = None;
            let source =
                crate::i18n::LocalizedSource::from_localized(PtySessionView::RECONNECT_NOTICE);
            view.notice = Some(source.render());
            view.notice_source = Some(source);
            // 序号从头开始：新会话的序号与旧会话无关。
            view.buffer.last_sequence = None;
            view.last_sent_size = None;
            view.resize_token = None;
            view.resize_notice = None;
            view.resize_notice_source = None;
        }
    }

    /// 主动关闭登记。
    pub fn begin_close(&mut self, session_id: &str) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.state = local_closed(copy::TERM_CLOSED_BY_USER);
        }
    }

    /// 登记一次尺寸变化：同尺寸去抖，返回需要下发的新尺寸。
    pub fn begin_resize(
        &mut self,
        session_id: &str,
        columns: u16,
        rows: u16,
    ) -> Option<(u16, u16)> {
        let view = self.sessions.get_mut(session_id)?;
        // 死区：滚动条出现/消失会让测量宽度抖动 1 列左右，反复 resize 会让
        // ConPTY 重绘当前输入行（看起来像「重复输入」），因此小幅变化直接忽略。
        if let Some((last_columns, last_rows)) = view.last_sent_size {
            let column_delta = i32::from(columns).abs_diff(i32::from(last_columns));
            let row_delta = i32::from(rows).abs_diff(i32::from(last_rows));
            if column_delta <= 1 && row_delta <= 1 {
                return None;
            }
        }
        view.last_sent_size = Some((columns, rows));
        view.columns = columns;
        view.rows = rows;
        Some((columns, rows))
    }

    /// 登记在途 `ResizePty` 的 `request_id`（与 Diff 的三元组范式一致）。
    pub fn set_resize_token(&mut self, session_id: &str, request_id: String) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.resize_token = Some(request_id);
        }
    }

    /// 应用服务端返回的尺寸快照；`request_id` 不是当前在途请求时丢弃（返回 `false`）。
    pub fn apply_resized(
        &mut self,
        session_id: &str,
        request_id: &str,
        snapshot: &PtySessionSnapshot,
    ) -> bool {
        let Some(view) = self.sessions.get_mut(session_id) else {
            return false;
        };
        if view.resize_token.as_deref() != Some(request_id) {
            return false;
        }
        view.resize_token = None;
        view.resize_notice = None;
        view.resize_notice_source = None;
        view.columns = snapshot.size.columns;
        view.rows = snapshot.size.rows;
        true
    }

    /// 尺寸调整失败：**保持 Running 与可输入**，只记软错误并回滚去抖，
    /// 让下一次同尺寸测量仍能重试。
    pub fn fail_resize(&mut self, session_id: &str, request_id: Option<&str>) -> bool {
        let Some(view) = self.sessions.get_mut(session_id) else {
            return false;
        };
        if let Some(id) = request_id
            && view.resize_token.as_deref() != Some(id)
        {
            return false;
        }
        view.resize_token = None;
        view.last_sent_size = None;
        let source = crate::i18n::LocalizedSource::from_localized(copy::TERM_RESIZE_FAILED);
        view.resize_notice = Some(source.render());
        view.resize_notice_source = Some(source);
        true
    }

    /// 本地清屏（只清显示缓冲，不动服务端进程）。
    pub fn clear(&mut self, session_id: &str) {
        if let Some(view) = self.sessions.get_mut(session_id) {
            view.buffer.clear();
            let source = crate::i18n::LocalizedSource::from_localized(copy::TERM_CLEARED);
            view.notice = Some(source.render());
            view.notice_source = Some(source);
        }
    }

    /// 复制用文本（当前会话完整本地缓冲）。
    pub fn copy_text(&self, session_id: &str) -> Option<String> {
        self.sessions
            .get(session_id)
            .map(|view| view.buffer.text().to_owned())
    }

    /// 会话键列表（诊断与测试）。
    pub fn session_keys(&self) -> Vec<&str> {
        self.sessions.keys().map(String::as_str).collect()
    }
}

fn local_closed(reason: crate::i18n::LocalizedStr) -> PtyState {
    let source = crate::i18n::LocalizedSource::from_localized(reason);
    PtyState::ClosedLocalized {
        reason: source.render(),
        source,
    }
}

fn exit_state(exit: Option<PtyExitStatus>) -> PtyState {
    match exit {
        Some(status) => PtyState::Exited {
            exit_code: status.exit_code,
            exit_signal: status.exit_signal,
        },
        None => PtyState::Exited {
            exit_code: None,
            exit_signal: None,
        },
    }
}

/// 关闭原因文案。
pub fn close_reason_label(reason: PtyCloseReason) -> LocalizedStr {
    match reason {
        PtyCloseReason::ClientRequest => copy::TERM_CLOSE_CLIENT,
        PtyCloseReason::IdleTimeout => copy::TERM_CLOSE_IDLE,
        PtyCloseReason::ServerShutdown => copy::TERM_CLOSE_DAEMON,
        PtyCloseReason::Error => copy::TERM_CLOSE_ERROR,
    }
}

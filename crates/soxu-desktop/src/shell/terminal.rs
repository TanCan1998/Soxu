//! 受控终端的请求与剪贴板。

use super::*;
use crate::i18n::text::shell as copy;

impl WorkbenchShell {
    pub(super) fn publish_right_panel(&self, cx: &mut Context<Self>) {
        let gate = self.terminal_gate();
        let palette = theme_state::current(cx).palette();
        self.right_panel.update(cx, |panel, cx| {
            panel.sync_state(&self.state.right_panel, gate, palette, cx)
        });
    }

    pub(super) fn terminal_workspace(&self) -> Option<&str> {
        let selected = self.state.active_workspace()?;
        self.daemon
            .projection
            .snapshot()?
            .workspaces
            .iter()
            .any(|workspace| {
                workspace.workspace_id == selected
                    && !workspace.archived
                    && !workspace.needs_recovery
            })
            .then_some(selected)
    }

    pub(super) fn terminal_scope(&self) -> Option<(&str, String)> {
        let workspace = self.terminal_workspace()?;
        let session = self
            .active_workspace_session()
            .map_or_else(String::new, |(_, session)| session);
        Some((workspace, session))
    }

    pub(super) fn terminal_gate(&self) -> TerminalGate {
        if self.terminal_workspace().is_none() {
            TerminalGate::Workspace
        } else if self.daemon.status.state != ConnectionState::Online {
            TerminalGate::Connection
        } else if !self.daemon.status.supports(DaemonFeature::ControlledPty) {
            TerminalGate::Capability
        } else {
            TerminalGate::Ready
        }
    }

    /// 打开（或重连）当前作用域的终端。
    pub(super) fn request_open_pty(&mut self, cx: &mut Context<Self>) {
        if self.terminal_gate() != TerminalGate::Ready {
            return;
        }
        let Some((workspace_id, session_id)) = self.terminal_scope() else {
            return;
        };
        let expected = format!("{}:{workspace_id}:{session_id}", workspace_id.len());
        let Some(session_id) = self
            .state
            .right_panel
            .terminal
            .active_key()
            .filter(|key| *key == expected.as_str())
            .map(str::to_owned)
        else {
            return;
        };
        let (columns, rows) = self
            .state
            .right_panel
            .terminal
            .view(&session_id)
            .map_or((80, 24), |view| (view.columns, view.rows));
        let Some(command) = crate::daemon::inspector::open_pty_command(workspace_id, columns, rows)
        else {
            self.state.right_panel.terminal.fail(
                &session_id,
                crate::right_panel::PtyState::Localized(
                    crate::i18n::LocalizedErrorText::from_strs(
                        copy::INVALID_PTY_SIZE,
                        copy::PTY_RETRY_HINT,
                    ),
                ),
            );
            cx.notify();
            return;
        };
        let context = RequestContext::PtyOpen { session_id };
        self.send_inspector_request(PendingRequestKind::PtyOpen, command, context, cx);
        cx.notify();
    }

    /// 写入终端输入（单次不超过协议上限，由调用方保证切片）。
    pub(super) fn request_write_pty(&mut self, data: String, cx: &mut Context<Self>) {
        let Some(session_id) = self
            .state
            .right_panel
            .terminal
            .active_key()
            .map(str::to_owned)
        else {
            return;
        };
        let Some(pty_id) = self.state.right_panel.terminal.active_pty_id() else {
            return;
        };
        let Some(command) = crate::daemon::inspector::write_pty_command(&pty_id, &data) else {
            return;
        };
        let context = RequestContext::PtyWrite { session_id };
        self.send_inspector_request(PendingRequestKind::PtyWrite, command, context, cx);
    }

    /// 主动关闭终端会话。
    pub(super) fn request_close_pty(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self
            .state
            .right_panel
            .terminal
            .active_key()
            .map(str::to_owned)
        else {
            return;
        };
        let Some(pty_id) = self.state.right_panel.terminal.active_pty_id() else {
            self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(copy::PTY_CLOSE_MISSING),
                Some(crate::i18n::LocalizedSource::from_localized(
                    copy::PTY_OPEN_HINT,
                )),
                cx,
            );
            return;
        };
        let Some(command) = crate::daemon::inspector::close_pty_command(&pty_id) else {
            return;
        };
        self.state.right_panel.terminal.begin_close(&session_id);
        let context = RequestContext::PtyWrite {
            session_id: session_id.clone(),
        };
        self.send_inspector_request(PendingRequestKind::PtyWrite, command, context, cx);
        cx.notify();
    }

    /// 下发终端尺寸（列×行由渲染区像素换算，状态层已去抖）。
    pub(super) fn request_resize_pty(&mut self, columns: u16, rows: u16, cx: &mut Context<Self>) {
        let Some(session_id) = self
            .state
            .right_panel
            .terminal
            .active_key()
            .map(str::to_owned)
        else {
            return;
        };
        let Some(pty_id) = self.state.right_panel.terminal.active_pty_id() else {
            return;
        };
        let Some(command) = crate::daemon::inspector::resize_pty_command(&pty_id, columns, rows)
        else {
            return;
        };
        let context = RequestContext::PtyResize {
            session_id: session_id.clone(),
        };
        match self.send_inspector_request(PendingRequestKind::PtyResize, command, context, cx) {
            Some(request_id) => {
                self.state
                    .right_panel
                    .terminal
                    .set_resize_token(&session_id, request_id);
            }
            None => {
                self.state
                    .right_panel
                    .terminal
                    .fail_resize(&session_id, None);
            }
        }
    }

    /// 读取一次脚本运行详情（只读快照）。
    pub(super) fn request_inspect_script(&mut self, run_id: String, cx: &mut Context<Self>) {
        let command = crate::daemon::inspector::inspect_script_command(&run_id);
        let context = RequestContext::ScriptInspect {
            run_id: run_id.clone(),
        };
        if let Some(request_id) =
            self.send_inspector_request(PendingRequestKind::ScriptInspect, command, context, cx)
        {
            // 令牌必须是 RPC `request_id`；`run_id` 只用于查询与展示。
            self.state.right_panel.scripts.set_inspect_token(request_id);
        }
    }

    /// 终端渲染区测量：换算列×行并派发去抖后的尺寸动作。
    pub(super) fn on_terminal_measured(
        &mut self,
        width: f32,
        height: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let font_px = soxu_ui::theme::typography::current(cx).code_size_px;
        let measured =
            crate::right_panel::terminal::size_for_area_with_font(width, height, font_px);
        // 缓存命中没有第二次预绘制；只对新尺寸派发，近似尺寸由 reducer 死区滤除。
        if !self.state.right_panel.terminal.accepts_input()
            || !self.state.overlay.right_drawer_open() && !self.state.inspector.visible
            || self.pending_terminal_size == Some(measured)
        {
            return;
        }
        self.pending_terminal_size = Some(measured);
        let (columns, rows) = measured;
        self.dispatch_workbench(
            WorkbenchAction::TerminalResize { columns, rows },
            window,
            cx,
        );
    }

    /// 复制终端本地缓冲（不改服务端状态）。
    pub(super) fn copy_terminal_buffer(&mut self, cx: &mut Context<Self>) {
        let Some(session_id) = self
            .state
            .right_panel
            .terminal
            .active_key()
            .map(str::to_owned)
        else {
            return;
        };
        let Some(text) = self.state.right_panel.terminal.copy_text(&session_id) else {
            return;
        };
        if text.is_empty() {
            self.toasts_push_ui(
                ToastLevel::Info,
                crate::i18n::LocalizedSource::from_localized(copy::PTY_BUFFER_EMPTY),
                None,
                cx,
            );
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.toasts_push_ui(
            ToastLevel::Info,
            crate::i18n::LocalizedSource::from_localized(copy::PTY_BUFFER_COPIED),
            None,
            cx,
        );
    }

    /// 粘贴系统剪贴板：按协议 8 KiB 上限切片写入。
    pub(super) fn paste_into_terminal(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.toasts_push_ui(
                ToastLevel::Warning,
                crate::i18n::LocalizedSource::from_localized(copy::CLIPBOARD_EMPTY),
                Some(crate::i18n::LocalizedSource::from_localized(
                    copy::CLIPBOARD_PASTE_HINT,
                )),
                cx,
            );
            return;
        };
        if !self.state.right_panel.terminal.accepts_input() {
            self.toasts_push_ui(
                ToastLevel::Info,
                crate::i18n::LocalizedSource::from_localized(copy::PTY_INPUT_UNAVAILABLE),
                Some(crate::i18n::LocalizedSource::from_localized(
                    copy::PTY_INPUT_UNAVAILABLE_HINT,
                )),
                cx,
            );
            return;
        }
        for chunk in chunk_input(&text, soxu_protocol::PTY_INPUT_CHUNK_MAX_BYTES) {
            self.request_write_pty(chunk, cx);
        }
    }
}

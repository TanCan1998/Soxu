//! 输入舱与时间线事件处理。

use super::*;
use crate::i18n::text::shell as copy;

impl WorkbenchShell {
    pub(super) fn on_composer_event(
        &mut self,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::SubmitQuickChat { text, chips } => {
                self.submit_first_message(text.clone(), chips.clone(), cx);
            }
            ComposerEvent::Submit {
                session_id,
                text,
                chips,
                behavior,
                lifecycle,
                handoff,
                handoff_scope,
            } => {
                if *behavior == ActiveTurnBehavior::Interrupt
                    && *lifecycle == TurnLifecycleState::Running
                {
                    self.begin_interrupt(
                        InterruptRequest {
                            session_id: session_id.clone(),
                            text: text.clone(),
                            chips: chips.clone(),
                            handoff: handoff.clone(),
                            handoff_scope: *handoff_scope,
                        },
                        cx,
                    );
                    return;
                }
                self.send_request_with_context(
                    PendingRequestKind::SubmitTurn,
                    crate::ui::commands::submit_turn(
                        session_id.clone(),
                        text.clone(),
                        chips.clone(),
                        *behavior,
                        handoff.clone(),
                        *handoff_scope,
                    ),
                    Some(RequestContext::SubmitTurn {
                        session_id: session_id.clone(),
                        text: text.clone(),
                        chips: chips.clone(),
                        behavior: *behavior,
                    }),
                    cx,
                );
            }
            ComposerEvent::Stop { session_id } => {
                if self.interrupts.is_pending(session_id) {
                    self.composer.update(cx, |composer, cx| {
                        composer.show_pending_source(
                            crate::i18n::LocalizedSource::from_localized(copy::STOP_WAITING),
                            cx,
                        );
                    });
                    return;
                }
                self.send_request_with_context(
                    PendingRequestKind::StopTurn,
                    crate::ui::commands::stop_turn(session_id.clone()),
                    Some(RequestContext::StopTurn {
                        session_id: session_id.clone(),
                    }),
                    cx,
                );
            }
            ComposerEvent::SwitchPermission {
                session_id,
                previous,
                requested,
                agent_id,
                model_id,
                thinking,
                behavior,
            } => {
                self.send_request_with_context(
                    PendingRequestKind::SwitchSessionCapabilities,
                    crate::ui::commands::switch_session_capabilities(
                        session_id.clone(),
                        agent_id.clone(),
                        model_id.clone(),
                        *requested,
                        *thinking,
                        *behavior,
                    ),
                    Some(RequestContext::PermissionSwitch {
                        session_id: session_id.clone(),
                        requested: *requested,
                        previous: *previous,
                    }),
                    cx,
                );
            }
            ComposerEvent::CancelQueued {
                session_id,
                queue_id,
                index,
                item,
                refill,
            } => {
                self.send_request_with_context(
                    PendingRequestKind::CancelQueuedTurn,
                    crate::ui::commands::cancel_queued_turn(session_id.clone(), queue_id.clone()),
                    Some(RequestContext::CancelQueued {
                        session_id: session_id.clone(),
                        index: *index,
                        item: item.clone(),
                        refill: *refill,
                    }),
                    cx,
                );
            }
            ComposerEvent::PromoteQueued {
                session_id,
                queue_id,
                behavior,
                queue,
            } => {
                self.send_request_with_context(
                    PendingRequestKind::PromoteQueuedTurn,
                    crate::ui::commands::promote_queued_turn(
                        session_id.clone(),
                        queue_id.clone(),
                        *behavior,
                    ),
                    Some(RequestContext::PromoteQueued {
                        session_id: session_id.clone(),
                        queue: queue.clone(),
                    }),
                    cx,
                );
            }
            ComposerEvent::SaveDraft(draft) => {
                // 草稿落盘必须静默成功：不登记在途请求、不弹成功 Toast，避免每次防抖打断输入；
                // 连接不可用时直接丢弃（底栏连接态已明确提示），只会丢失一次防抖快照。
                if let Some(connection) = &self.connection {
                    let _ = connection.request(soxu_protocol::RpcCommand::SaveDraft(draft.clone()));
                }
            }
            ComposerEvent::FocusDiff => {
                self.state.inspector.visible = true;
                // 变更摘要只携带聚合计数（无逐文件载荷）：打开 Diff 页签、
                // 保留当前选择并给焦点；不重复请求已就绪的补丁。
                self.dispatch_workbench(WorkbenchAction::RevealDiff { path: None }, window, cx);
                let viewport = window.viewport_size();
                let plan = WorkbenchGeometry::for_logical_size(
                    viewport.width.as_f32(),
                    viewport.height.as_f32(),
                )
                .plan;
                if rendered(plan.inspector) {
                    self.diff_focus.focus(window, cx);
                } else {
                    self.toasts_push_ui(
                        ToastLevel::Info,
                        crate::i18n::LocalizedSource::from_localized(copy::DIFF_DRAWER_ONLY),
                        Some(crate::i18n::LocalizedSource::from_localized(
                            copy::DIFF_DRAWER_HINT,
                        )),
                        cx,
                    );
                }
                cx.notify();
            }
            ComposerEvent::Notice { message } => {
                let source = crate::i18n::LocalizedSource::from_localized(*message);
                self.composer.update(cx, |composer, cx| {
                    composer.show_notice_source(source.clone(), cx);
                });
                self.toasts_push_ui(ToastLevel::Warning, source, None, cx);
            }
            ComposerEvent::OfflineNotice { message } => {
                self.toasts_push_ui(
                    ToastLevel::Warning,
                    crate::i18n::LocalizedSource::from_localized(*message),
                    None,
                    cx,
                );
            }
        }
    }

    pub(super) fn on_timeline_event(
        &mut self,
        event: &crate::timeline::view::TimelineEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            crate::timeline::view::TimelineEvent::ResolveApproval {
                approval_id,
                action,
                guidance_note,
            } => {
                let Some(approval) = self.runtime.pending_approval(approval_id).cloned() else {
                    let source = crate::i18n::LocalizedSource::from_localized(
                        copy::APPROVAL_ALREADY_HANDLED,
                    );
                    self.timeline.update(cx, |timeline, cx| {
                        timeline.approval_settled_source(approval_id, Some(source.clone()), cx);
                    });
                    self.toasts_push_ui(ToastLevel::Warning, source, None, cx);
                    return;
                };
                let note = match validate_approval_decision(
                    *action,
                    approval.high_risk,
                    approval.allow_session_permitted,
                    guidance_note.as_deref(),
                ) {
                    Ok(note) => note,
                    Err(message) => {
                        let source = crate::i18n::LocalizedSource::from_localized(message);
                        self.timeline.update(cx, |timeline, cx| {
                            timeline.approval_settled_source(approval_id, Some(source.clone()), cx);
                        });
                        self.toasts_push_ui(ToastLevel::Danger, source, None, cx);
                        return;
                    }
                };
                self.send_request_with_context(
                    PendingRequestKind::ResolveApproval,
                    crate::ui::commands::resolve_approval(approval_id.clone(), *action, note),
                    Some(RequestContext::ResolveApproval {
                        approval_id: approval_id.clone(),
                        action: *action,
                        guidance_note: guidance_note.clone(),
                    }),
                    cx,
                );
            }
            crate::timeline::view::TimelineEvent::SubmitAsk {
                request_id,
                answers,
            } => {
                if self.runtime.pending_input(request_id).is_none() {
                    let source = crate::i18n::LocalizedSource::from_localized(
                        copy::QUESTION_ALREADY_HANDLED,
                    );
                    self.timeline.update(cx, |timeline, cx| {
                        timeline.ask_settled_source(request_id, Some(source.clone()), cx);
                    });
                    self.toasts_push_ui(ToastLevel::Warning, source, None, cx);
                    return;
                }
                if answers.is_empty()
                    || answers.iter().any(|answer| {
                        answer.selected_option_ids.is_empty()
                            && answer
                                .custom_note
                                .as_ref()
                                .is_none_or(|note| note.trim().is_empty())
                    })
                {
                    let source = crate::i18n::LocalizedSource::from_localized(
                        copy::QUESTION_ANSWER_REQUIRED,
                    );
                    self.timeline.update(cx, |timeline, cx| {
                        timeline.ask_settled_source(request_id, Some(source.clone()), cx);
                    });
                    self.toasts_push_ui(ToastLevel::Warning, source, None, cx);
                    return;
                }
                self.send_request_with_context(
                    PendingRequestKind::SubmitUserInput,
                    crate::ui::commands::submit_user_input(PendingUserInputAnswer {
                        request_id: request_id.clone(),
                        answers: answers.clone(),
                        submitted_at: Utc::now(),
                    }),
                    Some(RequestContext::SubmitUserInput {
                        request_id: request_id.clone(),
                    }),
                    cx,
                );
            }
            crate::timeline::view::TimelineEvent::PreviewCheckpoint { checkpoint_id } => {
                self.open_checkpoint_preview(checkpoint_id.clone(), window, cx);
            }
            crate::timeline::view::TimelineEvent::CopyToolText { text } => {
                self.copy_text_and_toast(text.clone(), "legacy.shell.tool_content_copied", cx);
            }
            crate::timeline::view::TimelineEvent::CopyCode { text } => {
                // MarkdownView 已写入剪贴板；此处仅补一次幂等写并给出独立代码复制提示。
                self.copy_text_and_toast(text.clone(), "timeline.code_copied", cx);
            }
            crate::timeline::view::TimelineEvent::CopyMessage { text } => {
                self.copy_text_and_toast(text.clone(), "timeline.message_copied", cx);
            }
            crate::timeline::view::TimelineEvent::CopySelection { text } => {
                self.copy_text_and_toast(text.clone(), "timeline.selection_copied", cx);
            }
            crate::timeline::view::TimelineEvent::OpenLink { target } => {
                self.open_markdown_link(target.clone(), window, cx);
            }
            crate::timeline::view::TimelineEvent::ForkSession { checkpoint_id } => {
                match checkpoint_id {
                    Some(checkpoint_id) => {
                        self.open_checkpoint_preview(checkpoint_id.clone(), window, cx);
                    }
                    None => {
                        let source = crate::i18n::LocalizedSource::new("timeline.no_checkpoint");
                        self.toasts_push_ui(ToastLevel::Info, source, None, cx);
                    }
                }
            }
            // Wave C P1-3：选区引用 → 真实写入输入舱草稿（`ComposerView::append_quote`），
            // 与 `CopyToolText`（剪贴板）彻底分离，不再冒充“已复制”。
            crate::timeline::view::TimelineEvent::QuoteSelection { text } => {
                let Some(quoted) = quote_payload(text) else {
                    return;
                };
                let quoted = quoted.to_owned();
                self.composer.update(cx, |composer, cx| {
                    composer.append_quote(&quoted, window, cx);
                });
                self.toasts_push_ui(
                    ToastLevel::Info,
                    crate::i18n::LocalizedSource::from_localized(
                        crate::i18n::timeline_text::QUOTE_INSERTED,
                    ),
                    None,
                    cx,
                );
            }
        }
    }
}

/// 选区引用臂的纯投影：仅非空选区才写入输入舱草稿。
///
/// 拆成纯函数以便在无 GPUI 上下文的单测中验证「空选区不污染草稿」与
/// 「原文（含换行）逐字透传」两条不变量；真正的草稿写入由
/// `ComposerView::append_quote` 负责（其引用块渲染另有用例覆盖）。
pub(super) fn quote_payload(text: &str) -> Option<&str> {
    (!text.trim().is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::quote_payload;

    #[test]
    fn quote_payload_requires_non_blank_selection() {
        assert_eq!(quote_payload(""), None);
        assert_eq!(quote_payload("   \n\t "), None);
        // 原文（含换行与行首空格）逐字透传，不在投影层裁剪。
        let sample = "let x = 1;\n  let y = 2;";
        assert_eq!(quote_payload(sample), Some(sample));
        assert_eq!(quote_payload("  单行引用  "), Some("  单行引用  "));
    }
}

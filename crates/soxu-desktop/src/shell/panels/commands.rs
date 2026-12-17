//! 右栏呈现命令落位（`RightPanelCommand` 的壳层实现）。
//!
//! 只处理右栏自有呈现状态与只读请求；业务副作用仍走 `WorkbenchAction`。

use crate::i18n::right_panel_text as copy;
use crate::right_panel::RightPanelCommand;
use crate::shell::*;
use crate::ui::state::ToastLevel;

impl WorkbenchShell {
    /// 右栏自有的呈现命令落位点（`WAVE-E1-DECISION-1` 批准的零入侵通道）。
    ///
    /// 只处理「右栏呈现状态」：全宽审阅、基准下拉、行级批注与产物选中。
    /// 任何需要业务副作用的事情仍然走 [`WorkbenchAction`]，这里不复制 reducer 逻辑。
    /// `annotation_text` 仅在提交批注时携带输入框正文（由视图就地读取）。
    pub(in crate::shell) fn apply_right_panel_command(
        &mut self,
        command: RightPanelCommand,
        annotation_text: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            RightPanelCommand::ToggleReviewFullWidth => {
                self.state.right_panel.toggle_review_full_width();
                cx.notify();
            }
            RightPanelCommand::SetDiffBaseMenu(open) => {
                self.state.right_panel.diff.base_menu_open = open;
                cx.notify();
            }
            RightPanelCommand::SelectDiffBase(base) => {
                self.state.right_panel.diff.select_base(base);
                let checkpoint = match &self.state.right_panel.diff.base {
                    crate::right_panel::DiffBase::Checkpoint(id) => Some(id.clone()),
                    _ => None,
                };
                // 换基准必须重取：旧清单属于旧基准，不得继续展示。
                self.dispatch_workbench(WorkbenchAction::RetryDiff, window, cx);
                if let Some(from) = checkpoint {
                    // 检查点对比以「最新检查点」为终点；选中项就是最新时改看它到上一检查点。
                    let mut candidates: Vec<(u32, String)> = self
                        .state
                        .right_panel
                        .diff
                        .checkpoints
                        .iter()
                        .map(|candidate| (candidate.turn_index, candidate.id.clone()))
                        .collect();
                    candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.0));
                    let to = candidates
                        .iter()
                        .map(|(_, id)| id.clone())
                        .find(|id| id != &from);
                    if let Some(to) = to {
                        self.request_checkpoint_compare(from, to, cx);
                    }
                }
            }
            RightPanelCommand::ToggleAnnotationDraft(target) => {
                self.state.right_panel.diff.toggle_annotation_target(target);
                cx.notify();
            }
            RightPanelCommand::CommitAnnotationDraft => {
                let text = annotation_text.unwrap_or_default();
                let attached = self.state.right_panel.diff.commit_annotation(text);
                if let Some(annotation) = attached {
                    let anchor = annotation.key.anchor();
                    let formatted = format!("{anchor}\n{}", annotation.text);
                    self.composer.update(cx, |composer, cx| {
                        composer.append_quote(&formatted, window, cx);
                    });
                    self.toasts_push_ui_raw_detail(
                        ToastLevel::Info,
                        crate::i18n::LocalizedSource::from_localized(copy::ANN_CONFIRMED),
                        Some(anchor),
                        cx,
                    );
                }
                self.diff_focus.focus(window, cx);
                cx.notify();
            }
            RightPanelCommand::CancelAnnotationDraft => {
                self.state.right_panel.diff.cancel_annotation();
                self.diff_focus.focus(window, cx);
                cx.notify();
            }
            RightPanelCommand::RemoveAnnotation(key) => {
                self.state.right_panel.diff.remove_annotation(&key);
                cx.notify();
            }
            RightPanelCommand::SelectArtifact(index) => {
                self.state.right_panel.artifact.select(index);
                cx.notify();
            }
            RightPanelCommand::RetryCheckpoints => {
                self.request_checkpoints(cx);
            }
            RightPanelCommand::RetryCheckpointCompare => {
                if let Some((from, to)) = self.state.right_panel.diff.compare_request.clone() {
                    self.request_checkpoint_compare(from, to, cx);
                }
            }
            RightPanelCommand::CopyArtifact => {
                if let Some(body) = self.state.right_panel.artifact.selected_body() {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(body.to_owned()));
                    self.toasts_push_ui(
                        ToastLevel::Info,
                        crate::i18n::LocalizedSource::from_localized(copy::ART_COPIED),
                        None,
                        cx,
                    );
                }
                cx.notify();
            }
        }
    }
}

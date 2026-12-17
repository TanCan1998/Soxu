//! 高危审批卡的默认焦点守卫与合法场景重试（纯状态 + GPUI 帧回调）。

use gpui::{App, Context, FocusHandle, WeakEntity, Window};

use crate::timeline::model::TimelineRowTarget;

use super::TimelineView;

/// 壳层权威焦点上下文快照（每帧由 `WorkbenchShell::flush_runtime_bindings` 同步）。
///
/// 高危审批卡默认取焦前必须检查：上层弹窗/面板/左右抽屉/引导/分诊/调度是否占用前景、
/// 终端是否持焦、输入舱是否处于 IME 组合期。该结构只承载壳层权威状态的派生布尔，
/// 不在时间线内重复维护第二套覆盖层/焦点状态机。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TimelineFocusGuard {
    /// 模态、设置、命令面板、左右抽屉、收件分诊、引导或调度面板正在占用前景。
    pub overlay_blocking: bool,
    /// 受控终端当前持有键盘焦点。
    pub terminal_focused: bool,
    /// 输入舱正处于 IME 组合选词期。
    pub ime_composing: bool,
}

impl TimelineFocusGuard {
    /// 当前是否允许时间线卡片主动领取默认焦点。
    pub const fn allows_auto_focus(self) -> bool {
        !self.overlay_blocking && !self.terminal_focused && !self.ime_composing
    }
}

/// 两帧布局后的最多补试帧数（防止虚拟列表首帧尚未挂载焦点节点时永久放弃）。
const HIGH_RISK_FOCUS_RETRIES: u8 = 3;

impl TimelineView {
    /// 同步壳层权威焦点上下文；上下文变化时仅触发一次重绘，以便高危卡在合法场景恢复后重试取焦。
    pub fn sync_focus_guard(&mut self, guard: TimelineFocusGuard, cx: &mut Context<Self>) {
        if self.focus_guard != guard {
            self.focus_guard = guard;
            cx.notify();
        }
    }

    /// 测试专用：读取卡片内控件的稳定焦点句柄。
    #[cfg(test)]
    pub(crate) fn focus_handle_for_key(&self, key: &str) -> Option<FocusHandle> {
        self.card_focuses.get(key).cloned()
    }

    /// 测试专用：高危审批卡是否已完成默认取焦。
    #[cfg(test)]
    pub(crate) fn approval_focus_attempted_for(&self, approval_id: &str) -> bool {
        self.approval_focus_attempted.contains(approval_id)
    }
}

/// 两帧布局后开始尝试把焦点移到高危审批的「拒绝并指导」按钮。
pub(super) fn schedule_high_risk_focus(
    weak: WeakEntity<TimelineView>,
    focus: FocusHandle,
    approval_id: String,
    window: &mut Window,
) {
    window.on_next_frame(move |window, _cx| {
        let weak = weak.clone();
        let focus = focus.clone();
        let approval_id = approval_id.clone();
        window.on_next_frame(move |window, cx| {
            try_focus_high_risk(
                &weak,
                &focus,
                &approval_id,
                HIGH_RISK_FOCUS_RETRIES,
                window,
                cx,
            );
        });
    });
}

/// 高危审批卡当前是否仍需要自动取焦：未消解、非本地 pending、且壳层上下文允许。
fn high_risk_focus_still_allowed(this: &TimelineView, approval_id: &str) -> bool {
    let unresolved = this.snapshot.rows().iter().any(|row| {
        matches!(
            this.snapshot.target(row.id),
            Some(TimelineRowTarget::Approval(target))
                if target.approval_id == approval_id
                    && target.high_risk
                    && target.audit.is_none()
        )
    });
    let not_pending = !this
        .approval_ui
        .get(approval_id)
        .is_some_and(|state| state.pending);
    unresolved && not_pending && this.focus_guard.allows_auto_focus()
}

/// 在合法场景下尝试聚焦；仅当 `FocusHandle::is_focused` 真正成立后才写入已尝试标记。
///
/// - 若卡片尚未渲染（`is_rendered == false`）或取焦未生效，在剩余补试帧内重试，
///   耗尽后只清理 `pending` 而不消费 `attempted`，待下次合法渲染再试；
/// - 若壳层守卫变为阻塞，直接放弃本次且不消费 `attempted`，守卫恢复时
///   `sync_focus_guard` 会触发重绘并重新调度。
fn try_focus_high_risk(
    weak: &WeakEntity<TimelineView>,
    focus: &FocusHandle,
    approval_id: &str,
    retries: u8,
    window: &mut Window,
    cx: &mut App,
) {
    let still_allowed = weak
        .update(cx, |this, _| {
            let allowed = high_risk_focus_still_allowed(this, approval_id);
            if !allowed {
                this.approval_focus_pending.remove(approval_id);
            }
            allowed
        })
        .unwrap_or(false);
    if !still_allowed {
        return;
    }
    let mut focused = false;
    if focus.is_rendered(window) {
        if !focus.contains_focused(window, cx) {
            focus.focus(window, cx);
        }
        focused = focus.is_focused(window);
    }
    if focused {
        let _ = weak.update(cx, |this, _| {
            this.approval_focus_pending.remove(approval_id);
            this.approval_focus_attempted.insert(approval_id.to_owned());
        });
        return;
    }
    if retries > 0 {
        let weak = weak.clone();
        let focus = focus.clone();
        let approval_id = approval_id.to_owned();
        window.on_next_frame(move |window, cx| {
            try_focus_high_risk(&weak, &focus, &approval_id, retries - 1, window, cx);
        });
    } else {
        let _ = weak.update(cx, |this, _| {
            this.approval_focus_pending.remove(approval_id);
        });
    }
}

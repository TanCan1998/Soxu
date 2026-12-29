//! 挂耳待发队列条（`MultiQueueBar`）的渲染与队列动作接线。
//!
//! 视觉契约（`pages/02` §2.1）：较主输入舱左右内缩 `12px`，无全黄外框，仅细边框与
//! 输入舱上沿无缝衔接；控制钮 `28×28px` 纯图标（`soxu_ui::Icon`），并保留 `44px`
//! 触控热区语义。动作全部走真实 RPC（提级 / 回填 / 撤回），协议未提供者保持禁用。

use gpui::{Div, ElementId, ParentElement, SharedString, Styled, div, prelude::*, px};
use soxu_protocol::{ActiveTurnBehavior, QueuedMessageItem};
use soxu_ui::Icon;
use soxu_ui::components::TooltipExt;

use super::controls::button_shell;
use super::keys::activate_control;
use super::{ComposerEvent, ComposerView};
use crate::composer::spec;
use crate::composer::{hsla_transparent, queue, with_alpha};
use crate::i18n::composer_text as copy;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};

impl ComposerView {
    /// 队列条整体：标题行 + 每条的摘要与图标动作行。
    pub(crate) fn queue_bar(
        &mut self,
        session_id: &str,
        queue_items: &[QueuedMessageItem],
        supports_live_steer: bool,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let mut bar = div()
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_1_PX))
            .rounded(px(radius::RADIUS_MD_PX))
            .bg(palette.surface_card_muted)
            .border_1()
            .border_color(palette.border_subtle)
            .px(px(spacing::SPACE_2_PX))
            .py(px(spacing::SPACE_1_5_PX))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(spacing::SPACE_2_PX))
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(spacing::SPACE_1_PX))
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(palette.text_secondary)
                            .child(
                                Icon::ListPlus.render(spec::INLINE_ICON_PX, palette.text_secondary),
                            )
                            .child(queue::title(queue_items.len())),
                    )
                    .child(
                        div()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(palette.text_tertiary)
                            .child(copy::QUEUE_PROTOCOL_NOTE),
                    ),
            );

        for (index, item) in queue_items.iter().enumerate() {
            bar = bar.child(self.queue_row(
                session_id,
                index,
                item,
                supports_live_steer,
                palette,
                cx,
            ));
        }
        bar
    }

    fn queue_row(
        &mut self,
        session_id: &str,
        index: usize,
        item: &QueuedMessageItem,
        supports_live_steer: bool,
        palette: &Palette,
        cx: &mut gpui::Context<Self>,
    ) -> Div {
        let queue_id = item.queue_id.clone();
        let preview = queue::preview(&item.text);
        let mut actions = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(queue::QUEUE_CONTROL_GAP_PX))
            .flex_shrink_0();

        for action in queue::actions(supports_live_steer) {
            let focus_key = format!("queue-{:?}:{queue_id}", action.kind);
            let focus = self.focus_for(focus_key, cx);
            let session_owned = session_id.to_owned();
            let queue_owned = queue_id.clone();
            // 无障碍文案只由 `button_shell` 的 `aria_label` 承载；按钮是固定方盒，
            // 内部**只放图标**，否则中文标签会溢出 28×28 方框造成叠字（P2-3 回归点）。
            let debug_id = format!("queue-action:{queue_id}:{:?}", action.kind);
            let tooltip: SharedString = action.label.into();
            let element = button_shell(
                ElementId::Name(SharedString::from(format!(
                    "queue-{:?}:{queue_id}",
                    action.kind
                ))),
                action.label,
                action.enabled,
                palette,
            )
            .h(px(queue::QUEUE_CONTROL_PX))
            .w(px(queue::QUEUE_CONTROL_PX))
            .px(px(spacing::SPACE_HALF_PX))
            .debug_selector(move || debug_id.clone())
            .with_tooltip(tooltip)
            .child(action.icon.render(
                spec::INLINE_ICON_PX,
                if action.enabled {
                    palette.text_secondary
                } else {
                    palette.action_disabled_fg
                },
            ));
            let element = match action.kind {
                crate::composer::QueueActionKind::Promote => {
                    element.border_color(with_alpha(palette.semantic_running, 0.32))
                }
                crate::composer::QueueActionKind::Withdraw => {
                    element.border_color(with_alpha(palette.semantic_danger, 0.28))
                }
                _ => element.border_color(hsla_transparent()),
            };
            actions = actions.child(activate_control(
                element,
                action.enabled,
                500 + index,
                &focus,
                palette,
                cx,
                move |this, _window, cx| match action.kind {
                    crate::composer::QueueActionKind::Refill => {
                        this.cancel_queued(&session_owned, &queue_owned, true, cx);
                    }
                    crate::composer::QueueActionKind::Withdraw => {
                        this.cancel_queued(&session_owned, &queue_owned, false, cx);
                    }
                    crate::composer::QueueActionKind::Promote => {
                        this.promote_queued(&session_owned, &queue_owned, cx);
                    }
                    _ => {}
                },
            ));
        }

        let row_selector = format!("queue-row:{queue_id}");
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .h(px(queue::QUEUE_ROW_HEIGHT_PX))
            .debug_selector(move || row_selector.clone())
            .px(px(spacing::SPACE_1_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .border_1()
            .border_color(palette.border_hairline)
            .bg(palette.surface_card)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_secondary)
                    .child(SharedString::from(preview)),
            )
            .child(actions)
    }

    /// 取消排队项；`refill` 为真时先回填编辑器再撤回。
    pub(crate) fn cancel_queued(
        &mut self,
        session_id: &str,
        queue_id: &str,
        refill: bool,
        cx: &mut gpui::Context<Self>,
    ) {
        let queued = self.sessions.get(session_id).and_then(|session| {
            session
                .queue
                .iter()
                .position(|item| item.queue_id == queue_id)
                .map(|index| (index, session.queue[index].clone()))
        });
        let Some((index, item)) = queued else {
            return;
        };
        if let Some(session) = self.sessions.get_mut(session_id) {
            session.queue.remove(index);
        }
        self.set_inline_status_source(
            true,
            crate::i18n::LocalizedSource::from_localized(copy::STATUS_WITHDRAW_REQUESTED),
            cx,
        );
        cx.emit(ComposerEvent::CancelQueued {
            session_id: session_id.to_owned(),
            queue_id: queue_id.to_owned(),
            index,
            item,
            refill,
        });
        cx.notify();
    }

    /// 把排队项提级为热纠偏注入（无热注入能力的代理已禁用该按钮）。
    pub(crate) fn promote_queued(
        &mut self,
        session_id: &str,
        queue_id: &str,
        cx: &mut gpui::Context<Self>,
    ) {
        let Some(session) = self.sessions.get(session_id) else {
            return;
        };
        let Some(item) = session
            .queue
            .iter()
            .find(|item| item.queue_id == queue_id)
            .cloned()
        else {
            return;
        };
        let queue = session.queue.clone();
        if let Some(session) = self.sessions.get_mut(session_id) {
            session
                .queue
                .retain(|queued| queued.queue_id != item.queue_id);
        }
        cx.emit(ComposerEvent::PromoteQueued {
            session_id: session_id.to_owned(),
            queue_id: queue_id.to_owned(),
            behavior: ActiveTurnBehavior::Steer,
            queue,
        });
        cx.notify();
    }
}

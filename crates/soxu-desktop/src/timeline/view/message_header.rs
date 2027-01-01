//! 时间线消息头：品牌图标、悬停操作簇、时间戳渲染与右键上下文菜单。

use chrono::{DateTime, Utc};
use gpui::prelude::*;
use gpui::{
    AnyElement, Context, IntoElement, MouseButton, Pixels, Point, SharedString, Window, div, px,
};
use soxu_protocol::TimestampFormatMode;
use soxu_ui::TypographyExt;
use soxu_ui::assets::{BrandIcon, Icon};
use soxu_ui::components::TooltipExt;
use soxu_ui::popup::MenuItem;

use crate::composer::brand_for;
use crate::i18n::LocalizedStr;
use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::spacing;
use crate::timeline::model::{RowId, TimelineRowKind, TimelineRowTarget};
use crate::timeline::timestamp::{RowTimestamps, format_timestamp};

use super::widgets::{activate, tab_focus};
use super::{TimelineEvent, TimelineView};

pub(super) use super::context_menu::context_menu_overlay;

/// 消息头悬停操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MessageAction {
    Copy,
    Quote,
    Fork,
    JumpCheckpoint,
}

impl TimelineView {
    /// 写入偏好中的时间戳格式；变化时通知重绘。
    pub fn set_timestamp_format(&mut self, mode: TimestampFormatMode, cx: &mut Context<Self>) {
        if self.extras.timestamp_format != mode {
            self.extras.timestamp_format = mode;
            cx.notify();
        }
    }

    /// 写入行时间戳与相对时间基准；变化时通知重绘。
    pub fn set_timestamps(
        &mut self,
        timestamps: RowTimestamps,
        now: DateTime<Utc>,
        cx: &mut Context<Self>,
    ) {
        if self.extras.timestamps != timestamps {
            self.extras.timestamps = timestamps;
            self.extras.timestamp_now = now;
            cx.notify();
        }
    }

    /// 当前时间戳格式（测试与诊断用）。
    pub fn timestamp_format(&self) -> TimestampFormatMode {
        self.extras.timestamp_format
    }

    /// 某行按当前偏好渲染的完整时间戳文案。
    pub fn formatted_timestamp(&self, row_id: RowId) -> Option<String> {
        self.extras.timestamps.get(&row_id).map(|time| {
            format_timestamp(
                *time,
                self.extras.timestamp_now,
                self.extras.timestamp_format,
            )
        })
    }

    /// 代理标识/标题 → 品牌矢量（未知品牌回落 `bot` 结构图标）。
    pub(super) fn agent_mark(&self, title: &str, palette: &Palette) -> AnyElement {
        let key = title.trim().to_lowercase();
        let brand = match key.as_str() {
            "claude" | "claude code" => Some(BrandIcon::Claude),
            "codex" | "codex cli" => Some(BrandIcon::Codex),
            "pi" => Some(BrandIcon::Pi),
            "agy" | "antigravity" => Some(BrandIcon::Agy),
            "opencode" => Some(BrandIcon::OpenCode),
            "copilot" | "github copilot" => Some(BrandIcon::Copilot),
            "qwen" | "qwen code" => Some(BrandIcon::Qwen),
            _ => brand_for(&key),
        };
        match brand {
            Some(brand) => brand.render(14.0).into_any_element(),
            None => Icon::Bot
                .render(14.0, palette.text_secondary)
                .into_any_element(),
        }
    }

    /// 行所属轮次关联的检查点标识（没有则返回 `None`）。
    pub fn checkpoint_for_row(&self, row_id: RowId) -> Option<String> {
        let rows = self.snapshot.rows();
        let index = rows.iter().position(|row| row.id == row_id)?;
        let turns = self.snapshot.turns();
        let turn = turns
            .iter()
            .rev()
            .find(|turn| turn.first_row <= index)
            .or_else(|| turns.first())?;
        let end = turns
            .iter()
            .find(|candidate| candidate.first_row > turn.first_row)
            .map_or(rows.len(), |candidate| candidate.first_row);
        rows[turn.first_row..end]
            .iter()
            .find_map(|row| match self.snapshot.target(row.id) {
                Some(TimelineRowTarget::Checkpoint { checkpoint_id }) => {
                    Some(checkpoint_id.clone())
                }
                _ => None,
            })
    }

    /// 消息行可复制的纯文本。
    pub fn message_text(&self, row_id: RowId) -> Option<String> {
        let row = self.snapshot.rows().iter().find(|row| row.id == row_id)?;
        match row.kind {
            TimelineRowKind::AssistantMessage => {
                let body = row.subtitle.clone().unwrap_or_default();
                let blocks = soxu_ui::markdown::parse(&body);
                Some(soxu_ui::markdown::markdown_plain_text(&blocks))
            }
            TimelineRowKind::UserMessage => Some(row.title.clone()),
            _ => row.subtitle.clone().or_else(|| Some(row.title.clone())),
        }
    }

    /// 打开消息右键上下文菜单（指针位置或键盘锚点）。
    pub(super) fn open_context_menu(
        &mut self,
        row_id: RowId,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let restore = window.focused(cx);
        self.extras.context_menu = Some(super::extras::ContextMenuTarget { row_id, position });
        let entities = self.extras.entities(cx);
        let popup = entities.popup.clone();
        let menu = entities.menu.clone();
        popup.update(cx, |popup, cx| {
            popup.open_at(None, restore, cx);
        });
        // 接入进程级单活互斥：打开消息右键菜单时关闭其他非父子浮层。
        soxu_ui::popup::activate_popover(cx, &popup);
        menu.update(cx, |state, _| {
            state.reset(&[
                MenuItem::entry(("timeline-ctx-reset", 0usize), ""),
                MenuItem::entry(("timeline-ctx-reset", 1usize), ""),
                MenuItem::entry(("timeline-ctx-reset", 2usize), ""),
            ]);
        });
        cx.notify();
    }

    /// 键盘 `Shift+F10` 锚点：优先使用该行实测边界，否则回退到画布安全区域。
    fn keyboard_anchor(&self, row_id: RowId) -> Point<Pixels> {
        self.extras
            .message_bounds
            .get(&row_id)
            .map(|bounds| {
                gpui::point(
                    bounds.origin.x + px(spacing::SPACE_6_PX),
                    bounds.origin.y + px(spacing::SPACE_3_PX),
                )
            })
            .unwrap_or_else(|| gpui::point(px(spacing::SPACE_8_PX), px(spacing::SPACE_8_PX)))
    }

    /// 执行右键/悬停操作：统一关闭浮层并发出事件。
    pub(super) fn dispatch_message_action(
        &mut self,
        row_id: RowId,
        action: MessageAction,
        cx: &mut Context<Self>,
    ) {
        // 只开始退场，保留渲染目标直到 `PopupSurface` 完成退场并 `finish_close` 还焦。
        if let Some(entities) = self.extras.context_entities.as_ref() {
            let popup = entities.popup.clone();
            popup.update(cx, |popup, cx| popup.begin_close(cx));
        }
        match action {
            MessageAction::Copy => {
                if let Some(text) = self.message_text(row_id) {
                    cx.emit(TimelineEvent::CopyMessage { text });
                }
            }
            MessageAction::Quote => {
                if let Some(text) = self.message_text(row_id) {
                    cx.emit(TimelineEvent::QuoteSelection { text });
                }
            }
            MessageAction::Fork => {
                cx.emit(TimelineEvent::ForkSession {
                    checkpoint_id: self.checkpoint_for_row(row_id),
                });
            }
            MessageAction::JumpCheckpoint => {
                if let Some(checkpoint_id) = self.checkpoint_for_row(row_id) {
                    cx.emit(TimelineEvent::PreviewCheckpoint { checkpoint_id });
                }
            }
        }
        cx.notify();
    }

    /// 更新消息行实测边界（`Shift+F10` 定位用）。
    pub(super) fn record_message_bounds(&mut self, row_id: RowId, bounds: gpui::Bounds<Pixels>) {
        self.extras.message_bounds.insert(row_id, bounds);
    }

    /// 键盘 `Shift+F10` 入口。
    pub(super) fn open_context_menu_by_keyboard(
        &mut self,
        row_id: RowId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let anchor = self.keyboard_anchor(row_id);
        self.open_context_menu(row_id, anchor, window, cx);
    }
}

/// 悬停操作簇：复制全文 / 分叉会话 / 跳检查点，随分组悬停渐进揭示。
pub(super) fn header_actions(
    view: &mut TimelineView,
    row_id: RowId,
    palette: &Palette,
    cx: &mut Context<TimelineView>,
) -> impl IntoElement {
    let has_checkpoint = view.checkpoint_for_row(row_id).is_some();
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_HALF_PX))
        .child(action_button(
            view,
            palette,
            cx,
            ActionButtonSpec {
                row_id,
                order: 0,
                icon: Icon::Copy,
                label: LocalizedStr::new("timeline.copy_full"),
                enabled: true,
                action: MessageAction::Copy,
            },
        ))
        .child(action_button(
            view,
            palette,
            cx,
            ActionButtonSpec {
                row_id,
                order: 1,
                icon: Icon::GitFork,
                label: LocalizedStr::new("timeline.fork_session"),
                enabled: true,
                action: MessageAction::Fork,
            },
        ))
        .child(action_button(
            view,
            palette,
            cx,
            ActionButtonSpec {
                row_id,
                order: 2,
                icon: Icon::GitCommitHorizontal,
                label: LocalizedStr::new("timeline.jump_checkpoint"),
                enabled: has_checkpoint,
                action: MessageAction::JumpCheckpoint,
            },
        ))
}

/// 消息头操作按钮的参数配置（收敛长参数列表，避免 `too_many_arguments`）。
struct ActionButtonSpec {
    row_id: RowId,
    order: usize,
    icon: Icon,
    label: LocalizedStr,
    enabled: bool,
    action: MessageAction,
}

fn action_button(
    view: &mut TimelineView,
    palette: &Palette,
    cx: &mut Context<TimelineView>,
    spec: ActionButtonSpec,
) -> impl IntoElement {
    let ActionButtonSpec {
        row_id,
        order,
        icon,
        label,
        enabled,
        action,
    } = spec;
    let focus = view.focus_for(&format!("msg-action:{row_id}:{order}"), cx);
    let tracked = tab_focus(&focus, 0, enabled);
    let label_text: SharedString = label.to_string().into();
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let focus_ring = palette.border_focus_ring;
    let color = if enabled {
        palette.text_tertiary
    } else {
        palette.action_disabled_fg
    };
    let button = div()
        .id(SharedString::from(format!(
            "timeline-msg-action-{row_id}-{order}"
        )))
        .debug_selector(move || format!("timeline-msg-action-{row_id}-{order}"))
        .role(gpui::Role::Button)
        .aria_label(label_text.clone())
        .track_focus(&tracked)
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(crate::theme::tokens::radius::RADIUS_XS_PX))
        .px(px(spacing::SPACE_1_PX))
        .h(px(spacing::SPACE_6_PX))
        .border_1()
        .border_color(gpui::transparent_black())
        .when(enabled, move |button| {
            button
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
                .active(move |style| style.bg(pressed_bg))
        })
        .focus_visible(move |style| style.border_color(focus_ring))
        .with_tooltip(label_text)
        .child(icon.render(14.0, color));
    if !enabled {
        return button;
    }
    activate(button, cx, move |this, _window, cx| {
        this.dispatch_message_action(row_id, action, cx);
    })
}

/// 渲染助手消息头：代理图标 + 作者 + 时间戳 + 悬停操作簇。
pub(super) fn assistant_header(
    view: &mut TimelineView,
    row_id: RowId,
    title: &str,
    group: SharedString,
    window: &Window,
    palette: &Palette,
    cx: &mut Context<TimelineView>,
) -> gpui::Div {
    let mark = view.agent_mark(title, palette);
    let timestamp = view.formatted_timestamp(row_id);
    // 操作簇内任一按钮持焦时显影：绝不把键盘 Tab 焦点留在隐藏的 `opacity(0)` 元素上。
    let actions_focused = (0..3).any(|order| {
        view.focus_for(&format!("msg-action:{row_id}:{order}"), cx)
            .is_focused(window)
    });
    let typography = soxu_ui::theme::typography::current(cx);
    let actions = header_actions(view, row_id, palette, cx);
    let group_for_hover = group.clone();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .w_full()
        .min_w_0()
        .h(px(crate::timeline::model::ASSISTANT_HEADER_HEIGHT_PX))
        .gap(px(spacing::SPACE_2_PX))
        .text_meta(palette, &typography)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .min_w_0()
                .flex_1()
                .child(
                    div()
                        .flex_none()
                        .debug_selector(|| "timeline-agent-mark".into())
                        .child(mark),
                )
                .child(div().min_w_0().truncate().child(title.to_owned())),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .flex_none()
                .when_some(timestamp, |header, text| {
                    header.child(
                        div()
                            .debug_selector(move || format!("timeline-msg-time:{row_id}"))
                            .text_meta(palette, &typography)
                            .child(text),
                    )
                })
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(spacing::SPACE_HALF_PX))
                        .opacity(if actions_focused { 1.0 } else { 0.0 })
                        .group_hover(group_for_hover, |style| style.opacity(1.0))
                        .child(actions),
                ),
        )
}

/// 消息行通用右键/键盘入口包装。
impl TimelineView {
    pub(super) fn message_row_wrapper(
        &mut self,
        row_id: RowId,
        _palette: &Palette,
        cx: &mut Context<TimelineView>,
        base: gpui::Div,
    ) -> gpui::Stateful<gpui::Div> {
        let group: SharedString = format!("timeline-msg-{row_id}").into();
        let focus = self.focus_for(&format!("message-row:{row_id}"), cx);
        let tracked = tab_focus(&focus, 0, true);
        let weak = cx.weak_entity();
        base.id(group.clone())
            .debug_selector(move || format!("timeline-msg-row-{row_id}"))
            .group(group)
            .relative()
            .track_focus(&tracked)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &gpui::MouseDownEvent, window, cx| {
                    this.open_context_menu(row_id, event.position, window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_key_down(
                cx.listener(move |this, event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "f10" && event.keystroke.modifiers.shift {
                        this.open_context_menu_by_keyboard(row_id, window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .child(soxu_ui::measure::PrepaintMeasure::new(
                move |bounds, _, cx| {
                    let _ = weak.update(cx, |this, _| this.record_message_bounds(row_id, bounds));
                },
            ))
    }
}

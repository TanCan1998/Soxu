//! 左栏树行渲染与工作区异常恢复卡（从 `sidebar_rows.rs` 拆分为渲染与菜单两模块）。

use gpui::{
    AnyElement, App, IntoElement, ParentElement, SharedString, Styled, WeakEntity, div, prelude::*,
    px,
};
use soxu_ui::components::{
    Badge, BadgeSize, BadgeTone, Button, ButtonSize, ButtonVariant, IconButton, TreeRow,
    TreeRowDensity, TreeTone,
};
use soxu_ui::keynav::{ActivationExt, KeyStop};
use soxu_ui::{Icon, TypographyExt, rhythm};

use crate::modals::ModalKind;
use crate::shell::chrome::ChromeActions;
use crate::theme::gpui_colors::Palette;
use crate::tokens::radius;
use crate::ui::state::{Density, WorkbenchAction};
use crate::ui::tabs::TabStatus;
use crate::ui::tree::{SidebarRow, SidebarRowKind};

use super::SidebarView;
use super::sidebar_menu::{RECOVERY_DIAG, RECOVERY_STATUS, menu_items};

fn tree_tone(status: TabStatus) -> TreeTone {
    match status {
        TabStatus::Running => TreeTone::Running,
        TabStatus::NeedsInput => TreeTone::Attention,
        TabStatus::Failed => TreeTone::Failed,
        TabStatus::Attention => TreeTone::Done,
        TabStatus::Idle => TreeTone::Neutral,
    }
}

fn row_leading_icon(kind: &SidebarRowKind) -> Option<Icon> {
    match kind {
        SidebarRowKind::QuickChatGroup => Some(Icon::MessageSquare),
        SidebarRowKind::Project { .. } => Some(Icon::Folder),
        SidebarRowKind::Workspace { .. } | SidebarRowKind::ArchivedWorkspace { .. } => {
            Some(Icon::GitBranch)
        }
        SidebarRowKind::QuickChat { .. }
        | SidebarRowKind::ArchivedQuickChat { .. }
        | SidebarRowKind::ArchivedSession { .. } => Some(Icon::MessageSquare),
        SidebarRowKind::ArchivedGroup => Some(Icon::Archive),
        SidebarRowKind::Empty { .. } => None,
    }
}

fn tree_density(density: Density) -> TreeRowDensity {
    match density {
        Density::Compact => TreeRowDensity::Compact,
        Density::Comfortable => TreeRowDensity::Comfortable,
    }
}

fn click_action(row: &SidebarRow) -> Option<WorkbenchAction> {
    match &row.kind {
        SidebarRowKind::QuickChatGroup => {
            Some(WorkbenchAction::ToggleTreeNode("quick-chat".into()))
        }
        SidebarRowKind::ArchivedGroup => Some(WorkbenchAction::ToggleTreeNode("archived".into())),
        SidebarRowKind::Project { project_id } => Some(WorkbenchAction::ToggleTreeNode(format!(
            "project:{project_id}"
        ))),
        SidebarRowKind::Workspace { workspace_id, .. } => {
            Some(WorkbenchAction::ActivateWorkspace(workspace_id.clone()))
        }
        SidebarRowKind::QuickChat { chat_id } => {
            Some(WorkbenchAction::ActivateSession(chat_id.clone()))
        }
        SidebarRowKind::ArchivedWorkspace { workspace_id } => {
            Some(WorkbenchAction::SetWorkspaceArchived {
                workspace_id: workspace_id.clone(),
                archived: false,
            })
        }
        SidebarRowKind::ArchivedQuickChat { chat_id } => Some(WorkbenchAction::SetArchived {
            target: soxu_protocol::SessionTarget::QuickChat {
                chat_id: chat_id.clone(),
            },
            archived: false,
        }),
        SidebarRowKind::ArchivedSession { session_id } => {
            Some(WorkbenchAction::SetSessionArchived {
                session_id: session_id.clone(),
                archived: false,
            })
        }
        SidebarRowKind::Empty { .. } => None,
    }
}

fn archive_action_for_row(row: &SidebarRow) -> Option<WorkbenchAction> {
    match &row.kind {
        SidebarRowKind::QuickChat { chat_id } => Some(WorkbenchAction::SetArchived {
            target: soxu_protocol::SessionTarget::QuickChat {
                chat_id: chat_id.clone(),
            },
            archived: true,
        }),
        SidebarRowKind::Workspace { workspace_id, .. } => {
            Some(WorkbenchAction::SetWorkspaceArchived {
                workspace_id: workspace_id.clone(),
                archived: true,
            })
        }
        _ => None,
    }
}

/// 渲染一行树节点及其异常恢复卡（若处于异常/失败态）。
pub(super) fn render_row(
    row: &SidebarRow,
    actions: &ChromeActions,
    weak: &WeakEntity<SidebarView>,
    density: Density,
    pinned: bool,
    palette: &Palette,
    cx: &App,
) -> Vec<AnyElement> {
    let row_selector = row.id();
    let Some(action) = click_action(row) else {
        return vec![
            div()
                .debug_selector(|| format!("sidebar-row:{row_selector}"))
                .child(
                    TreeRow::new(SharedString::from(row_selector), row.label.clone())
                        .density(tree_density(density))
                        .disabled(true)
                        .muted(true)
                        .on_click(|_, _| {}),
                )
                .into_any_element(),
        ];
    };
    if matches!(row.kind, SidebarRowKind::QuickChatGroup) {
        return vec![
            div()
                .debug_selector(|| format!("sidebar-row:{row_selector}"))
                .child(
                    div()
                        .id(SharedString::from(row.id()))
                        .debug_selector(|| format!("tree-row:{}", row.id()))
                        .flex()
                        .items_center()
                        .gap(px(rhythm::GAP_INNER_PX))
                        .min_h(px(rhythm::NAV_ROW_MIN_HEIGHT_PX))
                        .px(px(rhythm::GAP_CARD_PX))
                        .rounded(px(radius::RADIUS_SM_PX))
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .key_stop(palette.border_focus_ring)
                        .role(gpui::Role::TreeItem)
                        .aria_label(row.label.clone())
                        .aria_expanded(row.expanded)
                        .cursor_pointer()
                        .hover(|style| style.bg(palette.interaction_hover))
                        .on_activate(actions.control(action))
                        .child(
                            if row.expanded {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            }
                            .render(14.0, palette.text_tertiary),
                        )
                        .child(Icon::MessageSquare.render(16.0, palette.text_tertiary))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_meta_app(palette, cx)
                                .child(row.label.clone()),
                        )
                        .children(row.badge.map(|count| {
                            Badge::new(count.to_string(), BadgeTone::Neutral)
                                .size(BadgeSize::Compact)
                        })),
                )
                .into_any_element(),
        ];
    }
    let mut tree = TreeRow::new(SharedString::from(row_selector.clone()), row.label.clone())
        .depth(if pinned { 0 } else { usize::from(row.depth) })
        .density(tree_density(density))
        .tone(tree_tone(row.status))
        .selected(row.active)
        .on_click(actions.control(action));
    if row.expandable {
        tree = tree.expanded(row.expanded);
    }
    if let Some(icon) = row_leading_icon(&row.kind) {
        tree = tree.leading(icon);
    }
    if let Some(intent) = row.intent.as_ref() {
        tree = tree.intent(intent.clone());
    } else if let Some(subtitle) = row.subtitle.as_ref() {
        tree = tree.subtitle(subtitle.clone());
    }
    if let Some(count) = row.badge {
        tree = tree
            .trailing(Badge::new(count.to_string(), BadgeTone::Accent).size(BadgeSize::Compact));
    }
    if let Some(action) = archive_action_for_row(row) {
        let archive_id = SharedString::from(format!("row-archive:{}", row.id()));
        let handler = actions.control(action);
        tree = tree.reveal_trailing(move |focus| {
            IconButton::new(archive_id, Icon::X, crate::i18n::text::shell::ARCHIVE_LABEL)
                .focus(focus)
                .on_click(handler)
                .into_any_element()
        });
    }
    if !menu_items(row, pinned, None).is_empty() {
        let weak_ctx = weak.clone();
        let row_ctx = row.clone();
        tree = tree.on_context_menu(move |position, window, cx| {
            let restore = window.focused(cx);
            let _ = weak_ctx.update(cx, |view, cx| {
                view.open_context_menu(row_ctx.clone(), pinned, position, restore, cx);
            });
        });
    }
    vec![
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .debug_selector(|| format!("sidebar-row:{}", row.id()))
                    .child(tree),
            )
            .children(recovery_card(row, actions, palette, cx))
            .into_any_element(),
    ]
}

fn recovery_card(
    row: &SidebarRow,
    actions: &ChromeActions,
    palette: &Palette,
    cx: &App,
) -> Option<AnyElement> {
    if !row.needs_recovery && row.status != TabStatus::Failed {
        return None;
    }
    let row_id = row.id();
    let reason = row
        .recovery_reason
        .clone()
        .filter(|reason| !reason.trim().is_empty())
        .unwrap_or_else(|| RECOVERY_STATUS.to_owned());
    let card_id = format!("workspace-recovery-card:{row_id}");
    let retry_slot = format!("workspace-recovery-retry:{row_id}");
    let diag_slot = format!("workspace-recovery-diag:{row_id}");
    let retry_id = SharedString::from(format!("recovery-retry:{row_id}"));
    let diag_id = SharedString::from(format!("recovery-diag:{row_id}"));
    Some(
        div()
            .debug_selector(move || card_id.clone())
            .flex()
            .flex_col()
            .gap(px(rhythm::GAP_INNER_PX))
            .mx(px(rhythm::GAP_TIGHT_PX))
            .p(px(rhythm::GAP_CARD_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .bg(palette.surface_card)
            .border_1()
            .border_color(palette.semantic_danger)
            .child(
                div()
                    .text_meta_app(palette, cx)
                    .text_color(palette.semantic_danger)
                    .child(reason),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(rhythm::GAP_INNER_PX))
                    .child(
                        div().debug_selector(move || retry_slot.clone()).child(
                            Button::new(retry_id, crate::i18n::text::shell::RECONNECT)
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Md)
                                .on_click(actions.control(WorkbenchAction::ReconnectDaemon)),
                        ),
                    )
                    .child(
                        div().debug_selector(move || diag_slot.clone()).child(
                            Button::new(diag_id, RECOVERY_DIAG)
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Md)
                                .on_click(
                                    actions
                                        .control(WorkbenchAction::OpenModal(ModalKind::Inspector)),
                                ),
                        ),
                    ),
            )
            .into_any_element(),
    )
}

/// 供侧栏列表渲染已置顶分区标题的样式。
pub(super) fn pinned_header(palette: &Palette, count: usize, cx: &App) -> gpui::Div {
    div()
        .debug_selector(|| "sidebar-pinned-header".into())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(rhythm::GAP_INNER_PX))
        .px(px(rhythm::GAP_INNER_PX))
        .py(px(rhythm::GAP_TIGHT_PX))
        .text_meta_app(palette, cx)
        .child(crate::i18n::tr("sidebar.pinned"))
        .child(Badge::new(count.to_string(), BadgeTone::Neutral).size(BadgeSize::Compact))
}

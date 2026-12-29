use super::ChromeActions;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{motion, radius, sizing, spacing, typography};
use crate::ui::state::{Density, WorkbenchAction};
use crate::ui::status::{status_color, status_dot};
use crate::ui::tree::{SidebarRow, SidebarRowKind};
use gpui::{
    App, AppContext, Context, Div, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, prelude::*, px, uniform_list,
};
use soxu_ui::Icon;
use soxu_ui::components::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, Collapsible, CollapsibleState, IconButton,
};
use soxu_ui::motion::{FrameClock, WidthTween};
use std::time::{Duration, Instant};

#[derive(Default, PartialEq)]
pub(in crate::shell) struct SidebarInbox {
    pub(in crate::shell) entries: Option<Vec<(String, String)>>,
    pub(in crate::shell) pending_count: usize,
}

pub(in crate::shell) struct SidebarView {
    actions: ChromeActions,
    rows: std::rc::Rc<[SidebarRow]>,
    density: Density,
    palette: Palette,
    import_history_open: bool,
    inbox: SidebarInbox,
    archive: Entity<CollapsibleState>,
}

impl SidebarView {
    pub(in crate::shell) fn new(
        actions: ChromeActions,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            actions,
            rows: Default::default(),
            density: Density::default(),
            palette,
            import_history_open: false,
            inbox: SidebarInbox::default(),
            archive: cx.new(|_| CollapsibleState::new()),
        }
    }

    #[cfg(test)]
    pub(in crate::shell) fn displayed_palette(&self) -> Palette {
        self.palette
    }

    pub(in crate::shell) fn sync(
        &mut self,
        rows: &[SidebarRow],
        density: Density,
        palette: Palette,
        import_history_open: bool,
        inbox: SidebarInbox,
        cx: &mut Context<Self>,
    ) {
        if self.rows.as_ref() != rows
            || self.density != density
            || self.palette != palette
            || self.import_history_open != import_history_open
            || self.inbox != inbox
        {
            self.import_history_open = import_history_open;
            self.inbox = inbox;
            if self.rows.as_ref() != rows {
                self.rows = std::rc::Rc::from(rows);
            }
            self.density = density;
            self.palette = palette;
            cx.notify();
        }
    }
}

impl Render for SidebarView {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(_cx.entity_id());
        let palette = self.palette;
        let density = self.density;
        let rows = self.rows.clone();
        let actions = self.actions.clone();
        let archived_at = rows
            .iter()
            .position(|row| matches!(row.kind, SidebarRowKind::ArchivedGroup));
        let list = uniform_list(
            "sidebar-project-tree",
            archived_at.unwrap_or(rows.len()),
            move |range, _, _| {
                rows.get(range)
                    .into_iter()
                    .flatten()
                    .map(|row| sidebar_row(row, density, &palette, &actions))
                    .collect()
            },
        )
        .flex_1()
        .min_h_0()
        .min_w_0();
        div()
            .debug_selector(|| "sidebar-view".into())
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(palette.surface_sidebar)
            .border_r_1()
            .border_color(palette.border_hairline)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(sizing::TITLEBAR_HEIGHT_PX))
                    .px(px(spacing::SPACE_3_PX))
                    .text_size(px(typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_tertiary)
                    .child(crate::i18n::text::shell::SIDEBAR_TITLE)
                    .child(
                        IconButton::new(
                            "sidebar-new",
                            Icon::Plus,
                            crate::i18n::text::NEW_QUICK_CHAT,
                        )
                        .on_click(self.actions.control(WorkbenchAction::CreateQuickChat)),
                    ),
            )
            .child(
                // 顶部操作区与下方会话树之间保留 8px 呼吸间距，避免紧贴列表第一行。
                div()
                    .flex()
                    .flex_col()
                    .gap(px(spacing::SPACE_1_PX))
                    .px(px(spacing::SPACE_2_PX))
                    .pb(px(spacing::SPACE_2_PX))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(spacing::SPACE_2_PX))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Button::new(
                                        "sidebar-inbox",
                                        crate::i18n::text::shell::INBOX_LABEL,
                                    )
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .align_left()
                                    .full_width()
                                    .leading(Icon::Inbox)
                                    .on_click(self.actions.control(WorkbenchAction::ToggleInbox)),
                                ),
                            )
                            .children((self.inbox.pending_count > 0).then(|| {
                                Badge::new(self.inbox.pending_count.to_string(), BadgeTone::Warning)
                            })),
                    )
                    .child(
                        Button::new(
                            "sidebar-open-workspace",
                            crate::i18n::text::shell::SIDEBAR_OPEN_WORKSPACE,
                        )
                        .variant(ButtonVariant::Secondary)
                        .size(ButtonSize::Sm)
                        .align_left()
                        .full_width()
                        .leading(Icon::Plus)
                        .on_click(self.actions.control(WorkbenchAction::OpenWorkspace)),
                    ),
            )
            .when_some(self.inbox.entries.as_ref(), |column, entries| {
                column.child(
                    div()
                        .id("sidebar-inbox-items")
                        .max_h(px(sizing::TITLEBAR_HEIGHT_PX * 3.0))
                        .overflow_y_scroll()
                        .children(entries.iter().enumerate().map(|(index, (session, title))| {
                            Button::new(("inbox-entry", index), title.clone())
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Sm)
                                .align_left()
                                .full_width()
                                .on_click(
                                    self.actions
                                        .control(WorkbenchAction::ActivateSession(session.clone())),
                                )
                        })),
                )
            })
            .child(list)
            .children(archived_at.and_then(|index| {
                let archived = self.rows.get(index)?;
                let items = self.rows.get(index + 1..)?;
                let actions = self.actions.clone();
                Some(
                    Collapsible::new("sidebar-archived", archived.label.clone(), &self.archive)
                        .icon(Icon::Archive)
                        .open(archived.expanded)
                        .on_toggle(move |_, window, cx| {
                            actions.send(
                                WorkbenchAction::ToggleTreeNode("archived".to_owned()),
                                window,
                                cx,
                            )
                        })
                        .content(
                            div()
                                .id("sidebar-archived-items")
                                .max_h(px(sizing::TITLEBAR_HEIGHT_PX * 3.0))
                                .overflow_y_scroll()
                                .children(
                                    items.iter().map(|row| {
                                        sidebar_row(row, density, &palette, &self.actions)
                                    }),
                                ),
                        ),
                )
            }))
            .child(
                div()
                    .flex_none()
                    .px(px(spacing::SPACE_2_PX))
                    .pb(px(spacing::SPACE_2_PX))
                    .child(
                        Button::new(
                            "sidebar-import-history",
                            crate::i18n::text::shell::IMPORT_HISTORY,
                        )
                        .variant(ButtonVariant::Ghost)
                        .size(ButtonSize::Sm)
                        .align_left()
                        .full_width()
                        .leading(Icon::History)
                        .on_click(self.actions.control(WorkbenchAction::ToggleImportHistory)),
                    ),
            )
            .when(self.import_history_open, |column| {
                column.child(
                    div()
                        .debug_selector(|| "sidebar-import-empty".into())
                        .flex_none()
                        .mx(px(spacing::SPACE_2_PX))
                        .mb(px(spacing::SPACE_2_PX))
                        .p(px(spacing::SPACE_2_PX))
                        .rounded(px(radius::RADIUS_SM_PX))
                        .border_1()
                        .border_color(palette.border_subtle)
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_tertiary)
                        .child(crate::i18n::text::IMPORT_EMPTY),
                )
            })
    }
}

fn sidebar_row(
    row: &SidebarRow,
    density: Density,
    palette: &Palette,
    actions: &ChromeActions,
) -> gpui::AnyElement {
    let action = match &row.kind {
        SidebarRowKind::QuickChatGroup => WorkbenchAction::ToggleTreeNode("quick-chat".into()),
        SidebarRowKind::ArchivedGroup => WorkbenchAction::ToggleTreeNode("archived".into()),
        SidebarRowKind::Project { project_id } => {
            WorkbenchAction::ToggleTreeNode(format!("project:{project_id}"))
        }
        SidebarRowKind::Workspace { workspace_id, .. } => {
            WorkbenchAction::ActivateWorkspace(workspace_id.clone())
        }
        SidebarRowKind::QuickChat { chat_id } => WorkbenchAction::ActivateSession(chat_id.clone()),
        SidebarRowKind::ArchivedWorkspace { workspace_id } => {
            WorkbenchAction::SetWorkspaceArchived {
                workspace_id: workspace_id.clone(),
                archived: false,
            }
        }
        SidebarRowKind::ArchivedQuickChat { chat_id } => WorkbenchAction::SetArchived {
            target: soxu_protocol::SessionTarget::QuickChat {
                chat_id: chat_id.clone(),
            },
            archived: false,
        },
        SidebarRowKind::ArchivedSession { session_id } => WorkbenchAction::SetSessionArchived {
            session_id: session_id.clone(),
            archived: false,
        },
        SidebarRowKind::Empty { .. } => {
            return div()
                .h(px(density.row_height()))
                .px(px(spacing::SPACE_2_PX))
                .text_color(palette.text_tertiary)
                .child(row.label.clone())
                .into_any_element();
        }
    };
    let archive_action = match &row.kind {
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
    };
    let mut button = Button::new(SharedString::from(row.id()), row.label.clone())
        .variant(if row.active {
            ButtonVariant::Secondary
        } else {
            ButtonVariant::Ghost
        })
        // 行高 32/36px：匹配紧凑档 28px 并左对齐撑满，不再把 40px 居中按钮塞进行内裁切。
        .size(ButtonSize::Sm)
        .align_left()
        .full_width()
        .on_click(actions.control(action));
    if row.expandable {
        button = button.leading(if row.expanded {
            Icon::ChevronDown
        } else {
            Icon::ChevronRight
        });
    }
    div()
        .debug_selector(|| format!("sidebar-row:{}", row.id()))
        .h(px(density.row_height()))
        .flex()
        .items_center()
        .gap(px(spacing::SPACE_1_PX))
        .pl(px(if row.depth == 0 {
            spacing::SPACE_2_PX
        } else {
            spacing::SPACE_4_PX
        }))
        .child(status_dot(status_color(row.status, palette), row.active))
        .child(div().flex_1().min_w_0().overflow_hidden().child(button))
        .children(
            row.badge
                .map(|count| Badge::new(count.to_string(), BadgeTone::Accent)),
        )
        .children(archive_action.map(|action| {
            IconButton::new(
                SharedString::from(format!("row-archive:{}", row.id())),
                Icon::X,
                crate::i18n::text::shell::ARCHIVE_LABEL,
            )
            .on_click(actions.control(action))
        }))
        .into_any_element()
}

pub(in crate::shell) struct PanelSlide {
    width: WidthTween,
    target: f32,
    clock: FrameClock,
}

impl PanelSlide {
    pub(in crate::shell) fn new(width: f32) -> Self {
        Self {
            width: Self::settled_width(width, Instant::now()),
            target: width,
            clock: FrameClock::default(),
        }
    }

    fn settled_width(width: f32, now: Instant) -> WidthTween {
        WidthTween::new(width, Duration::from_millis(motion::PANEL_DURATION_MS), now)
    }

    pub(in crate::shell) fn advance(
        &mut self,
        target: f32,
        immediate: bool,
        window: &Window,
        cx: &App,
    ) -> f32 {
        let now = cx.background_executor().now();
        if self.target != target {
            self.target = target;
            self.width.retarget(target, now);
            self.clock.lease(now);
        }
        let width = self.width.width(now, false);
        if !immediate && (width - target).abs() > 0.01 && self.clock.tick(now, window, cx) {
            return width;
        }
        self.clock.release();
        self.width = Self::settled_width(target, now);
        target
    }
}

pub(in crate::shell) struct SidebarSlide {
    slide: PanelSlide,
}

impl SidebarSlide {
    pub(in crate::shell) fn new(
        width: f32,
        _palette: Palette,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self {
        Self {
            slide: PanelSlide::new(width),
        }
    }

    pub(in crate::shell) fn render(
        &mut self,
        tree: &Entity<SidebarView>,
        target: f32,
        content_width: f32,
        reduced: bool,
        window: &Window,
        cx: &mut App,
    ) -> Option<Div> {
        let width = self.slide.advance(target, reduced, window, cx);
        if width <= 0.01 && target == 0.0 {
            return None;
        }
        let mut fixed = div().w(px(content_width)).h_full().flex_none();
        // GPUI 裁剪掩码随过渡变化，恒宽保持文本布局的宽度，静止后才复用缓存。
        Some(
            div()
                .relative()
                .overflow_hidden()
                .w(px(width))
                .h_full()
                .flex_none()
                .child(tree.clone().cached(fixed.style().clone())),
        )
    }
}

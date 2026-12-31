use super::ChromeActions;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{motion, sizing, spacing};
use crate::ui::state::{Density, WorkbenchAction};
use crate::ui::tree::{SidebarRow, SidebarRowKind};
use gpui::{
    AnyElement, App, Context, Div, Entity, IntoElement, ParentElement, Render, Styled,
    Subscription, Window, div, prelude::*, px,
};
use soxu_ui::components::{
    Badge, BadgeSize, BadgeTone, Button, ButtonSize, ButtonVariant, Collapsible, CollapsibleState,
    IconButton,
};
use soxu_ui::motion::{FrameClock, WidthTween};
use soxu_ui::popup::{MenuState, PopupState};
use soxu_ui::{Icon, TypographyExt, rhythm};
use std::time::{Duration, Instant};

#[path = "sidebar_menu.rs"]
mod sidebar_menu;
#[path = "sidebar_rows.rs"]
mod sidebar_rows;
use sidebar_menu::{SidebarMenuTarget, workspace_id};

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
    inbox: SidebarInbox,
    archive: Entity<CollapsibleState>,
    popup: Entity<PopupState>,
    menu_state: Entity<MenuState>,
    menu_target: Option<SidebarMenuTarget>,
    forget_reasons: std::collections::BTreeMap<String, Option<crate::i18n::MsgKey>>,
    pinned: Vec<SidebarRow>,
    _popup_sub: Subscription,
}

fn row_is_pinned(row: &SidebarRow, pinned_ids: &std::collections::BTreeSet<String>) -> bool {
    workspace_id(row).is_some_and(|id| pinned_ids.contains(id))
}

/// 侧栏面板底色：窄窗口抽屉形态使用与右抽屉同源的不透明等效实色，
/// 宽屏并排停靠保持原有材质表面（Solid 为实色侧栏，毛玻璃为半透明外框）。
pub(crate) fn sidebar_surface(palette: Palette, drawer_mode: bool) -> gpui::Hsla {
    if drawer_mode {
        palette.drawer_surface()
    } else {
        palette.surface_sidebar
    }
}

impl SidebarView {
    pub(in crate::shell) fn new(
        actions: ChromeActions,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Self {
        let popup = cx.new(PopupState::new);
        let popup_sub = cx.observe(&popup, |_, _, cx| cx.notify());
        Self {
            actions,
            rows: Default::default(),
            density: Density::default(),
            palette,
            inbox: SidebarInbox::default(),
            archive: cx.new(|_| CollapsibleState::new()),
            popup,
            menu_state: cx.new(|_| MenuState::new()),
            menu_target: None,
            forget_reasons: Default::default(),
            pinned: Vec::new(),
            _popup_sub: popup_sub,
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
        inbox: SidebarInbox,
        cx: &mut Context<Self>,
    ) {
        if self.rows.as_ref() != rows
            || self.density != density
            || self.palette != palette
            || self.inbox != inbox
        {
            self.inbox = inbox;
            if self.rows.as_ref() != rows {
                self.rows = std::rc::Rc::from(rows);
                self.sync_pinned(rows);
                self.close_context_menu(cx);
            }
            self.density = density;
            self.palette = palette;
            cx.notify();
        }
    }
}

impl SidebarView {
    fn header_bar(&self, palette: Palette) -> impl IntoElement {
        // 眉标计数只反映现有分组：快速对话数量 + 项目数量，折叠时保持稳定。
        let count = self
            .rows
            .iter()
            .map(|row| match row.kind {
                SidebarRowKind::QuickChatGroup => row.badge.unwrap_or(0) as usize,
                SidebarRowKind::Project { .. } => 1,
                _ => 0,
            })
            .sum::<usize>();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(spacing::SPACE_2_PX))
            .h(px(sizing::TITLEBAR_HEIGHT_PX))
            .pl(px(spacing::SPACE_3_PX))
            .pr(px(spacing::SPACE_2_PX))
            .text_meta_default(&palette)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(crate::i18n::text::shell::SIDEBAR_TITLE),
            )
            .child(Badge::new(count.to_string(), BadgeTone::Neutral).size(BadgeSize::Compact))
            .child(
                div().flex_none().child(
                    IconButton::new("sidebar-new", Icon::Plus, crate::i18n::text::NEW_QUICK_CHAT)
                        .on_click(self.actions.control(WorkbenchAction::CreateQuickChat)),
                ),
            )
    }

    fn top_actions(&self, palette: Palette) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(rhythm::GAP_INNER_PX))
            .px(px(rhythm::GAP_INNER_PX))
            .pt(px(rhythm::GAP_CARD_PX))
            .child(
                Button::new(
                    "sidebar-open-workspace",
                    crate::i18n::text::shell::SIDEBAR_OPEN_WORKSPACE,
                )
                .variant(ButtonVariant::Secondary)
                .size(ButtonSize::Nav)
                .bordered(palette.border_subtle)
                .align_left()
                .full_width()
                .leading(Icon::Plus)
                .on_click(self.actions.control(WorkbenchAction::OpenWorkspace)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(rhythm::GAP_INNER_PX))
                    .min_h(px(rhythm::NAV_ROW_MIN_HEIGHT_PX))
                    .child(
                        div().flex_1().min_w_0().child(
                            Button::new("sidebar-inbox", crate::i18n::text::shell::INBOX_LABEL)
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Nav)
                                .align_left()
                                .full_width()
                                .leading(Icon::Inbox)
                                .on_click(self.actions.control(WorkbenchAction::ToggleInbox)),
                        ),
                    )
                    .children((self.inbox.pending_count > 0).then(|| {
                        Badge::new(self.inbox.pending_count.to_string(), BadgeTone::Warning)
                            .size(BadgeSize::Compact)
                    })),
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
    }

    fn build_tree_list(
        &self,
        palette: Palette,
        density: Density,
        weak: &gpui::WeakEntity<Self>,
    ) -> gpui::Stateful<Div> {
        let rows = self.rows.clone();
        let actions = self.actions.clone();
        let pinned_rows = self.pinned.clone();
        let archived_at = rows
            .iter()
            .position(|row| matches!(row.kind, SidebarRowKind::ArchivedGroup));
        let pinned_ids: std::collections::BTreeSet<String> = pinned_rows
            .iter()
            .filter_map(workspace_id)
            .map(str::to_owned)
            .collect();
        let primary_rows: Vec<AnyElement> = rows
            .iter()
            .take(archived_at.unwrap_or(rows.len()))
            .filter(|row| !row_is_pinned(row, &pinned_ids))
            .flat_map(|row| sidebar_rows::render_row(row, &actions, weak, density, false, &palette))
            .collect();
        let mut list_children: Vec<AnyElement> = Vec::new();
        if !pinned_rows.is_empty() {
            list_children
                .push(sidebar_rows::pinned_header(&palette, pinned_rows.len()).into_any_element());
            for row in &pinned_rows {
                list_children.extend(sidebar_rows::render_row(
                    row, &actions, weak, density, true, &palette,
                ));
            }
        }
        list_children.extend(primary_rows);
        div()
            .id("sidebar-project-tree")
            .debug_selector(|| "sidebar-project-tree".into())
            .flex()
            .flex_col()
            .gap(px(rhythm::GAP_TIGHT_PX))
            .flex_1()
            .min_h_0()
            .min_w_0()
            .px(px(spacing::SPACE_1_PX))
            .overflow_y_scroll()
            .children(list_children)
    }

    fn archived_section(
        &self,
        index: usize,
        weak: &gpui::WeakEntity<Self>,
        density: Density,
        palette: Palette,
    ) -> Option<Div> {
        let archived = self.rows.get(index)?;
        let items = self.rows.get(index + 1..)?;
        let actions = self.actions.clone();
        let toggle_actions = actions.clone();
        Some(
            div()
                .debug_selector(|| "sidebar-archived-toggle".into())
                .child(
                    Collapsible::new("sidebar-archived", archived.label.clone(), &self.archive)
                        .icon(Icon::Archive)
                        .open(archived.expanded)
                        .on_toggle(move |_, window, cx| {
                            toggle_actions.send(
                                WorkbenchAction::ToggleTreeNode("archived".to_owned()),
                                window,
                                cx,
                            )
                        })
                        .content(
                            div()
                                .id("sidebar-archived-items")
                                .flex()
                                .flex_col()
                                .gap(px(rhythm::GAP_TIGHT_PX))
                                .max_h(px(sizing::TITLEBAR_HEIGHT_PX * 3.0))
                                .overflow_y_scroll()
                                .children(items.iter().flat_map(|row| {
                                    sidebar_rows::render_row(
                                        row, &actions, weak, density, false, &palette,
                                    )
                                })),
                        ),
                ),
        )
    }
}

impl Render for SidebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        soxu_ui::redraw::drawing(cx.entity_id());
        let palette = self.palette;
        let drawer_mode =
            crate::layout::LayoutPlan::for_width(window.viewport_size().width.as_f32()).sidebar
                == crate::layout::PanelVisibility::Drawer;
        let density = self.density;
        let weak = cx.weak_entity();
        let archived_at = self
            .rows
            .iter()
            .position(|row| matches!(row.kind, SidebarRowKind::ArchivedGroup));
        let list = self.build_tree_list(palette, density, &weak);
        let archived_section =
            archived_at.and_then(|index| self.archived_section(index, &weak, density, palette));
        self.clear_closed_menu_target(cx);
        let context_menu = (self.menu_visible(cx) && self.menu_target.is_some())
            .then(|| {
                let target = self.menu_target.clone()?;
                Some(sidebar_menu::render_context_menu(
                    &target,
                    &self.popup,
                    &self.menu_state,
                    &self.actions,
                    &weak,
                ))
            })
            .flatten();
        div()
            .debug_selector(|| "sidebar-view".into())
            .flex()
            .flex_col()
            .size_full()
            .min_h_0()
            .bg(sidebar_surface(palette, drawer_mode))
            .border_r_1()
            .border_color(palette.border_hairline)
            .child(self.top_actions(palette))
            .child(
                div()
                    .flex_none()
                    .mt(px(rhythm::GAP_SECTION_PX))
                    .child(self.header_bar(palette)),
            )
            .child(list)
            .when(archived_section.is_some() || !drawer_mode, |column| {
                column.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(px(rhythm::GAP_TIGHT_PX))
                        .mt(px(rhythm::GAP_SECTION_PX))
                        .pt(px(rhythm::GAP_INNER_PX))
                        .px(px(rhythm::GAP_INNER_PX))
                        .pb(px(rhythm::GAP_TIGHT_PX))
                        .border_t_1()
                        .border_color(palette.border_hairline)
                        .children(archived_section)
                        .when(!drawer_mode, |footer| {
                            footer.child(
                                div()
                                    .debug_selector(|| "sidebar-import-history".into())
                                    .min_h(px(rhythm::NAV_ROW_MIN_HEIGHT_PX))
                                    .child(
                                        Button::new(
                                            "sidebar-import-history",
                                            crate::i18n::text::shell::IMPORT_HISTORY,
                                        )
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Nav)
                                        .align_left()
                                        .full_width()
                                        .leading(Icon::History)
                                        .on_click(self.actions.open_import_history()),
                                    ),
                            )
                        }),
                )
            })
            .when_some(context_menu, |root, menu| root.child(menu))
    }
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

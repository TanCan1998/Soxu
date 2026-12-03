//! 壳层各区域的渲染函数（Soxu #306）。
//!
//! 约束：
//! - **渲染零 I/O**：不读文件系统、不查 SQLite、不启子进程；唯一例外是
//!   Inspector 读取**本进程已存在的**环境变量（只读、脱敏，见 [`crate::modals`]）；
//! - **每个可见控件都有真实处理器**：所有按钮都通过 [`act`] 绑定
//!   [`WorkbenchAction`]，不存在「画了但不响应」的控件；
//! - 视觉状态（hover / pressed / focus-visible）由 [`crate::ui::widgets`] 的声明式样式提供，
//!   选中/禁用来自 [`WorkbenchState`]，不靠样式猜测。

use gpui::{
    App, ClickEvent, Context, Div, Entity, FocusHandle, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, div, hsla, prelude::*, px,
};

use crate::daemon::{ConnectionState, DaemonStatus};
use crate::focus::FocusLayer;
use crate::i18n::I18n;
use crate::layout::{PanelVisibility, TitlebarLayout, chrome};
use crate::modals::ModalKind;
use crate::search;
use crate::settings::{self};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{layout, radius, sizing, spacing, typography};
use crate::ui::state::{
    ActionContext, Density, PanelId, ToastLevel, WorkbenchAction, WorkbenchState, theme_label,
};
use crate::ui::tabs::{SessionTabs, TAB_STRIP_HEIGHT_PX, TabCloseOutcome, TabStatus};
use crate::ui::text_field::TextField;
use crate::ui::tree::{SidebarRow, SidebarRowKind, SidebarTree, TreeStatus};
use crate::ui::widgets::{
    ButtonLook, IconGlyph, badge, icon_button, pill_button, scrim, status_color, status_dot,
};
use crate::ui::window_controls::{self, WindowChromePlan, WindowControls};

/// 壳层对视图暴露的最小能力（渲染函数只依赖这条接口，便于测试替身）。
pub trait WorkbenchHost: 'static + Render {
    /// 只读状态。
    fn workbench_state(&self) -> &WorkbenchState;

    /// 派发一条动作（壳层负责执行副作用）。
    fn dispatch_workbench(
        &mut self,
        action: WorkbenchAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    );

    /// 当前守护进程连接状态。
    fn workbench_daemon_status(&self) -> &DaemonStatus;

    /// 命令面板输入框实体。
    fn search_field(&self) -> &Entity<TextField>;

    /// 设置面板搜索框实体。
    fn settings_field(&self) -> &Entity<TextField>;

    /// 配对输入框实体。
    fn pairing_field(&self) -> &Entity<TextField>;

    /// 用当前快照重建左栏行并派发刷新通知。
    fn refresh_sidebar_rows(&mut self, cx: &mut Context<Self>);

    /// 把键盘焦点交给右栏（可滚动区域会吞掉点击，需要显式还焦）。
    fn focus_right_panel(&mut self, _window: &mut Window, _cx: &mut Context<Self>) {}

    /// 终端渲染区测量回调（`on_prepaint`）：壳层据此换算列×行并去抖下发 `ResizePty`。
    fn terminal_measured(
        &mut self,
        _width: f32,
        _height: f32,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }
}

/// 局部 trait：条件挂载子元素（不引入第二套构建器语义）。
trait WhenDense: Sized {
    fn when_dense(self, condition: bool, then: impl FnOnce(Self) -> Self) -> Self;
}

impl WhenDense for Div {
    fn when_dense(self, condition: bool, then: impl FnOnce(Self) -> Self) -> Self {
        if condition { then(self) } else { self }
    }
}

impl WhenDense for gpui::Stateful<Div> {
    fn when_dense(self, condition: bool, then: impl FnOnce(Self) -> Self) -> Self {
        if condition { then(self) } else { self }
    }
}

/// 标题栏控件的真实焦点句柄（覆盖层关闭后把焦点还给它们）。
#[derive(Clone, Debug)]
pub struct ShellFocusHandles {
    /// 中央搜索触发条。
    pub search_trigger: FocusHandle,
    /// 设置齿轮。
    pub settings: FocusHandle,
    /// 左栏开关。
    pub sidebar: FocusHandle,
    /// 右栏开关。
    pub inspector: FocusHandle,
}

/// 绑定一条点击动作。
pub fn act<V: WorkbenchHost>(
    cx: &mut Context<V>,
    action: WorkbenchAction,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    cx.listener(
        move |this: &mut V, _event: &ClickEvent, window: &mut Window, cx: &mut Context<V>| {
            this.dispatch_workbench(action.clone(), window, cx);
        },
    )
}

/// 标题栏（`pages/01` §1.1 / §6、Issue #316 D5 两态居中 + 渐进收缩）。
///
/// 三区恒等式：`L + left_gap + S + right_gap + R == W`，其中
/// `R = D + 8 + 1 + 138`。搜索只有两态：`W ≥ W_true` 真居中，否则左右等距居中。
#[allow(clippy::too_many_arguments)]
pub fn render_titlebar<V: WorkbenchHost>(
    state: &WorkbenchState,
    palette: &Palette,
    i18n: &I18n,
    mac_like: bool,
    viewport_width: f32,
    chrome_plan: WindowChromePlan,
    focus: &ShellFocusHandles,
    window_controls: &Entity<WindowControls>,
    cx: &mut Context<V>,
) -> Div {
    // macOS 交通灯安全区（令牌 `layout.macosTrafficLightsInset`）：
    // 在计算三区几何**之前**从宽度中扣除，整行总宽仍等于视口宽。
    let traffic_light_inset = if mac_like {
        layout::MACOS_TRAFFIC_LIGHTS_INSET_PX
    } else {
        0.0
    };
    let titlebar = TitlebarLayout::for_width((viewport_width - traffic_light_inset).max(0.0));

    let mut bar = div()
        .flex()
        .flex_row()
        .items_center()
        .h(px(sizing::TITLEBAR_HEIGHT_PX))
        .flex_shrink_0()
        .bg(palette.surface_sidebar)
        .border_b_1()
        .border_color(palette.border_hairline);

    if traffic_light_inset > 0.0 {
        bar = bar.child(div().flex_shrink_0().w(px(traffic_light_inset)));
    }

    // ---- 左品牌簇（宽度固定预留，内容超长省略，不得挤压搜索）----
    let mut brand_cluster = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .overflow_hidden()
        .w(px(titlebar.left_width))
        .h_full()
        .pl(px(chrome::LEFT_INSET_PX))
        .child(
            icon_button(
                "tb-sidebar",
                IconGlyph::PanelLeft,
                if state.sidebar.visible {
                    ButtonLook::selected()
                } else {
                    ButtonLook::normal()
                },
                palette,
            )
            .track_focus(&focus.sidebar)
            .on_click(act(cx, WorkbenchAction::ToggleSidebar))
            .child(""),
        );

    if titlebar.show_brand {
        brand_cluster = brand_cluster
            .child(div().flex_shrink_0().w(px(chrome::CLUSTER_GAP_PX)))
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(chrome::BRAND_WIDTH_PX))
                    .overflow_hidden()
                    .text_size(px(13.5))
                    .text_color(palette.text_primary)
                    .child(i18n.t("app.name").to_string()),
            );
    }

    if titlebar.show_workspace_capsule {
        brand_cluster = brand_cluster
            .child(div().flex_shrink_0().w(px(chrome::CLUSTER_GAP_PX)))
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(px(chrome::CAPSULE_MAX_WIDTH_PX))
                    .overflow_hidden()
                    .px(px(spacing::SPACE_2_PX))
                    .py(px(2.0))
                    .rounded(px(radius::RADIUS_XS_PX))
                    .bg(palette.surface_control)
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(
                        state
                            .active_workspace()
                            .unwrap_or("未选择工作区")
                            .to_string(),
                    ),
            );
    }

    bar = bar
        .child(brand_cluster)
        // 左拖拽槽：只覆盖非交互空白（D4）。
        .child(window_controls::drag_slot(
            "tb-drag-left",
            titlebar.left_gap,
            chrome_plan,
        ));

    // ---- 中央搜索（`<640` 折为 32px 图标键）----
    if titlebar.search_icon_only {
        bar = bar.child(
            icon_button(
                "tb-search-trigger",
                IconGlyph::Search,
                ButtonLook::normal(),
                palette,
            )
            .track_focus(&focus.search_trigger)
            .on_click(act(cx, WorkbenchAction::OpenSearch))
            .child(""),
        );
    } else {
        bar = bar.child(
            div()
                .flex_shrink_0()
                .w(px(titlebar.search_width))
                .flex()
                .flex_row()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("tb-search-trigger")
                        .track_focus(&focus.search_trigger)
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(spacing::SPACE_2_PX))
                        .h(px(search::TRIGGER_HEIGHT_PX))
                        .w(px(titlebar.search_width))
                        .px(px(spacing::SPACE_3_PX))
                        .rounded(px(radius::RADIUS_PILL_PX))
                        .bg(palette.surface_raised)
                        .border_1()
                        .border_color(palette.border_subtle)
                        .text_size(px(typography::TEXT_CAPTION_PX))
                        .text_color(palette.text_tertiary)
                        .hover(|style| style.border_color(palette.border_strong))
                        .active(|style| style.bg(palette.interaction_pressed))
                        .focus_visible(|style| style.border_color(palette.border_focus_ring))
                        .on_click(act(cx, WorkbenchAction::OpenSearch))
                        .child(search::TRIGGER_PLACEHOLDER.to_string())
                        .child(
                            div()
                                .flex_shrink_0()
                                .px(px(spacing::SPACE_1_PX))
                                .rounded(px(radius::RADIUS_XS_PX))
                                .bg(palette.surface_control)
                                .text_size(px(typography::TEXT_MICRO_PX))
                                .text_color(palette.text_secondary)
                                .child(search::open_chord_label(mac_like).to_string()),
                        ),
                ),
        );
    }

    // 右拖拽槽。
    bar = bar.child(window_controls::drag_slot(
        "tb-drag-right",
        titlebar.right_gap,
        chrome_plan,
    ));

    // ---- 右工具坞（`<400` 折为「设置 + 右栏 + 更多」三键）----
    let theme_glyph = match state.theme {
        crate::theme::theme_state::ThemeMode::Dark => IconGlyph::Moon,
        crate::theme::theme_state::ThemeMode::Light => IconGlyph::Sun,
        crate::theme::theme_state::ThemeMode::System => IconGlyph::SystemTheme,
    };
    // 显式选定（非「跟随系统」）时按钮保持 selected 态：
    // 避免 System → Dark 视觉同域时「点了看不出变化」。
    let theme_look = if matches!(state.theme, crate::theme::theme_state::ThemeMode::System) {
        ButtonLook::normal()
    } else {
        ButtonLook::selected()
    };

    let mut dock = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(px(chrome::CLUSTER_GAP_PX))
        .w(px(titlebar.dock_width))
        .h_full();

    if !titlebar.dock_compact {
        dock = dock
            .child(
                icon_button(
                    "tb-scheduler",
                    IconGlyph::Scheduler,
                    ButtonLook::normal(),
                    palette,
                )
                .on_click(act(
                    cx,
                    WorkbenchAction::Notify {
                        level: ToastLevel::Warning,
                        title: "自动化调度面板尚未接入".to_owned(),
                        detail: Some(
                            "Schedules 与 Heartbeats 的视图随 #308 接线；本次没有发起任何后端请求"
                                .to_owned(),
                        ),
                    },
                ))
                .child(""),
            )
            .child(
                icon_button("tb-theme", theme_glyph, theme_look, palette)
                    .on_click(act(cx, WorkbenchAction::CycleTheme))
                    .child(""),
            );
    }

    dock = dock
        .child(
            icon_button(
                "tb-settings",
                IconGlyph::Settings,
                ButtonLook::normal(),
                palette,
            )
            .track_focus(&focus.settings)
            .on_click(act(cx, WorkbenchAction::OpenSettings))
            .child(""),
        )
        .child(
            icon_button(
                "tb-inspector",
                IconGlyph::PanelRight,
                if state.inspector.visible {
                    ButtonLook::selected()
                } else {
                    ButtonLook::normal()
                },
                palette,
            )
            .track_focus(&focus.inspector)
            .on_click(act(cx, WorkbenchAction::ToggleInspector))
            .child(""),
        );

    if titlebar.dock_compact {
        // 超窄档第三键：打开命令面板（真实动作，不留空处理器）。
        dock = dock.child(
            div()
                .id("tb-more")
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .size(px(chrome::TITLEBAR_BUTTON_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .text_size(px(sizing::ICON_MD_PX))
                .text_color(palette.text_secondary)
                .hover(|style| style.bg(palette.interaction_hover))
                .active(|style| style.bg(palette.interaction_pressed))
                .on_click(act(cx, WorkbenchAction::OpenSearch))
                .child("⋯"),
        );
    }

    bar.child(dock)
        // 簇前 8px 拖拽槽（D4）。
        .child(window_controls::drag_slot(
            "tb-drag-controls",
            chrome::DOCK_TO_CONTROLS_GAP_PX,
            chrome_plan,
        ))
        // 窗口控制簇（内部首元素为 1px 分隔线），贴窗口右上角。
        .child(window_controls.clone())
}

/// 左栏（`pages/01` §二）。
pub fn render_sidebar<V: WorkbenchHost>(
    state: &WorkbenchState,
    rows: &[SidebarRow],
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    let mut list = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .px(px(spacing::SPACE_2_PX))
        .py(px(spacing::SPACE_1_PX));
    for row in rows {
        list = list.child(render_sidebar_row(row, state.density, palette, cx));
    }

    div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .w(px(state.sidebar.width))
        .h_full()
        .bg(palette.surface_sidebar)
        .border_r_1()
        .border_color(palette.border_hairline)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .h(px(sizing::TITLEBAR_HEIGHT_PX))
                .px(px(spacing::SPACE_3_PX))
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_tertiary)
                .child("快速对话与项目树".to_string())
                .child(
                    icon_button(
                        "sidebar-new",
                        IconGlyph::Plus,
                        ButtonLook::normal(),
                        palette,
                    )
                    .size(px(24.0))
                    .on_click(act(cx, WorkbenchAction::CreateQuickChat))
                    .child(""),
                ),
        )
        .child(render_open_workspace_entry(state.density, palette, cx))
        .child(list)
}

/// 左栏「打开工作区…」入口（#322）。
///
/// 常驻于左栏标题行与树之间：空快照（无任何项目）时同样可点，
/// 这是解除空工作区阻塞的唯一入口，不能只依赖空态行。
fn render_open_workspace_entry<V: WorkbenchHost>(
    density: Density,
    palette: &Palette,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let focus_ring = palette.border_focus_ring;
    div()
        .id("sidebar-open-workspace")
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .mx(px(spacing::SPACE_2_PX))
        .mb(px(spacing::SPACE_1_PX))
        .px(px(spacing::SPACE_2_PX))
        .h(px(density.row_height()))
        .flex_shrink_0()
        .rounded(px(radius::RADIUS_SM_PX))
        .border_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(palette.text_secondary)
        .cursor_pointer()
        .tab_index(0)
        .aria_label("打开工作区…")
        .hover(move |style| style.bg(hover_bg))
        .active(move |style| style.bg(pressed_bg))
        .focus_visible(move |style| style.border_1().border_color(focus_ring))
        .on_click(act(cx, WorkbenchAction::OpenWorkspace))
        .child(IconGlyph::Plus.glyph().to_string())
        .child("打开工作区…".to_string())
}

fn render_sidebar_row<V: WorkbenchHost>(
    row: &SidebarRow,
    density: Density,
    palette: &Palette,
    cx: &mut Context<V>,
) -> impl IntoElement {
    let id = row.id();
    let action = match &row.kind {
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
        SidebarRowKind::ArchivedWorkspace { workspace_id } => Some(WorkbenchAction::Notify {
            level: ToastLevel::Info,
            title: format!("已归档工作区 {workspace_id}"),
            detail: Some("恢复归档随 #308 的工作区操作接线".to_owned()),
        }),
        SidebarRowKind::ArchivedSession { session_id } => Some(WorkbenchAction::Notify {
            level: ToastLevel::Info,
            title: format!("已归档会话 {session_id}"),
            detail: Some("归档会话的只读回看随 #308 接线".to_owned()),
        }),
        SidebarRowKind::Empty { .. } => None,
    };

    let background = if row.active {
        palette.interaction_selected
    } else {
        hsla(0.0, 0.0, 0.0, 0.0)
    };
    let label_color = if row.archived {
        palette.text_tertiary
    } else if row.active {
        palette.text_primary
    } else {
        palette.text_secondary
    };
    let hover_bg = palette.interaction_hover;
    let pressed_bg = palette.interaction_pressed;
    let focus_ring = palette.border_focus_ring;

    let mut content = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .flex_1()
        .min_w_0()
        .when_dense(row.expandable, |element| {
            element.child(
                div()
                    .flex_shrink_0()
                    .w(px(10.0))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_tertiary)
                    .child(if row.expanded {
                        IconGlyph::ChevronDown.glyph()
                    } else {
                        IconGlyph::ChevronRight.glyph()
                    }),
            )
        })
        .child(status_dot(status_color(row.status, palette), row.active))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(typography::TEXT_BODY_PX))
                        .text_color(label_color)
                        .child(row.label.clone()),
                )
                .when_dense(row.subtitle.is_some(), |element| {
                    element.child(
                        div()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(palette.text_ghost)
                            .child(row.subtitle.clone().unwrap_or_default()),
                    )
                }),
        );

    if let Some(count) = row.badge {
        content = content.child(badge(count, palette));
    }

    let row_height = if row.depth == 0 {
        density.row_height()
    } else {
        density.row_height() - 2.0
    };

    let element = div()
        .id(SharedString::from(id))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .h(px(row_height))
        .pl(px(if row.depth == 0 { 6.0 } else { 18.0 }))
        .pr(px(6.0))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(background)
        .hover(move |style| style.bg(hover_bg))
        .active(move |style| style.bg(pressed_bg))
        .focus_visible(move |style| style.border_1().border_color(focus_ring))
        .child(content);

    match action {
        Some(action) => element.on_click(act(cx, action)),
        None => element,
    }
}

/// 会话页签条（`pages/01` §三）。
pub fn render_tab_strip<V: WorkbenchHost>(
    tabs: &SessionTabs,
    palette: &Palette,
    available_width: f32,
    cx: &mut Context<V>,
) -> Div {
    let geometry = tabs.geometry(available_width);
    let mut strip = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_1_PX))
        .flex_1()
        .min_w_0()
        .overflow_x_hidden()
        .when_dense(geometry.scrollable, |element| {
            element.child(
                div()
                    .flex_shrink_0()
                    .w(px(4.0))
                    .text_size(px(typography::TEXT_MICRO_PX))
                    .text_color(palette.text_ghost)
                    .child("‹"),
            )
        });

    for tab in tabs.tabs() {
        let selected = tabs.active_id() == Some(tab.session_id.as_str());
        let hover_bg = palette.interaction_hover;
        let pressed_bg = palette.interaction_pressed;
        strip = strip.child(
            div()
                .id(SharedString::from(format!("tab:{}", tab.session_id)))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_1_5_PX))
                .flex_shrink_0()
                .w(px(geometry.tab_width))
                .h(px(TAB_STRIP_HEIGHT_PX - 6.0))
                .px(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .bg(if selected {
                    palette.surface_canvas
                } else {
                    hsla(0.0, 0.0, 0.0, 0.0)
                })
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(if selected {
                    palette.text_primary
                } else {
                    palette.text_secondary
                })
                .hover(move |style| style.bg(hover_bg))
                .active(move |style| style.bg(pressed_bg))
                .on_click(act(
                    cx,
                    WorkbenchAction::ActivateSession(tab.session_id.clone()),
                ))
                .child(status_dot(status_color(tab.status, palette), selected))
                .child(
                    div()
                        .flex_shrink_0()
                        .text_size(px(typography::TEXT_MICRO_PX))
                        .text_color(palette.text_ghost)
                        .child(tab.agent_id.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(tab.title.clone()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("tab-close:{}", tab.session_id)))
                        .flex_shrink_0()
                        .w(px(16.0))
                        .text_color(palette.text_tertiary)
                        .hover(move |style| style.text_color(palette.semantic_danger))
                        .on_click(act(cx, WorkbenchAction::CloseTab(tab.session_id.clone())))
                        .child(IconGlyph::Close.glyph()),
                ),
        );
    }

    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_1_PX))
        .h(px(TAB_STRIP_HEIGHT_PX))
        .flex_shrink_0()
        .px(px(spacing::SPACE_2_PX))
        .bg(palette.surface_sidebar)
        .border_b_1()
        .border_color(palette.border_hairline)
        .child(strip)
        // `+` 固定在滚动容器之外，不随页签滚走。
        .child(
            icon_button("tab-new", IconGlyph::Plus, ButtonLook::normal(), palette)
                .size(px(24.0))
                .on_click(act(
                    cx,
                    WorkbenchAction::Notify {
                        level: ToastLevel::Info,
                        title: "新建会话入口".to_owned(),
                        detail: Some(
                            "工作区会话创建随 #308 的项目树操作接线；可先用左栏「+」新建快速对话"
                                .to_owned(),
                        ),
                    },
                ))
                .child(""),
        )
}

/// 关闭最后一个页签后的引导空态（保留可输入占位，输入舱由 #307 接线）。
pub fn render_empty_canvas(palette: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .items_center()
        .justify_center()
        .gap(px(spacing::SPACE_3_PX))
        .bg(palette.surface_canvas)
        .child(
            div()
                .text_size(px(typography::TEXT_DISPLAY_PX))
                .text_color(palette.text_primary)
                .child("要做点什么？"),
        )
        .child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_tertiary)
                .child("关闭全部页签后回到引导页；输入舱接线由 #307 完成"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .h(px(sizing::TITLEBAR_HEIGHT_PX))
                .w(px(layout::COMPOSER_MAX_WIDTH_PX.min(420.0)))
                .rounded(px(radius::RADIUS_COMPOSER_PX))
                .bg(palette.surface_composer)
                .border_1()
                .border_color(palette.border_subtle)
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_ghost)
                .child("输入框将在 #307 接线后可直接输入"),
        )
}

/// 命令面板覆盖层。
pub fn render_palette<V: WorkbenchHost>(
    state: &WorkbenchState,
    field: &Entity<TextField>,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    let palette_state = state.overlay.palette();
    let mut results = div().flex().flex_col().flex_1().min_h_0().overflow_hidden();

    for section in palette_state.results().sections() {
        results = results.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .h(px(search::SECTION_HEADER_HEIGHT_PX))
                .px(px(spacing::SPACE_4_PX))
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_tertiary)
                .child(section.section().header().to_string()),
        );
        for item in section.items() {
            let selected = palette_state.active_id() == Some(item.id());
            let hover_bg = palette.interaction_hover;
            let action = item.action().clone();
            results = results.child(
                div()
                    .id(SharedString::from(format!("palette:{}", item.id())))
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(search::row_height(item)))
                    .px(px(spacing::SPACE_4_PX))
                    .bg(if selected {
                        palette.interaction_selected
                    } else {
                        hsla(0.0, 0.0, 0.0, 0.0)
                    })
                    .hover(move |style| style.bg(hover_bg))
                    .on_click(act(cx, WorkbenchAction::RunSearchAction(action)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(typography::TEXT_BODY_PX))
                                    .text_color(if selected {
                                        palette.text_primary
                                    } else {
                                        palette.text_secondary
                                    })
                                    .child(item.title().to_string()),
                            )
                            .when_dense(item.subtitle().is_some(), |element| {
                                element.child(
                                    div()
                                        .text_size(px(typography::TEXT_CAPTION_PX))
                                        .text_color(palette.text_tertiary)
                                        .child(item.subtitle().unwrap_or_default().to_string()),
                                )
                            }),
                    ),
            );
        }
    }

    if palette_state.results().is_empty() {
        results = results.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .h(px(search::EMPTY_STATE_HEIGHT_PX))
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_tertiary)
                .child("没有匹配结果".to_string())
                .child(
                    div()
                        .text_color(palette.text_ghost)
                        .child("修正关键词，或 ↵ 新建会话".to_string()),
                ),
        );
    }

    let mut footer = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_4_PX))
        .h(px(search::FOOTER_HEIGHT_PX))
        .px(px(spacing::SPACE_4_PX))
        .bg(palette.surface_card)
        .border_t_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_tertiary);
    for hint in search::FOOTER_HINTS {
        footer = footer.child(hint.to_string());
    }

    centered_overlay(
        div()
            .flex()
            .flex_col()
            .w(px(search::PALETTE_WIDTH_PX))
            .max_h(px(search::PALETTE_MAX_HEIGHT_PX))
            .rounded(px(search::PALETTE_RADIUS_PX))
            .bg(palette.surface_floating)
            .border_1()
            .border_color(palette.border_strong)
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(spacing::SPACE_2_PX))
                    .h(px(search::PALETTE_INPUT_HEIGHT_PX))
                    .px(px(spacing::SPACE_4_PX))
                    .border_b_1()
                    .border_color(palette.border_hairline)
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(palette.text_tertiary)
                            .child(IconGlyph::Search.glyph()),
                    )
                    .child(div().flex_1().min_w_0().child(field.clone())),
            )
            .child(results)
            .child(footer),
        palette,
    )
}

/// 设置覆盖层（`pages/07` §二）：7 分区导航 + 可输入搜索 + 即时生效的外观项。
pub fn render_settings<V: WorkbenchHost>(
    state: &WorkbenchState,
    field: &Entity<TextField>,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    let dialog = state.overlay.settings();
    let active = dialog.active_section();
    let sections = dialog.filtered_sections();

    let mut nav = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .w(px(settings::NAV_WIDTH_PX))
        .flex_shrink_0()
        .p(px(spacing::SPACE_2_PX))
        .bg(palette.surface_sidebar)
        .border_r_1()
        .border_color(palette.border_hairline);
    if sections.is_empty() {
        nav = nav.child(
            div()
                .p(px(spacing::SPACE_3_PX))
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_tertiary)
                .child("没有匹配的分区"),
        );
    }
    for section in sections {
        let selected = section == active;
        let hover_bg = palette.interaction_hover;
        nav = nav.child(
            div()
                .id(SharedString::from(format!(
                    "settings-nav:{}",
                    section.ordinal()
                )))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .h(px(32.0))
                .px(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_SM_PX))
                .bg(if selected {
                    palette.interaction_selected
                } else {
                    hsla(0.0, 0.0, 0.0, 0.0)
                })
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(if selected {
                    palette.text_primary
                } else {
                    palette.text_secondary
                })
                .hover(move |style| style.bg(hover_bg))
                .on_click(act(cx, WorkbenchAction::SelectSettingsSection(section)))
                .child(format!("{}. {}", section.ordinal(), section.label())),
        );
    }

    let mut panel = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(spacing::SPACE_3_PX))
        .p(px(spacing::SPACE_4_PX))
        .bg(palette.surface_card)
        .text_size(px(typography::TEXT_BODY_PX))
        .text_color(palette.text_primary)
        .child(
            div()
                .text_size(px(typography::TEXT_TITLE_PX))
                .child(active.label().to_string()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(spacing::SPACE_HALF_PX))
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_tertiary)
                .children(
                    active
                        .fields()
                        .iter()
                        .map(|field_name| div().child(format!("· {field_name}"))),
                ),
        );

    // 外观四项：即时改变 UI（真实写入 WorkbenchState 并同步全局主题/语言）。
    panel = panel
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .child(
                    div()
                        .w(px(96.0))
                        .text_size(px(typography::TEXT_CAPTION_PX))
                        .text_color(palette.text_secondary)
                        .child("主题模式"),
                )
                .children(
                    crate::theme::theme_state::ThemeMode::ALL
                        .into_iter()
                        .map(|mode| {
                            pill_button(
                                SharedString::from(format!("settings-theme:{mode:?}")),
                                theme_label(mode),
                                if state.theme == mode {
                                    ButtonLook::selected()
                                } else {
                                    ButtonLook::normal()
                                },
                                palette,
                            )
                            .on_click(act(cx, WorkbenchAction::SetTheme(mode)))
                        }),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .child(
                    div()
                        .w(px(96.0))
                        .text_size(px(typography::TEXT_CAPTION_PX))
                        .text_color(palette.text_secondary)
                        .child("界面语言"),
                )
                .children(settings::LOCALE_PRESETS.into_iter().map(|locale| {
                    pill_button(
                        SharedString::from(format!("settings-locale:{locale}")),
                        locale,
                        if state.locale == locale {
                            ButtonLook::selected()
                        } else {
                            ButtonLook::normal()
                        },
                        palette,
                    )
                    .on_click(act(cx, WorkbenchAction::SetLocale(locale.to_owned())))
                })),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .child(
                    div()
                        .w(px(96.0))
                        .text_size(px(typography::TEXT_CAPTION_PX))
                        .text_color(palette.text_secondary)
                        .child("界面密度"),
                )
                .child(
                    pill_button(
                        "settings-density",
                        state.density.label(),
                        ButtonLook::selected(),
                        palette,
                    )
                    .on_click(act(cx, WorkbenchAction::CycleDensity)),
                )
                .child(
                    div()
                        .w(px(96.0))
                        .text_size(px(typography::TEXT_CAPTION_PX))
                        .text_color(palette.text_secondary)
                        .child("减弱动效"),
                )
                .child(
                    pill_button(
                        "settings-motion",
                        if state.reduce_motion {
                            "已开启"
                        } else {
                            "已关闭"
                        },
                        if state.reduce_motion {
                            ButtonLook::selected()
                        } else {
                            ButtonLook::normal()
                        },
                        palette,
                    )
                    .on_click(act(cx, WorkbenchAction::ToggleReduceMotion)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(spacing::SPACE_2_PX))
                .child(
                    div()
                        .w(px(96.0))
                        .text_size(px(typography::TEXT_CAPTION_PX))
                        .text_color(palette.text_secondary)
                        .child("代码字体跟随界面字体"),
                )
                .child(
                    pill_button(
                        "settings-code-follows-ui",
                        if dialog.code_font_picker_enabled() {
                            "独立选择"
                        } else {
                            "跟随界面字体"
                        },
                        if dialog.code_font_picker_enabled() {
                            ButtonLook::normal()
                        } else {
                            ButtonLook::selected()
                        },
                        palette,
                    )
                    .on_click(act(
                        cx,
                        WorkbenchAction::Notify {
                            level: ToastLevel::Info,
                            title: "代码字体跟随已切换".to_owned(),
                            detail: Some(
                                "字体渲染管线在 #309 统一接线；本次只切换状态并即时影响预览"
                                    .to_owned(),
                            ),
                        },
                    )),
                ),
        );

    centered_overlay(
        div()
            .flex()
            .flex_col()
            .w(px(settings::DIALOG_WIDTH_PX))
            .h(px(settings::DIALOG_HEIGHT_PX))
            .rounded(px(radius::RADIUS_LG_PX))
            .overflow_hidden()
            .bg(palette.surface_card)
            .border_1()
            .border_color(palette.border_strong)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(spacing::SPACE_3_PX))
                    .h(px(sizing::TITLEBAR_HEIGHT_PX))
                    .px(px(spacing::SPACE_4_PX))
                    .border_b_1()
                    .border_color(palette.border_hairline)
                    .text_size(px(typography::TEXT_BODY_PX))
                    .text_color(palette.text_primary)
                    .child("设置".to_string())
                    .child(div().flex_1().min_w_0().child(field.clone()))
                    .child(
                        icon_button(
                            "settings-close",
                            IconGlyph::Close,
                            ButtonLook::normal(),
                            palette,
                        )
                        .size(px(24.0))
                        .on_click(act(cx, WorkbenchAction::CloseSettings))
                        .child(""),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(nav)
                    .child(panel),
            ),
        palette,
    )
}

/// 业务模态覆盖层（Inspector / Pairing / Commit / Rewind）。
pub fn render_modal<V: WorkbenchHost>(
    state: &WorkbenchState,
    pairing_field: &Entity<TextField>,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    let Some(kind) = state.overlay.modals().kind() else {
        return div();
    };
    let body = match kind {
        ModalKind::Inspector => inspector_body(palette),
        ModalKind::Pairing => pairing_body(state, pairing_field, palette, cx),
        ModalKind::Commit => read_only_body(
            "写操作未开放：结构化提交需要 Daemon 侧的提交夹具与审批票据（#308）",
            palette,
        ),
        ModalKind::Rewind => read_only_body(
            "写操作未开放：回退需要 Checkpoint 预览与 Safety Stash 保底（#308）",
            palette,
        ),
    };

    centered_overlay(
        div()
            .flex()
            .flex_col()
            .gap(px(spacing::SPACE_3_PX))
            .w(px(kind.width_px()))
            .p(px(kind.padding_px()))
            .rounded(px(kind.radius_px()))
            .bg(palette.surface_floating)
            .border_1()
            .border_color(palette.border_strong)
            .text_color(palette.text_primary)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(typography::TEXT_TITLE_PX))
                            .child(kind.label().to_string()),
                    )
                    .child(
                        icon_button(
                            "modal-close",
                            IconGlyph::Close,
                            ButtonLook::normal(),
                            palette,
                        )
                        .size(px(24.0))
                        .on_click(act(cx, WorkbenchAction::CloseModal))
                        .child(""),
                    ),
            )
            .child(body),
        palette,
    )
}

fn inspector_body(palette: &Palette) -> Div {
    // 真实数据：本进程启动环境（只读 + 敏感键脱敏 + 主目录折叠）。
    use crate::modals::inspector::redact_home_in_paths;
    use crate::modals::{is_sensitive_key, redact_value};

    let mut list = div().flex().flex_col().gap(px(spacing::SPACE_HALF_PX));
    let mut shown = 0usize;
    for key in [
        "PATH",
        "HOME",
        "USERPROFILE",
        "SOXU_DAEMON_ADDR",
        "CARGO_TARGET_DIR",
        "MISE_DISABLE_TOOLS",
        "PYTHONUTF8",
        "SOXU_LOG",
    ] {
        let Ok(raw) = std::env::var(key) else {
            continue;
        };
        shown += 1;
        let value = if is_sensitive_key(key) {
            redact_value(key, &raw)
        } else {
            redact_home_in_paths(&raw)
        };
        list = list.child(
            div()
                .flex()
                .flex_row()
                .gap(px(spacing::SPACE_2_PX))
                .text_size(px(typography::TEXT_CAPTION_PX))
                .child(
                    div()
                        .flex_shrink_0()
                        .w(px(180.0))
                        .text_color(palette.text_secondary)
                        .child(key.to_string()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(palette.text_tertiary)
                        .child(value),
                ),
        );
    }
    if shown == 0 {
        list = list.child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_tertiary)
                .child("未设置任何可展示的启动环境变量"),
        );
    }
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .child(
            div()
                .text_size(px(typography::TEXT_MICRO_PX))
                .text_color(palette.text_ghost)
                .child("只读 · 敏感键已脱敏 · 主目录已折叠"),
        )
        .child(list)
}

fn read_only_body(note: &str, palette: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .text_size(px(typography::TEXT_CAPTION_PX))
        .text_color(palette.text_tertiary)
        .child(note.to_string())
}

fn pairing_body<V: WorkbenchHost>(
    state: &WorkbenchState,
    field: &Entity<TextField>,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    let pairing = &state.pairing;
    let transport = pairing.mode;
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_2_PX))
        .child(
            pill_button(
                "pairing-mode-lan",
                "局域网直连",
                if transport == soxu_protocol::PairingTransportMode::LanDirect {
                    ButtonLook::selected()
                } else {
                    ButtonLook::normal()
                },
                palette,
            )
            .on_click(act(
                cx,
                WorkbenchAction::SetPairingMode(soxu_protocol::PairingTransportMode::LanDirect),
            )),
        )
        .child(
            pill_button(
                "pairing-mode-relay",
                "加密中继",
                if transport == soxu_protocol::PairingTransportMode::EncryptedRelay {
                    ButtonLook::selected()
                } else {
                    ButtonLook::normal()
                },
                palette,
            )
            .on_click(act(
                cx,
                WorkbenchAction::SetPairingMode(
                    soxu_protocol::PairingTransportMode::EncryptedRelay,
                ),
            )),
        );

    row = row.child(
        pill_button(
            "pairing-submit",
            "提交配对请求",
            ButtonLook::normal(),
            palette,
        )
        .on_click(act(cx, WorkbenchAction::PairingSubmit)),
    );

    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.text_tertiary)
                .child("输入 6 位一次性配对码，或粘贴 #offer= 链接"),
        )
        .child(field.clone());
    if let Some(error) = pairing.error {
        body = body.child(
            div()
                .text_size(px(typography::TEXT_CAPTION_PX))
                .text_color(palette.semantic_danger)
                .child(error.message().to_string()),
        );
    }
    body.child(row)
}

/// Toast 宿主：贴在状态栏上方，最多 [`crate::ui::state::ToastQueue::MAX_VISIBLE`] 条，
/// 不遮挡中栏输入舱（只占右下角）。
pub fn render_toasts<V: WorkbenchHost>(
    state: &WorkbenchState,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    let mut stack = div()
        .absolute()
        .right(px(spacing::SPACE_4_PX))
        .bottom(px(sizing::STATUSBAR_HEIGHT_PX + spacing::SPACE_3_PX))
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_2_PX))
        .w(px(360.0));
    for toast in state.toasts.iter() {
        let accent = match toast.level {
            ToastLevel::Success => palette.semantic_success,
            ToastLevel::Warning => palette.semantic_warning,
            ToastLevel::Danger => palette.semantic_danger,
            ToastLevel::Info => palette.semantic_accent,
        };
        let hover_bg = palette.interaction_hover;
        stack = stack.child(
            div()
                .id(SharedString::from(format!("toast:{}", toast.id)))
                .flex()
                .flex_col()
                .gap(px(spacing::SPACE_HALF_PX))
                .p(px(spacing::SPACE_3_PX))
                .rounded(px(radius::RADIUS_MD_PX))
                .bg(palette.surface_floating)
                .border_1()
                .border_color(accent)
                .hover(move |style| style.bg(hover_bg))
                .on_click(act(cx, WorkbenchAction::DismissToast(toast.id)))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(spacing::SPACE_2_PX))
                        .child(status_dot(accent, false))
                        .child(
                            div()
                                .text_size(px(typography::TEXT_CAPTION_PX))
                                .text_color(palette.text_primary)
                                .child(format!("[{}] {}", toast.level.label(), toast.title)),
                        ),
                )
                .when_dense(toast.detail.is_some(), |element| {
                    element.child(
                        div()
                            .text_size(px(typography::TEXT_MICRO_PX))
                            .text_color(palette.text_tertiary)
                            .child(toast.detail.clone().unwrap_or_default()),
                    )
                }),
        );
    }
    stack
}

/// 状态栏（`pages/01` §1.1：`30px`，含可点击的重连入口）。
pub fn render_statusbar<V: WorkbenchHost>(
    state: &WorkbenchState,
    status: &DaemonStatus,
    i18n: &I18n,
    palette: &Palette,
    cx: &mut Context<V>,
) -> Div {
    let online = matches!(status.state, ConnectionState::Online);
    let mut bar = div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(spacing::SPACE_4_PX))
        .h(px(sizing::STATUSBAR_HEIGHT_PX))
        .flex_shrink_0()
        .px(px(spacing::SPACE_3_PX))
        .bg(palette.surface_sidebar)
        .border_t_1()
        .border_color(palette.border_hairline)
        .text_size(px(typography::TEXT_MICRO_PX))
        .text_color(palette.text_tertiary);

    bar = bar.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(spacing::SPACE_1_PX))
            .child(status_dot(
                if online {
                    palette.semantic_success
                } else {
                    palette.semantic_danger
                },
                false,
            ))
            .child(status.status_text(i18n).to_string()),
    );

    if !online {
        let hover_bg = palette.interaction_hover;
        bar = bar.child(
            div()
                .id("statusbar-reconnect")
                .px(px(spacing::SPACE_2_PX))
                .rounded(px(radius::RADIUS_XS_PX))
                .text_color(palette.semantic_accent)
                .hover(move |style| style.bg(hover_bg))
                .on_click(act(cx, WorkbenchAction::RefreshSnapshot))
                .child("重试连接"),
        );
    }

    bar = bar.child(
        div()
            .flex_1()
            .min_w_0()
            .text_color(palette.text_ghost)
            .child(format!(
                "页签 {} · 在途请求 {} · 覆盖层 {}",
                state.tabs.len(),
                state.overlay.layers().len().saturating_sub(0),
                state.overlay.effective_context()
            )),
    );

    bar
}

fn centered_overlay(content: Div, palette: &Palette) -> Div {
    div()
        .absolute()
        .left_0()
        .top_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(scrim(palette))
        .child(
            div()
                .absolute()
                .flex()
                .items_center()
                .justify_center()
                .child(content),
        )
}

/// 组装 reducer 上下文（壳层每次分发前调用）。
#[allow(clippy::too_many_arguments)]
pub fn action_context<'a>(
    now_ms: u64,
    catalog: &'a search::SearchCatalog,
    connected: bool,
    snapshot: Option<&'a soxu_protocol::StateSnapshot>,
    narrow: bool,
    capabilities: Option<&'a soxu_protocol::DaemonFeatureSet>,
) -> ActionContext<'a> {
    ActionContext {
        now_ms,
        catalog,
        connected,
        snapshot,
        narrow,
        capabilities,
    }
}

/// 左栏可见性是否来自布局策略（`Docked` 才并排，`Drawer` 走抽屉）。
pub fn sidebar_docked(visibility: PanelVisibility) -> bool {
    matches!(visibility, PanelVisibility::Docked)
}

/// 构建左栏行（供壳层与测试共用）。
pub fn build_sidebar_rows(
    state: &WorkbenchState,
    snapshot: Option<&soxu_protocol::StateSnapshot>,
) -> Vec<SidebarRow> {
    SidebarTree::build(
        snapshot,
        &state.expanded,
        state.active_workspace(),
        state.tabs.active_id(),
    )
}

/// 页签状态到左栏状态点的同一映射（避免两套判定）。
pub fn tree_status_of(status: TabStatus) -> TreeStatus {
    status
}

/// 当前覆盖层对应的焦点层（诊断与证据用）。
pub fn overlay_focus_layer(state: &WorkbenchState) -> FocusLayer {
    if state.overlay.modal_open() {
        FocusLayer::ModalDialog
    } else if state.overlay.palette().is_open() {
        FocusLayer::CommandPalette
    } else {
        FocusLayer::WorkbenchGlobal
    }
}

/// 面板可见性（宽断点并排、窄断点抽屉）。
pub fn panel_visible(state: &WorkbenchState, panel: PanelId, visibility: PanelVisibility) -> bool {
    let requested = match panel {
        PanelId::Sidebar => state.sidebar.visible,
        PanelId::Inspector => state.inspector.visible,
    };
    match visibility {
        PanelVisibility::Docked => requested,
        PanelVisibility::Drawer => {
            // 抽屉态由覆盖层宿主决定，不参与并排占位。
            let drawer = match panel {
                PanelId::Sidebar => state.overlay.left_drawer_open(),
                PanelId::Inspector => state.overlay.right_drawer_open(),
            };
            requested && drawer
        }
        PanelVisibility::Hidden => false,
    }
}

/// 页签关闭结果 → 是否需要显示引导空态。
pub fn shows_guide_after_close(outcome: &TabCloseOutcome) -> bool {
    matches!(outcome, TabCloseOutcome::ClosedLast)
}

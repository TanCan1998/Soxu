//! 壳层各区域的渲染函数（Soxu #306）。
//!
//! 约束：
//! - **渲染零 I/O**：不读文件系统、不查 SQLite、不启子进程；唯一例外是
//!   Inspector 读取**本进程已存在的**环境变量（只读、脱敏，见 [`crate::modals`]）；
//! - **每个可见控件都有真实处理器**：所有按钮都通过 [`act`] 绑定
//!   [`WorkbenchAction`]，不存在「画了但不响应」的控件；
//! - 控件共享 `soxu-ui` 的声明式交互与无障碍语义，
//!   选中/禁用来自 [`WorkbenchState`]，不靠样式猜测。

use gpui::{
    App, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, canvas, div, fill, point, prelude::*, px, size,
};
use soxu_ui::a11y::A11yExt;
use soxu_ui::components::{Button, ButtonVariant};
use soxu_ui::keynav::{ActivationExt, KeyStop};
use soxu_ui::{BrandIcon, Icon as IconName};

use crate::daemon::DaemonStatus;
use crate::focus::FocusLayer;
use crate::i18n::{I18n, MsgKey};
use crate::layout::PanelVisibility;
use crate::search;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, sizing, spacing, typography};
use crate::ui::state::{ActionContext, PanelId, WorkbenchAction, WorkbenchState};
use crate::ui::tabs::{SessionTabs, TAB_STRIP_HEIGHT_PX, TabCloseOutcome, TabStatus};

use crate::ui::status::{status_color, status_dot};
use crate::ui::tree::{SidebarRow, SidebarTree, TreeStatus};
use soxu_ui::text_input::TextField;

const ACTIVE_TAB_HEIGHT_PX: f32 = 34.0;
const EMPTY_CANVAS_GLOW_WIDTH_PX: f32 = 240.0;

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

/// 会话页签条。超出可用宽度时由原生滚动区与覆盖滚动条承接。
pub fn render_tab_strip<V: WorkbenchHost>(
    tabs: &SessionTabs,
    palette: &Palette,
    i18n: &I18n,
    available_width: f32,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Div {
    let geometry = tabs.geometry(available_width - spacing::SPACE_2_PX * 2.0);
    let state = window.use_keyed_state("workbench-tab-scroll-state", cx, |_, _| {
        (
            gpui::ScrollHandle::new(),
            soxu_ui::scrollbar::ScrollbarState::new(),
        )
    });
    let (scroll, scrollbar) = state.read(cx).clone();
    let active = tabs.active_id();
    let tabs = tabs.tabs().iter().map(|tab| {
        let selected = Some(tab.session_id.as_str()) == active;
        let id = tab.session_id.clone();
        let select = workbench_control(cx, WorkbenchAction::ActivateSession(id.clone()));
        let select = move |window: &mut Window, cx: &mut App| {
            select(window, cx);
            cx.stop_propagation();
        };
        let archive = workbench_control(
            cx,
            WorkbenchAction::SetSessionArchived {
                session_id: id.clone(),
                archived: true,
            },
        );
        let close = workbench_control(cx, WorkbenchAction::CloseTab(id.clone()));
        let group = SharedString::from(format!("tab:{id}"));
        let focus_color = palette.border_focus_ring;
        let hover = palette.interaction_hover;
        let status = match tab.status {
            TabStatus::Running => MsgKey::StatusRunning,
            TabStatus::NeedsInput => MsgKey::StatusNeedsInput,
            TabStatus::Failed => MsgKey::StatusFailed,
            TabStatus::Attention => MsgKey::StatusAttention,
            TabStatus::Idle => MsgKey::StatusDone,
        };
        div()
            .group(group.clone())
            .flex()
            .flex_none()
            .items_center()
            .w(px(geometry.tab_width))
            .h(px(ACTIVE_TAB_HEIGHT_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .when(selected, |tab| tab.bg(palette.surface_canvas))
            .when(!selected, |tab| tab.text_color(palette.text_secondary))
            .child(
                div()
                    .id(group.clone())
                    .role(gpui::Role::Tab)
                    .aria_selected(selected)
                    .aria_label(format!("{} ({})", tab.title, i18n.msg(status)))
                    .key_stop(focus_color)
                    .tab_stop(true)
                    .on_activate(select)
                    .hover(move |style| style.bg(hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(soxu_ui::sp(spacing::SPACE_1_5_PX))
                    .h_full()
                    .min_w_0()
                    .flex_1()
                    .px(soxu_ui::sp(spacing::SPACE_2_PX))
                    .when(selected, |tab| tab.text_color(palette.text_primary))
                    .child(status_dot(status_color(tab.status, palette), true))
                    .child(agent_mark(&tab.agent_id, palette))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(soxu_ui::sp(typography::TEXT_CODE_PX))
                            .child(tab.title.clone()),
                    ),
            )
            .child(tab_action(
                SharedString::from(format!("tab-archive:{id}")),
                IconName::Archive,
                i18n.msg(MsgKey::ShellTabsArchive),
                group.clone(),
                palette,
                archive,
            ))
            .child(tab_action(
                SharedString::from(format!("tab-close:{id}")),
                IconName::X,
                i18n.msg(MsgKey::ShellTabsClose),
                group,
                palette,
                close,
            ))
    });
    let strip = div()
        .id("workbench-session-tabs")
        .role(gpui::Role::TabList)
        .flex()
        .items_end()
        .gap(soxu_ui::sp(spacing::SPACE_1_PX))
        .min_w_0()
        .h_full()
        .when(geometry.scrollable, |strip| {
            strip.overflow_x_scroll().track_scroll(&scroll)
        })
        .children(tabs);
    div()
        .flex()
        .items_center()
        .gap(soxu_ui::sp(spacing::SPACE_2_PX))
        .h(px(TAB_STRIP_HEIGHT_PX))
        .flex_shrink_0()
        .px(soxu_ui::sp(spacing::SPACE_2_PX))
        .bg(palette.surface_sidebar)
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(strip)
                .children(
                    geometry
                        .scrollable
                        .then(|| soxu_ui::scrollbar::horizontal(&scroll, &scrollbar)),
                ),
        )
        .child(
            soxu_ui::components::IconButton::new(
                "tab-new",
                IconName::Plus,
                i18n.msg(MsgKey::ShellTabsNewQuick),
            )
            .on_click(workbench_control(cx, WorkbenchAction::CreateQuickChat)),
        )
}

fn tab_action(
    id: impl Into<gpui::ElementId>,
    icon: IconName,
    label: SharedString,
    group: SharedString,
    palette: &Palette,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover_bg = palette.interaction_hover;
    div()
        .id(id)
        .opacity(0.0)
        .group_hover(group, |style| style.opacity(1.0))
        .focus_visible(|style| style.opacity(1.0))
        .key_stop(palette.border_focus_ring)
        .tab_stop(true)
        .a11y_button(label)
        .cursor_pointer()
        .on_activate(action)
        .size(soxu_ui::sp(spacing::SPACE_5_PX))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::RADIUS_XS_PX))
        .hover(move |style| style.bg(hover_bg))
        .child(icon.render(12.0, palette.text_tertiary))
}

fn agent_mark(agent: &str, palette: &Palette) -> impl IntoElement {
    let brand = match agent {
        "claude" => Some(BrandIcon::Claude),
        "codex" => Some(BrandIcon::Codex),
        "pi" => Some(BrandIcon::Pi),
        "agy" | "antigravity" => Some(BrandIcon::Agy),
        "opencode" => Some(BrandIcon::OpenCode),
        "copilot" => Some(BrandIcon::Copilot),
        "qwen" => Some(BrandIcon::Qwen),
        _ => None,
    };
    div()
        .flex_none()
        .children(brand.map(|icon| icon.render_in(16.0, palette)))
}

fn workbench_control<V: WorkbenchHost>(
    cx: &Context<V>,
    action: WorkbenchAction,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let shell = cx.weak_entity();
    move |window, cx| {
        let _ = shell.update(cx, |shell, cx| {
            shell.dispatch_workbench(action.clone(), window, cx)
        });
    }
}

/// 关闭最后一个页签后居中挂载同一个真实输入舱。
pub fn render_empty_canvas<V: WorkbenchHost>(
    palette: &Palette,
    i18n: &I18n,
    composer: impl IntoElement,
    cx: &mut Context<V>,
) -> Div {
    let actions = [
        (
            "guide-new-chat",
            MsgKey::ShellTabsNewQuick,
            IconName::Plus,
            WorkbenchAction::CreateQuickChat,
        ),
        (
            "guide-open-worktree",
            MsgKey::ShellTabsNewWorkspace,
            IconName::FolderPlus,
            WorkbenchAction::OpenWorkspace,
        ),
        (
            "guide-inbox",
            MsgKey::ShellSidebarInbox,
            IconName::Inbox,
            WorkbenchAction::ToggleInbox,
        ),
    ];
    let actions = actions.map(|(id, key, icon, action)| {
        let shell = cx.weak_entity();
        Button::new(id, i18n.msg(key))
            .variant(ButtonVariant::Secondary)
            .leading(icon)
            .on_click(move |window, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.dispatch_workbench(action.clone(), window, cx);
                });
            })
    });
    let dot_color = palette.border_subtle;
    let dots = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let stride = spacing::SPACE_3_PX;
            let center = bounds.center();
            let radius = bounds.size.width.min(bounds.size.height) / 2.0;
            let radius = radius.as_f32();
            if radius <= 0.0 {
                return;
            }
            let count = (radius / stride) as i32;
            for row in -count..=count {
                for column in -count..=count {
                    let x = column as f32 * stride;
                    let y = row as f32 * stride;
                    let opacity = (1.0 - x.hypot(y) / radius).max(0.0);
                    if opacity > 0.0 {
                        let mut color = dot_color;
                        color.a *= opacity;
                        window.paint_quad(fill(
                            Bounds {
                                origin: point(center.x + px(x), center.y + px(y)),
                                size: size(px(1.0), px(1.0)),
                            },
                            color,
                        ));
                    }
                }
            }
        },
    );
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .items_center()
        .justify_center()
        .gap(px(spacing::SPACE_3_PX))
        .child(dots.absolute().inset_0())
        .child(BrandIcon::Soxu.render_in(sizing::TITLEBAR_HEIGHT_PX, palette))
        .child(
            div()
                .text_size(soxu_ui::theme::sp(typography::TEXT_DISPLAY_PX))
                .text_color(palette.text_primary)
                .child(i18n.msg(MsgKey::ShellPanelCanvasEmpty)),
        )
        .child(empty_canvas_glow(palette))
        .child(composer)
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(spacing::SPACE_2_PX))
                .children(actions),
        )
}

fn empty_canvas_glow(palette: &Palette) -> impl IntoElement {
    let peak = palette.border_subtle;
    let clear = gpui::Hsla { a: 0.0, ..peak };
    let half = move |from: gpui::Hsla, to: gpui::Hsla| {
        div().flex_1().bg(gpui::linear_gradient(
            90.0,
            gpui::linear_color_stop(from, 0.0),
            gpui::linear_color_stop(to, 1.0),
        ))
    };
    div()
        .flex_none()
        .flex()
        .w(px(EMPTY_CANVAS_GLOW_WIDTH_PX))
        .h(px(1.0))
        .child(half(clear, peak))
        .child(half(peak, clear))
}
/// 组装 reducer 上下文（壳层每次分发前调用）。
#[allow(clippy::too_many_arguments)]
pub fn action_context<'a>(
    now_ms: u64,
    catalog: &'a search::SearchCatalog,
    connected: bool,
    snapshot: Option<&'a soxu_protocol::StateSnapshot>,
    plan: crate::layout::LayoutPlan,
    capabilities: Option<&'a soxu_protocol::DaemonFeatureSet>,
) -> ActionContext<'a> {
    ActionContext {
        now_ms,
        catalog,
        connected,
        snapshot,
        narrow: !matches!(plan.inspector, PanelVisibility::Docked),
        sidebar_narrow: !sidebar_docked(plan.sidebar),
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

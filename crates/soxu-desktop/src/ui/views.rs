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
    App, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, IntoElement, ParentElement, Render,
    SharedString, Styled, Window, canvas, div, fill, hsla, point, prelude::*, px, size,
};
use soxu_ui::components::{Button, ButtonVariant};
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
                        .child(soxu_ui::Icon::X.render(12.0, palette.text_tertiary)),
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
        .child({
            let shell = cx.weak_entity();
            soxu_ui::components::IconButton::new(
                "tab-new",
                soxu_ui::Icon::Plus,
                crate::i18n::text::NEW_QUICK_CHAT,
            )
            .on_click(move |window, cx| {
                let _ = shell.update(cx, |shell, cx| {
                    shell.dispatch_workbench(WorkbenchAction::CreateQuickChat, window, cx);
                });
            })
        })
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

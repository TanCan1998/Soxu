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
    App, Bounds, ClickEvent, Context, Div, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, canvas, div, fill, point,
    px, size,
};
use soxu_ui::components::{Button, ButtonSize, ButtonVariant};
use soxu_ui::{BrandIcon, Icon as IconName, TypographyExt, rhythm};

use crate::daemon::DaemonStatus;
use crate::focus::FocusLayer;
use crate::i18n::{I18n, MsgKey};
use crate::layout::PanelVisibility;
use crate::search;
use crate::theme::gpui_colors::Palette;
use crate::tokens::spacing;
use crate::ui::state::{ActionContext, PanelId, WorkbenchAction, WorkbenchState};
use crate::ui::tabs::{TabCloseOutcome, TabStatus};
use crate::ui::tree::{SidebarRow, SidebarTree, TreeStatus};
use soxu_ui::text_input::TextField;

pub use crate::ui::tab_strip::render_tab_strip;

pub(crate) const EMPTY_CANVAS_MAX_WIDTH_PX: f32 = 720.0;
pub(crate) const EMPTY_CANVAS_PAD_PX: f32 = rhythm::GAP_GROUP_PX;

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

/// 关闭最后一个页签后居中挂载同一个真实输入舱。
pub fn render_empty_canvas<V: WorkbenchHost>(
    palette: &Palette,
    i18n: &I18n,
    composer: impl IntoElement,
    toasts: Option<gpui::AnyElement>,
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
            .size(ButtonSize::Nav)
            .pill()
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
        .min_w_0()
        .items_center()
        .child(dots.absolute().inset_0())
        .child(
            div()
                .id("empty-canvas-scroll")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .items_center()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .w_full()
                        .max_w(px(EMPTY_CANVAS_MAX_WIDTH_PX))
                        .my_auto()
                        .min_w_0()
                        .px(px(EMPTY_CANVAS_PAD_PX))
                        .py(px(rhythm::GAP_CARD_PX))
                        .items_start()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .text_meta_app(palette, cx)
                                        .gap(px(rhythm::GAP_INNER_PX))
                                        .child(BrandIcon::Soxu.render_in(24.0, palette))
                                        .child(crate::i18n::LocalizedStr::new("brand.name")),
                                )
                                .child(
                                    div()
                                        .text_hero_app(palette, cx)
                                        .child(i18n.msg(MsgKey::ShellPanelCanvasEmpty)),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .mt(px(rhythm::GAP_SECTION_PX))
                                .children(toasts)
                                .child(composer),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .mt(px(rhythm::GAP_GROUP_PX))
                                .gap(px(spacing::SPACE_2_PX + spacing::SPACE_HALF_PX))
                                .children(actions),
                        ),
                ),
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

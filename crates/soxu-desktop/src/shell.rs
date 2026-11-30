//! 四栏自适应工作台骨架视图（占位面板，不做 M5 业务视图）。
//!
//! 结构（`pages/01-desktop-workbench.md` §1）：
//!
//! ```text
//! ┌ Titlebar (48px, surface.sidebar) ─────────────────────────────┐
//! ├ 左栏 (sidebar) ┬ 中栏 (canvas #000000) ┬ 右栏 (inspector) ────┤
//! ├ Statusbar (30px, surface.sidebar + 1px hairline 顶边) ────────┤
//! └───────────────────────────────────────────────────────────────┘
//! ```
//!
//! 渲染线程零阻塞铁律：`render` 只读内存快照（断点/主题/i18n 均为纯计算），
//! 无任何文件系统、SQLite、Git 或子进程调用。
//!
//! 面板内容全部为占位组件——M5 落地对话流、输入舱与审阅栏。

use gpui::{
    AppContext, Context, Div, Entity, Hsla, IntoElement, ParentElement, Pixels, Render, Styled,
    Window, div, px,
};

use crate::composer::render_for_window;
use crate::daemon::{
    DaemonConnection, DaemonEndpoint, DaemonProjection, DaemonStatus, DaemonUpdate, RetryPolicy,
};
use crate::focus::FocusStack;
use crate::i18n::I18n;
use crate::layout::PanelVisibility;
use crate::preview::PreviewTimeline;
use crate::right_panel;
use crate::search;
use crate::theme::theme_state;
use crate::timeline::TimelineView;
use crate::tokens::{layout, sizing};

/// 工作台壳层根视图。
pub struct WorkbenchShell {
    /// 焦点栈（当前骨架只维护状态；M5 接键位分发）。
    focus_stack: FocusStack,
    /// i18n 骨架（语言切换入口占位）。
    i18n: I18n,
    /// 中栏主对话时间线（M5-A）。
    timeline: Entity<TimelineView>,
    /// 只读守护进程连接投影（状态栏与后续首屏视图共用）。
    daemon: DaemonViewState,
    /// 连接句柄；夹具预览路径为 `None`（不启动连接线程）。
    connection: Option<DaemonConnection>,
}

/// 守护进程连接的 UI 侧只读状态。
#[derive(Default)]
struct DaemonViewState {
    status: DaemonStatus,
    projection: DaemonProjection,
    /// 已应用到投影的事件总数（诊断/证据用）。
    applied_events: u64,
}

impl WorkbenchShell {
    /// 创建壳层状态。
    ///
    /// `--preview-fixture` 路径（#290）保持原样：带夹具启动时不启动连接线程，
    /// 状态栏继续显示「Daemon 未连接」，绝不访问真实守护进程。
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut daemon = DaemonViewState::default();
        let connection = if cx.try_global::<PreviewTimeline>().is_some() {
            None
        } else {
            Self::start_daemon(&mut daemon, cx)
        };

        Self {
            focus_stack: FocusStack::new(),
            i18n: I18n::new(),
            timeline: cx.new(TimelineView::new),
            daemon,
            connection,
        }
    }

    /// 启动后台连接线程并把更新泵入 UI。
    ///
    /// UI 侧只 `recv().await`（非阻塞），每批更新后 `cx.notify()`；
    /// 实体释放时 `DaemonConnection` 的 `Drop` 负责发 shutdown。
    fn start_daemon(
        daemon: &mut DaemonViewState,
        cx: &mut Context<Self>,
    ) -> Option<DaemonConnection> {
        let endpoint = match DaemonEndpoint::from_env() {
            Ok(endpoint) => endpoint,
            Err(error) => {
                daemon.status.last_error = Some(error.to_string());
                return None;
            }
        };
        let (connection, mut updates) =
            match DaemonConnection::start(endpoint, RetryPolicy::default()) {
                Ok(pair) => pair,
                Err(error) => {
                    daemon.status.last_error = Some(error.to_string());
                    return None;
                }
            };

        cx.spawn(async move |this, cx| {
            while let Some(update) = updates.recv().await {
                let alive = this
                    .update(cx, |shell: &mut Self, cx| {
                        shell.apply_daemon_update(update);
                        cx.notify();
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();

        Some(connection)
    }

    /// 应用一批后台更新（纯内存，无阻塞调用）。
    fn apply_daemon_update(&mut self, update: DaemonUpdate) {
        match update {
            DaemonUpdate::Snapshot { snapshot, status } => {
                self.daemon.projection.apply_snapshot(snapshot);
                self.daemon.status = status;
            }
            DaemonUpdate::Events { events, status } => {
                for event in &events {
                    self.daemon.projection.apply_event(&event.payload);
                }
                self.daemon.applied_events = self
                    .daemon
                    .applied_events
                    .saturating_add(u64::try_from(events.len()).unwrap_or(u64::MAX));
                self.daemon.status = status;
            }
            DaemonUpdate::Status(status) => {
                self.daemon.status = status;
            }
        }
        // 计数以投影为准：快照建立基线，增量事件在基线之上增减。
        if self.daemon.projection.has_snapshot() {
            self.daemon.status.counts = self.daemon.projection.counts();
        }
    }

    /// 纯逻辑切片：当前连接状态（供测试与后续视图消费）。
    pub fn daemon_status(&self) -> &DaemonStatus {
        &self.daemon.status
    }

    /// 请求立即重连（用户显式重试或完成配对后调用）。
    pub fn retry_daemon_connection(&self) {
        if let Some(connection) = &self.connection {
            connection.request_reconnect();
        }
    }

    /// 纯逻辑切片：按当前焦点栈取有效 key context（供测试与 M5 键位接线）。
    pub fn effective_focus_context(&self) -> &'static str {
        self.focus_stack.effective_context()
    }
}

/// 把 `PanelVisibility` 收敛为「是否渲染该面板」。
fn rendered(vis: PanelVisibility) -> bool {
    matches!(vis, PanelVisibility::Docked)
}

/// 侧栏占位面板：sidebar 底色 + hairline 分隔，内容文字居中。
fn placeholder_panel(label: &'static str, background: Hsla, text: Hsla, width: Pixels) -> Div {
    div()
        .flex()
        .flex_col()
        .justify_center()
        .items_center()
        .w(width)
        .h_full()
        .bg(background)
        .text_color(text)
        .text_size(px(12.0))
        .child(label.to_string())
}

impl Render for WorkbenchShell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        // gpui-pre-windows 已按 scale_factor 把设备客户区换成逻辑尺寸；断点、栏宽与高度
        // 统一消费这一逻辑视口快照。WorkbenchGeometry 固化上下栏与主体的精确分配。
        let viewport = _window.viewport_size();
        let geometry = crate::layout::WorkbenchGeometry::for_logical_size(
            viewport.width.as_f32(),
            viewport.height.as_f32(),
        );
        let plan = geometry.plan;
        let i18n = &self.i18n;
        let daemon_status = self.daemon.status.status_text(i18n);

        // 三段纵向：Titlebar / 主体四栏 / Statusbar。
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(palette.surface_canvas)
            .text_color(palette.text_primary)
            .font_family(crate::font::UiFontPreset::InterNoto.primary_family())
            .child(
                // Titlebar：48px，sidebar 底色，底部 1px hairline（MASTER §6.1）。
                div()
                    .flex()
                    .items_center()
                    .px(px(12.0))
                    .h(px(sizing::TITLEBAR_HEIGHT_PX))
                    .flex_shrink_0()
                    .bg(palette.surface_sidebar)
                    .border_b_1()
                    .border_color(palette.border_hairline)
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_color(palette.text_primary)
                            .child(i18n.t("app.name").to_string()),
                    )
                    .child(search::view::render_trigger_bar(
                        &palette,
                        cfg!(target_os = "macos"),
                    ))
                    .child(crate::schedules::view::render_trigger(&palette)),
            )
            .child(
                // 主体：左栏 + 中栏 + 右栏，横向排布；中栏 flex-1 永远保留。
                div()
                    .flex()
                    .flex_row()
                    .h(px(geometry.body_height))
                    .flex_shrink_0()
                    .min_h_0()
                    .when(rendered(plan.sidebar), |row| {
                        row.child(placeholder_panel(
                            "◀",
                            palette.surface_sidebar,
                            palette.text_tertiary,
                            px(layout::SIDEBAR_DEFAULT_PX),
                        ))
                    })
                    .child(
                        // 中栏：Pure Black 画布——上方 M5-A 虚拟时间线（对话流/工具卡/导航轨），
                        // 下方 M5-B 760px 同步宽输入舱（时间线占剩余高度，输入舱保留自身高度）。
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .bg(palette.surface_canvas)
                            .child(self.timeline.clone())
                            .child(render_for_window(
                                &plan,
                                &palette,
                                _window.viewport_size().width.as_f32(),
                            )),
                    )
                    .when(rendered(plan.inspector), |row| {
                        row.child(right_panel::render_default(&palette))
                    }),
            )
            .child(
                // Statusbar：30px，sidebar 底色，顶部 1px hairline（MASTER §6.1）。
                div()
                    .flex()
                    .items_center()
                    .px(px(12.0))
                    .h(px(sizing::STATUSBAR_HEIGHT_PX))
                    .flex_shrink_0()
                    .bg(palette.surface_sidebar)
                    .border_t_1()
                    .border_color(palette.border_hairline)
                    .text_size(px(11.0))
                    .text_color(palette.text_tertiary)
                    .child(daemon_status),
            )
    }
}

/// 视图需要的小工具 trait：`Styled::when`（条件链式修饰），与 gpui `Styled` 组合。
///
/// gpui-pre 0.3.14 的 `Styled` 未内置 `when`；这里以扩展 trait 补齐，
/// 语义与 gpui-component 的 `FluentBuilder::when` 一致。
trait StyledExt: Styled + Sized {
    /// 条件应用修饰。
    fn when(self, condition: bool, then: impl FnOnce(Self) -> Self) -> Self {
        if condition { then(self) } else { self }
    }
}

impl<E: Styled> StyledExt for E {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{Breakpoint, LayoutPlan};

    /// 壳层的纯逻辑切片：默认焦点上下文为 WorkbenchGlobal。
    #[test]
    fn shell_focus_slice_defaults_to_global() {
        let shell_state = FocusStack::new();
        assert_eq!(shell_state.effective_context(), "WorkbenchGlobal");
    }

    /// 断点收敛：Docked 渲染、Drawer/Hidden 不渲染（与 render 分支同语义）。
    #[test]
    fn panel_rendering_matches_plan() {
        let wide = LayoutPlan::for_breakpoint(Breakpoint::Wide);
        assert!(rendered(wide.sidebar));
        assert!(rendered(wide.inspector));

        let compact = LayoutPlan::for_breakpoint(Breakpoint::Compact);
        assert!(!rendered(compact.sidebar));
        assert!(!rendered(compact.inspector));

        let ultra = LayoutPlan::for_breakpoint(Breakpoint::UltraCompact);
        assert!(!rendered(ultra.sidebar));
        assert!(!rendered(ultra.inspector));
    }
}

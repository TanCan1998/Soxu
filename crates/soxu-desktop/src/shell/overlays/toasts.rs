//! 主画布流式 Toast：位于输入舱上方，关闭键内置于卡片且不抢焦。

use std::time::Instant;

use super::{ChromeActions, ToastLevel, ToastMessage, WorkbenchAction, spacing};
use gpui::{
    App, Context, IntoElement, ParentElement, SharedString, Styled, Window, div, prelude::*, px,
};
use soxu_ui::components::{TOAST_EXIT_MS, Toast};
use soxu_ui::rhythm;

use crate::theme::theme_state;

const TOAST_MAX_WIDTH_PX: f32 = 360.0;
/// Toast 与输入舱之间保留独立空间，包含组件进退场的 8px 微位移。
const TOAST_BOTTOM_GAP_PX: f32 = rhythm::GAP_CARD_PX;

#[derive(Clone)]
struct ClosingToast {
    message: ToastMessage,
    started: Instant,
    dismiss_scheduled: bool,
}

#[derive(Default)]
struct ToastMotionState {
    closing: Vec<ClosingToast>,
}

pub(super) struct ToastHost<'a> {
    pub(super) messages: &'a [ToastMessage],
    pub(super) actions: &'a ChromeActions,
    pub(super) viewport_width: f32,
    /// 显式高度上限；常规会话画布传 `None`，由外层定高 flex 列在时间线（可缩到 0）
    /// 与输入舱（不收缩）之间自然约束并允许本宿主收缩滚动，不再依赖上一帧高度估算。
    pub(super) max_height: Option<gpui::Pixels>,
}

impl ToastHost<'_> {
    pub(super) fn render(&self, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let max_width =
            (self.viewport_width - 2.0 * spacing::SPACE_4_PX).clamp(0.0, TOAST_MAX_WIDTH_PX);
        let motion =
            window.use_keyed_state(SharedString::from("workbench-toast-motion"), cx, |_, _| {
                ToastMotionState::default()
            });
        let now = cx.background_executor().now();
        let active_ids: Vec<u64> = self.messages.iter().map(|toast| toast.id).collect();
        motion.update(cx, |state, _| {
            state
                .closing
                .retain(|entry| active_ids.contains(&entry.message.id) || !entry.dismiss_scheduled);
        });
        let mut dismiss = Vec::new();
        motion.update(cx, |state, _| {
            for entry in &mut state.closing {
                if !entry.dismiss_scheduled
                    && now.saturating_duration_since(entry.started).as_millis() as u64
                        >= TOAST_EXIT_MS
                {
                    entry.dismiss_scheduled = true;
                    dismiss.push(entry.message.id);
                }
            }
        });
        let actions = self.actions.clone();
        for id in dismiss {
            let actions = actions.clone();
            window.defer(cx, move |window, cx| {
                actions.send(WorkbenchAction::DismissToast(id), window, cx);
            });
        }
        let closing = motion.read(cx).closing.clone();
        let motion_state = motion.clone();
        let mut entries: Vec<(ToastMessage, bool)> = self
            .messages
            .iter()
            .filter(|toast| !closing.iter().any(|entry| entry.message.id == toast.id))
            .cloned()
            .map(|toast| (toast, true))
            .collect();
        entries.extend(closing.into_iter().map(|entry| (entry.message, false)));
        let mut host = div()
            .debug_selector(|| "workbench-toasts".into())
            .id("workbench-toast-scroll")
            .w_full()
            .min_w_0()
            .min_h_0()
            .flex_shrink_1()
            .overflow_y_scroll()
            .mb(px(TOAST_BOTTOM_GAP_PX))
            // 为 Toast 组件的进退场纵向位移预留裁切安全区。
            .pb(px(rhythm::GAP_INNER_PX))
            .px(px(spacing::SPACE_4_PX))
            .flex()
            .flex_col()
            .items_center()
            .gap(px(spacing::SPACE_2_PX));
        if let Some(max_height) = self.max_height {
            host = host.max_h(max_height);
        }
        host.children(entries.into_iter().map(move |(toast, open)| {
            let mut message = format!("{} · {}", toast.level.label(), toast.title);
            if let Some(detail) = &toast.detail {
                message.push('\n');
                message.push_str(detail);
            }
            let mut card = Toast::new(
                message,
                matches!(toast.level, ToastLevel::Danger | ToastLevel::Warning),
            )
            .id(SharedString::from(format!("toast-{}", toast.id)))
            .open(open)
            .close_label(crate::i18n::text::shell::DISMISS_TOAST);
            if open {
                let motion = motion_state.clone();
                let closing_message = toast.clone();
                let close_actions = self.actions.clone();
                let close_id = toast.id;
                card = card.on_close(move |window, cx| {
                    if cx.reduce_motion() {
                        close_actions.send(WorkbenchAction::DismissToast(close_id), window, cx);
                        return;
                    }
                    let motion = motion.clone();
                    let closing_message = closing_message.clone();
                    motion.update(cx, |state, cx| {
                        if !state
                            .closing
                            .iter()
                            .any(|entry| entry.message.id == closing_message.id)
                        {
                            state.closing.push(ClosingToast {
                                message: closing_message,
                                started: cx.background_executor().now(),
                                dismiss_scheduled: false,
                            });
                            cx.notify();
                        }
                    });
                });
            }
            div()
                .id(SharedString::from(format!("toast:{}", toast.id)))
                .debug_selector(|| format!("toast-row:{}", toast.id))
                .w_full()
                .max_w(px(max_width))
                .min_w_0()
                .flex_shrink_0()
                .flex()
                .justify_center()
                .child(div().flex().min_w_0().max_w_full().child(card))
        }))
    }
}
impl super::super::WorkbenchShell {
    #[allow(dead_code)]
    /// 历史兼容：外部/原始错误 Toast（不做词典反向匹配，原始文本逐字保留）。
    pub(in crate::shell) fn push_error_toast(
        &mut self,
        title: impl AsRef<str>,
        summary: String,
        remediation: String,
        cx: &mut Context<Self>,
    ) {
        self.toasts_push_marked(
            ToastLevel::Danger,
            crate::i18n::text::shell::error_toast_title(title.as_ref(), &summary),
            Some(remediation),
            None,
            None,
            cx,
        );
    }

    /// 外部/协议错误 Toast：标题模板与标题标签按当前语言渲染，摘要/修复建议原样保留。
    pub(in crate::shell) fn push_error_toast_external(
        &mut self,
        title: crate::i18n::LocalizedStr,
        summary: &str,
        remediation: &str,
        cx: &mut Context<Self>,
    ) {
        // 外部摘要作为原始参数直接嵌入标题模板，不参与词典匹配或二次翻译。
        let title_source = crate::i18n::LocalizedSource::new("legacy.shell.f.error_toast_title")
            .with_ui_str("title", title)
            .with_raw("summary", summary);
        self.toasts_push_marked(
            ToastLevel::Danger,
            title_source.render(),
            Some(remediation.to_owned()),
            Some(title_source),
            None,
            cx,
        );
    }

    /// UI 生成的错误 Toast：摘要与修复建议均为结构化来源（实参显式区分 Raw/Ui）。
    pub(in crate::shell) fn push_error_toast_ui(
        &mut self,
        title: crate::i18n::LocalizedStr,
        summary: crate::i18n::LocalizedSource,
        remediation: crate::i18n::LocalizedSource,
        cx: &mut Context<Self>,
    ) {
        let title_source = crate::i18n::text::shell::error_toast_title_source(
            crate::i18n::LocalizedSource::from_localized(title),
            summary.clone(),
        );
        self.toasts_push_marked(
            ToastLevel::Danger,
            title_source.render(),
            Some(remediation.render()),
            Some(title_source),
            Some(remediation),
            cx,
        );
    }

    /// 原始文本 Toast（不随语言切换重渲染）。
    #[allow(dead_code)]
    pub(in crate::shell) fn toasts_push(
        &mut self,
        level: ToastLevel,
        title: String,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.toasts_push_marked(level, title, detail, None, None, cx);
    }

    /// UI 结构化 Toast（标题与详情均按当前语言渲染）。
    pub(in crate::shell) fn toasts_push_ui(
        &mut self,
        level: ToastLevel,
        title: crate::i18n::LocalizedSource,
        detail: Option<crate::i18n::LocalizedSource>,
        cx: &mut Context<Self>,
    ) {
        let detail_text = detail.as_ref().map(crate::i18n::LocalizedSource::render);
        self.toasts_push_marked(level, title.render(), detail_text, Some(title), detail, cx);
    }

    /// UI 标题 + 原始详情 Toast（例如外部错误/路径原因原样保留）。
    pub(in crate::shell) fn toasts_push_ui_raw_detail(
        &mut self,
        level: ToastLevel,
        title: crate::i18n::LocalizedSource,
        detail: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.toasts_push_marked(level, title.render(), detail, Some(title), None, cx);
    }

    /// 压入带显式来源标记的 Toast；`None` 来源表示外部/原始文本。
    pub(in crate::shell) fn toasts_push_marked(
        &mut self,
        level: ToastLevel,
        title: String,
        detail: Option<String>,
        title_source: Option<crate::i18n::LocalizedSource>,
        detail_source: Option<crate::i18n::LocalizedSource>,
        cx: &mut Context<Self>,
    ) {
        self.state.toasts.push_marked(
            level,
            title,
            detail,
            title_source,
            detail_source,
            self.now_ms,
        );
        let palette = theme_state::current(cx).palette();
        self.overlay_host
            .update(cx, |host, cx| host.sync(&self.state, palette, cx));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::PreviewTimeline;
    use crate::shell::WorkbenchShell;
    use crate::timeline::model::TimelineSnapshot;
    use gpui::{
        Bounds, Modifiers, Pixels, Size, TestAppContext, VisualTestContext, WindowHandle, size,
    };
    use soxu_ui::theme::state::ThemeMode;

    const LONG_TOAST: &str = concat!(
        "toast-错误 · 保存偏好失败：无法写入当前工作区的界面偏好，请检查配置目录权限后重试",
        "\nsettings/workbench/",
        "very_long_preference_identifier_without_spaces_0123456789abcdefghijklmnopqrstuvwxyz",
        "_0123456789abcdefghijklmnopqrstuvwxyz/config.toml",
    );

    fn open_workbench(
        cx: &mut TestAppContext,
        viewport: Size<Pixels>,
    ) -> WindowHandle<WorkbenchShell> {
        cx.update(|app| {
            soxu_ui::init(app);
            app.set_reduce_motion(true);
            app.set_global(PreviewTimeline(TimelineSnapshot::default()));
        });
        cx.open_window(viewport, WorkbenchShell::new)
    }

    fn draw(visual: &mut VisualTestContext) {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
        visual.run_until_parked();
    }

    fn assert_toast_layout(
        visual: &mut VisualTestContext,
        viewport: Size<Pixels>,
    ) -> (Bounds<Pixels>, Bounds<Pixels>) {
        let host = visual.debug_bounds("workbench-toasts").expect("Toast 容器");
        let row = visual.debug_bounds("toast-row:1").expect("Toast 行");
        let body = visual.debug_bounds("toast-1").expect("Toast 主体");
        let close = visual.debug_bounds("toast-1-close").expect("内置关闭键");
        let margin = px(spacing::SPACE_4_PX);
        let tolerance = px(1.0);
        for bounds in [host, row, body] {
            assert!(bounds.left() >= px(0.0) && bounds.right() <= viewport.width);
            assert!(bounds.top() >= px(0.0) && bounds.bottom() <= viewport.height);
            assert!(bounds.size.width > px(0.0) && bounds.size.height > px(0.0));
        }
        let composer = visual.debug_bounds("composer-frame").expect("输入舱外框");
        let expected_center = composer.center().x;
        assert!(
            (body.center().x - expected_center).abs() <= px(2.0),
            "Toast 卡片必须水平居中：body={body:?} center={expected_center:?}"
        );
        assert!(
            host.bottom() + px(TOAST_BOTTOM_GAP_PX) <= composer.top() + tolerance,
            "Toast 必须在输入舱上方且不重叠：host={host:?} composer={composer:?}"
        );
        assert!(body.bottom() < composer.top(), "进场位移也不得遮挡输入舱");
        assert!(
            row.left() >= margin - tolerance && row.right() <= viewport.width - margin + tolerance
        );
        assert!(body.left() >= row.left() && body.right() <= row.right());
        assert!(body.size.width <= px(TOAST_MAX_WIDTH_PX) + tolerance);
        assert!(body.size.width <= viewport.width - margin * 2.0 + tolerance);
        assert!(
            close.left() >= body.left()
                && close.right() <= body.right()
                && close.top() >= body.top()
                && close.bottom() <= body.bottom(),
            "关闭键必须内置于卡片内部：close={close:?} body={body:?}"
        );
        assert_eq!(close.size, size(px(20.0), px(20.0)));
        (body, close)
    }

    fn assert_long_error_toast_fits(cx: &mut TestAppContext, viewport: Size<Pixels>) {
        let handle = open_workbench(cx, viewport);
        let (summary, detail) = LONG_TOAST
            .strip_prefix("toast-错误 · 保存偏好失败：")
            .and_then(|message| message.split_once('\n'))
            .expect("测试消息包含错误摘要与详情");
        handle
            .update(cx, |shell, _, cx| {
                theme_state::set_preference(ThemeMode::Light, cx);
                shell.push_error_toast("保存偏好失败", summary.into(), detail.into(), cx);
            })
            .expect("推送错误 Toast");
        let mut visual = VisualTestContext::from_window(*handle, cx);
        draw(&mut visual);
        assert_toast_layout(&mut visual, viewport);
    }

    #[gpui::test]
    fn long_error_toast_fits_standard_viewport(cx: &mut TestAppContext) {
        assert_long_error_toast_fits(cx, size(px(1280.0), px(720.0)));
    }

    #[gpui::test]
    fn long_error_toast_fits_narrow_viewport(cx: &mut TestAppContext) {
        assert_long_error_toast_fits(cx, size(px(360.0), px(480.0)));
    }

    #[gpui::test]
    fn conversation_error_toast_reserves_space_above_composer(cx: &mut TestAppContext) {
        use crate::timeline::model::{TimelineRow, TimelineRowKind, TurnSnapshot};

        let viewport = size(px(1280.0), px(720.0));
        cx.update(|app| {
            soxu_ui::init(app);
            app.set_reduce_motion(true);
            app.set_global(PreviewTimeline(TimelineSnapshot::new(
                vec![TurnSnapshot::new(1, 0, "Prompt", 0)],
                vec![TimelineRow::new(
                    1,
                    TimelineRowKind::UserMessage,
                    "Prompt",
                    1,
                )],
                None,
            )));
        });
        let handle = cx.open_window(viewport, WorkbenchShell::new);
        handle
            .update(cx, |shell, _, cx| {
                shell.push_error_toast("保存失败", "错误摘要".into(), "请重试".into(), cx);
            })
            .expect("推送对话态错误 Toast");
        let mut visual = VisualTestContext::from_window(*handle, cx);
        draw(&mut visual);
        assert!(visual.debug_bounds("timeline-viewport").is_some());
        assert_toast_layout(&mut visual, viewport);
    }

    #[gpui::test]
    fn short_toast_keeps_intrinsic_width_and_can_be_dismissed(cx: &mut TestAppContext) {
        let viewport = size(px(1280.0), px(720.0));
        let handle = open_workbench(cx, viewport);
        cx.update(|app| app.set_reduce_motion(false));
        handle
            .update(cx, |shell, _, cx| {
                shell.state.reduce_motion = false;
                shell.toasts_push(ToastLevel::Success, "已保存".into(), None, cx);
            })
            .expect("推送成功 Toast");
        let mut visual = VisualTestContext::from_window(*handle, cx);
        draw(&mut visual);
        let (body, dismiss) = assert_toast_layout(&mut visual, viewport);
        assert!(body.size.width < px(TOAST_MAX_WIDTH_PX / 2.0));

        visual.simulate_click(dismiss.center(), Modifiers::none());
        draw(&mut visual);
        assert!(
            visual.debug_bounds("toast-row:1").is_some(),
            "点击关闭后应保留退场窗口而不是立即闪没"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(TOAST_EXIT_MS + 20));
        for _ in 0..4 {
            visual.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
            visual.run_until_parked();
        }
        handle
            .update(cx, |shell, _, _| assert!(shell.state.toasts.is_empty()))
            .expect("退场结束后清空 Toast 队列");
        assert!(visual.debug_bounds("workbench-toasts").is_none());
    }

    #[gpui::test]
    fn stacked_toasts_dismiss_independently_through_unique_close_targets(cx: &mut TestAppContext) {
        let viewport = size(px(1280.0), px(720.0));
        let handle = open_workbench(cx, viewport);
        handle
            .update(cx, |shell, _, cx| {
                shell.toasts_push(ToastLevel::Success, "第一条".into(), None, cx);
                shell.toasts_push(ToastLevel::Info, "第二条".into(), None, cx);
            })
            .expect("推送两条同关闭文案 Toast");
        let mut visual = VisualTestContext::from_window(*handle, cx);
        draw(&mut visual);
        let first = visual.debug_bounds("toast-1").expect("第一条主体");
        let second = visual.debug_bounds("toast-2").expect("第二条主体");
        let first_close = visual.debug_bounds("toast-1-close").expect("第一条关闭键");
        let second_close = visual.debug_bounds("toast-2-close").expect("第二条关闭键");
        assert!(
            first_close.top() >= first.top()
                && first_close.bottom() <= first.bottom()
                && second_close.top() >= second.top()
                && second_close.bottom() <= second.bottom(),
            "每条 Toast 的关闭键必须落在各自卡片内"
        );
        visual.simulate_click(first_close.center(), Modifiers::none());
        draw(&mut visual);
        handle
            .update(cx, |shell, _, _| {
                let ids: Vec<u64> = shell.state.toasts.iter().map(|toast| toast.id).collect();
                assert_eq!(ids, vec![2], "关闭第一条不得误关第二条");
            })
            .expect("读取剩余 Toast");
        assert!(visual.debug_bounds("toast-1").is_none());
        assert!(visual.debug_bounds("toast-2").is_some());
        let second_close = visual.debug_bounds("toast-2-close").expect("剩余关闭键");
        visual.simulate_click(second_close.center(), Modifiers::none());
        draw(&mut visual);
        handle
            .update(cx, |shell, _, _| {
                assert!(shell.state.toasts.is_empty(), "第二条也应独立关闭");
            })
            .expect("读取清空后的 Toast 队列");
    }

    #[gpui::test]
    fn conversation_toasts_fit_with_subagent_rail_on_short_viewport(cx: &mut TestAppContext) {
        use crate::daemon::{DaemonStatus, DaemonUpdate};
        use crate::preview::PreviewTimeline;
        use crate::shell::WorkbenchShell;
        use crate::timeline::model::{TimelineRow, TimelineRowKind, TurnSnapshot};
        use soxu_protocol::{SubagentStatus, SubagentSummary};
        use std::sync::Arc;

        let viewport = size(px(800.0), px(480.0));
        let preview_timeline = TimelineSnapshot::new(
            vec![TurnSnapshot::new(1, 0, "Prompt", 0)],
            vec![TimelineRow::new(
                1,
                TimelineRowKind::UserMessage,
                "Prompt",
                1,
            )],
            None,
        );
        cx.update(|app| {
            soxu_ui::init(app);
            app.set_reduce_motion(true);
            app.set_global(PreviewTimeline(preview_timeline.clone()));
        });
        let handle = cx.open_window(viewport, |window, cx| {
            let mut shell = WorkbenchShell::new(window, cx);
            shell.state.reduce_motion = true;
            shell
        });
        let mut snapshot = crate::shell::tests::refresh_fixture("s1");
        snapshot.subagents = vec![SubagentSummary {
            subagent_id: "sub-1".into(),
            parent_session_id: "s1".into(),
            agent_id: "claude".into(),
            model_id: "model".into(),
            task_title: "子任务".into(),
            status: SubagentStatus::Running,
            elapsed_sec: 3,
            recent_activities: Vec::new(),
            detached_session_id: None,
        }];
        handle
            .update(cx, |shell, window, cx| {
                shell.apply_daemon_update(
                    DaemonUpdate::Snapshot {
                        snapshot: Arc::new(snapshot),
                        status: DaemonStatus::default(),
                    },
                    window,
                    cx,
                );
                // 预览夹具没有运行时消息流，快照同步会把时间线刷新为空；此处保底写回
                // 预览行，让本测试聚焦「子代理栏可见的常规会话画布」下的 Toast 布局。
                shell.timeline.update(cx, |timeline, cx| {
                    timeline.apply_snapshot(preview_timeline.clone(), cx);
                });
                shell.timeline_dirty = false;
                shell.force_timeline_flush = false;
            })
            .expect("注入子代理投影快照");
        let detail = "settings/workbench/very_long_preference_identifier_without_spaces_\
                      0123456789abcdefghijklmnopqrstuvwxyz_0123456789abcdefghijklmnopqrstuvwxyz/\
                      config.toml";
        handle
            .update(cx, |shell, _, cx| {
                for index in 0..3 {
                    shell.push_error_toast(
                        format!("保存偏好失败 {}", index + 1),
                        "无法写入当前工作区的界面偏好，请检查配置目录权限后重试".into(),
                        detail.into(),
                        cx,
                    );
                }
            })
            .expect("推送三条长 Toast");
        let mut visual = VisualTestContext::from_window(*handle, cx);
        draw(&mut visual);

        let tolerance = px(1.0);
        let rail = visual
            .debug_bounds("workbench-subagent-rail")
            .expect("子代理栏必须可见");
        assert_eq!(rail.size.height, px(32.0));
        let composer = visual.debug_bounds("composer-frame").expect("输入舱外框");
        let host = visual.debug_bounds("workbench-toasts").expect("Toast 容器");
        assert!(
            composer.left() >= px(0.0)
                && composer.right() <= viewport.width + tolerance
                && composer.top() >= px(0.0)
                && composer.bottom() <= viewport.height + tolerance,
            "800×480 下输入舱必须完整落在可视区域内：{composer:?}"
        );
        assert!(
            host.left() >= px(0.0)
                && host.right() <= viewport.width + tolerance
                && host.top() >= rail.bottom() - tolerance
                && host.bottom() <= viewport.height + tolerance,
            "Toast 容器不得被画布裁出且必须位于子代理栏下方：host={host:?} rail={rail:?}"
        );
        assert!(
            host.bottom() <= composer.top() + tolerance,
            "Toast 容器不得遮挡输入舱：host={host:?} composer={composer:?}"
        );
        let timeline = visual
            .debug_bounds("timeline-viewport")
            .expect("时间线视口");
        assert!(
            timeline.bottom() <= host.top() + tolerance,
            "时间线不得与 Toast 重叠：timeline={timeline:?} host={host:?}"
        );
        let first_row = visual.debug_bounds("toast-row:1").expect("第一条 Toast 行");
        assert!(
            (first_row.top() - host.top()).abs() <= tolerance
                && first_row.bottom() > host.top() + px(1.0),
            "首条 Toast 必须从宿主可视区顶部开始展示：row={first_row:?} host={host:?}"
        );
        let last_before = visual.debug_bounds("toast-row:3").expect("第三条 Toast 行");
        assert!(
            last_before.bottom() > host.bottom() + tolerance,
            "多条 Toast 夹具必须超出宿主高度以触发内部滚动：last={last_before:?} host={host:?}"
        );
        visual.simulate_event(gpui::ScrollEvent {
            position: host.center(),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.0), px(-2000.0))),
            modifiers: Modifiers::none(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        visual.run_until_parked();
        let host_after = visual
            .debug_bounds("workbench-toasts")
            .expect("滚动后的 Toast 容器");
        let last_after = visual
            .debug_bounds("toast-row:3")
            .expect("滚动后的第三条 Toast 行");
        let last_body = visual
            .debug_bounds("toast-3")
            .expect("滚动后的第三条 Toast 主体");
        assert!(
            last_after.bottom() <= host_after.bottom() + tolerance
                && last_after.bottom() > host_after.top()
                && last_body.bottom() <= host_after.bottom() + tolerance,
            "Toast 容器必须可滚动到底且不被画布裁切：row={last_after:?} body={last_body:?} host={host_after:?}"
        );
        let composer_after = visual
            .debug_bounds("composer-frame")
            .expect("滚动后的输入舱外框");
        assert!(
            composer_after.bottom() <= viewport.height + tolerance
                && composer_after.top() >= host_after.bottom() - tolerance,
            "Toast 滚动后输入舱仍完整可见且不被遮挡：composer={composer_after:?} host={host_after:?}"
        );
    }

    #[gpui::test]
    fn toasts_paint_and_hit_test_above_settings_modal_and_drawer(cx: &mut TestAppContext) {
        use crate::modals::ModalKind;
        use crate::shell::WorkbenchShell;
        use crate::ui::overlay::OverlayKind;
        use crate::ui::state::WorkbenchAction;
        use crate::ui::views::WorkbenchHost;

        let viewport = size(px(800.0), px(480.0));
        let handle = open_workbench(cx, viewport);
        let mut visual = VisualTestContext::from_window(*handle, cx);
        macro_rules! dismiss_toast_above {
            ($id:literal, $label:expr, $overlay_open:expr, $host_visible:expr) => {{
                draw(&mut visual);
                let close = visual
                    .debug_bounds(concat!("toast-", $id, "-close"))
                    .unwrap_or_else(|| panic!("{}：Toast 关闭键必须可见", $label));
                let body = visual
                    .debug_bounds(concat!("toast-", $id))
                    .unwrap_or_else(|| panic!("{}：Toast 主体必须可见", $label));
                assert!(
                    close.top() >= body.top() && close.bottom() <= body.bottom(),
                    "{}：关闭键必须位于 Toast 卡片内部：close={close:?} body={body:?}",
                    $label
                );
                visual.simulate_click(close.center(), Modifiers::none());
                draw(&mut visual);
                handle
                    .update(cx, |shell, _, cx| {
                        assert!(
                            ($overlay_open)(shell),
                            "{}：覆盖层必须仍处于打开状态",
                            $label
                        );
                        assert!(
                            shell.state.toasts.is_empty(),
                            "{}：点击关闭键必须命中顶层 Toast，而不是被覆盖层遮罩吞掉",
                            $label
                        );
                        if $host_visible {
                            assert!(
                                shell.overlay_host.read(cx).is_visible(),
                                "{}：覆盖层仍在时浮层宿主保持可见",
                                $label
                            );
                        }
                    })
                    .ok();
                assert!(
                    visual.debug_bounds(concat!("toast-", $id)).is_none(),
                    "{}：Toast 关闭后不得残留重复节点",
                    $label
                );
            }};
        }

        handle
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
                shell.toasts_push(ToastLevel::Success, "设置已保存".into(), None, cx);
            })
            .expect("打开设置并推送 Toast");
        handle
            .update(cx, |shell, _, _| {
                assert!(shell.state.settings().is_open());
            })
            .ok();
        dismiss_toast_above!(
            1,
            "设置",
            |shell: &WorkbenchShell| shell.state.settings().is_open(),
            true
        );

        handle
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(WorkbenchAction::CloseSettings, window, cx);
                shell.dispatch_workbench(
                    WorkbenchAction::OpenModal(ModalKind::Pairing),
                    window,
                    cx,
                );
                shell.toasts_push(ToastLevel::Success, "已提交".into(), None, cx);
            })
            .expect("打开模态并推送 Toast");
        dismiss_toast_above!(
            2,
            "模态",
            |shell: &WorkbenchShell| shell.state.overlay.modals().kind()
                == Some(ModalKind::Pairing),
            true
        );

        handle
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(WorkbenchAction::CloseModal, window, cx);
                shell.dispatch_workbench(
                    WorkbenchAction::ToggleDrawer(OverlayKind::LeftDrawer),
                    window,
                    cx,
                );
                shell.toasts_push(ToastLevel::Success, "已复制".into(), None, cx);
            })
            .expect("打开抽屉并推送 Toast");
        dismiss_toast_above!(
            3,
            "抽屉",
            |shell: &WorkbenchShell| shell.state.overlay.left_drawer_open(),
            false
        );
        assert!(
            visual.debug_bounds("left-drawer").is_some(),
            "关闭 Toast 后左侧抽屉节点仍在，未被误关"
        );
    }

    #[gpui::test]
    fn overlay_host_is_visible_ignores_toast_only_state(cx: &mut TestAppContext) {
        use crate::modals::ModalKind;
        use crate::ui::state::WorkbenchAction;
        use crate::ui::views::WorkbenchHost;

        let viewport = size(px(1280.0), px(720.0));
        let handle = open_workbench(cx, viewport);
        let mut visual = VisualTestContext::from_window(*handle, cx);
        draw(&mut visual);
        handle
            .update(cx, |shell, _, cx| {
                shell.toasts_push(ToastLevel::Success, "仅 Toast".into(), None, cx);
                assert!(
                    !shell.overlay_host.read(cx).is_visible(),
                    "仅剩 Toast 时不得挂载整窗 deferred 浮层宿主"
                );
            })
            .expect("推送 Toast 并检查可见性");
        draw(&mut visual);
        assert!(
            visual.debug_bounds("workbench-toasts").is_some(),
            "Toast 仍由主画布独立渲染"
        );
        handle
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(
                    WorkbenchAction::OpenModal(ModalKind::Pairing),
                    window,
                    cx,
                );
                assert!(
                    shell.overlay_host.read(cx).is_visible(),
                    "有模态层时浮层宿主必须可见"
                );
            })
            .expect("打开模态并检查可见性");
    }
}

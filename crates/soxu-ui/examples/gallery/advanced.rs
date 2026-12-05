use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    AppContext as _, Context, CursorStyle, Entity, FocusHandle, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, ScrollHandle, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, div, prelude::FluentBuilder as _,
};
use soxu_ui::{
    Icon, ThemeState,
    components::{
        Button, ButtonVariant, Card, CodeRole, CodeSpan, CodeView, Dialog, HoverExpandDock,
        IconButton, SettingRow, Toast,
    },
    motion::WidthTween,
    px,
    scrollbar::{self, ScrollArea, ScrollbarState},
    sp,
    splitter::{Splitter, clamp_drag},
    theme::{
        state,
        tokens::{motion, radius, spacing},
    },
};

use super::{
    Gallery, LONG_LABEL, action, caption, change, column, example, hover_tip, panel, row, section,
};

const CODE_HEIGHT: f32 = 136.0;
const CODE_WIDTH: f32 = 640.0;
const SPLIT_MIN: f32 = 80.0;
const SPLIT_MAX: f32 = 400.0;
const SPLIT_RESET: f32 = 128.0;
const SPLIT_HIT: f32 = 8.0;
const SPLIT_HEIGHT: f32 = 96.0;

pub(super) struct Advanced {
    pub(super) dialog_trigger: FocusHandle,
    pub(super) dialog_close: FocusHandle,
    pub(super) dialog_open: bool,
    dialog_dismissed: bool,
    toast: Option<bool>,
    split: Entity<SplitPreview>,
    pub(super) code: Entity<CodeSample>,
}

impl Advanced {
    pub(super) fn new(cx: &mut Context<Gallery>) -> Self {
        Self {
            dialog_trigger: cx.focus_handle(),
            dialog_close: cx.focus_handle(),
            dialog_open: false,
            dialog_dismissed: false,
            toast: None,
            split: cx.new(|_| SplitPreview::new()),
            code: cx.new(CodeSample::new),
        }
    }
}

impl Gallery {
    pub(super) fn render_advanced(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let advanced = &self.advanced;
        let layout = Card::new("layout-card").selected(true).child(
            column(spacing::SPACE_2_PX)
                .child("Card / SettingRow")
                .child(
                    SettingRow::new("long-setting", "窄宽排版")
                        .description(LONG_LABEL)
                        .control(
                            IconButton::new("setting-row-help", Icon::Info, "排版说明").on_click(
                                action(cx, |this, _, _| this.advanced.toast = Some(false)),
                            ),
                        ),
                ),
        );
        let overlay = column(spacing::SPACE_2_PX)
            .child(
                row()
                    .child(example(
                        "gallery-dialog-trigger",
                        Button::new("dialog-open", "打开模态对话框")
                            .focus(advanced.dialog_trigger.clone())
                            .on_click(action(cx, |this, _, _| this.advanced.dialog_open = true)),
                    ))
                    .child(hover_tip(
                        "advanced-tip",
                        "这是 Soxu 的 Tooltip",
                        Button::new("tooltip-trigger", "悬停查看提示")
                            .variant(ButtonVariant::Ghost),
                    )),
            )
            .child(caption(
                palette,
                if advanced.dialog_dismissed {
                    "对话框已关闭 · 焦点返回触发按钮"
                } else {
                    "对话框支持 Tab、Esc 和遮罩关闭"
                },
            ));
        let toast = column(spacing::SPACE_2_PX)
            .child(
                row()
                    .child(
                        Button::new("toast-status", "显示通知")
                            .variant(ButtonVariant::Secondary)
                            .on_click(action(cx, |this, _, _| this.advanced.toast = Some(false))),
                    )
                    .child(
                        Button::new("toast-alert", "显示警报")
                            .variant(ButtonVariant::Danger)
                            .on_click(action(cx, |this, _, _| this.advanced.toast = Some(true))),
                    ),
            )
            .when_some(advanced.toast, |layout, alert| {
                layout.child(
                    row()
                        .child(Toast::new(
                            if alert {
                                "警报 · 需要确认"
                            } else {
                                "通知 · 预览已更新"
                            },
                            alert,
                        ))
                        .child(
                            IconButton::new("toast-close", Icon::X, "关闭提示")
                                .on_click(action(cx, |this, _, _| this.advanced.toast = None)),
                        ),
                )
            });
        let dock = HoverExpandDock::new("gallery-dock", Icon::LayoutGrid, "更多操作")
            .child(
                IconButton::new("dock-info", Icon::Info, "显示通知")
                    .on_click(action(cx, |this, _, _| this.advanced.toast = Some(false))),
            )
            .child(
                IconButton::new("dock-alert", Icon::Plus, "显示警报")
                    .on_click(action(cx, |this, _, _| this.advanced.toast = Some(true))),
            );
        let scroll_items =
            div()
                .id("inner-scroll-items")
                .min_w_0()
                .min_h_0()
                .children((1_usize..=16).map(|index| {
                    SettingRow::new(("scroll-row", index), format!("滚动条示例 · 第 {index} 行"))
                }));
        let scroll_example = column(spacing::SPACE_2_PX)
            .child(caption(palette, "在此滚动，抵达边界后继续滚动外层页面"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .h(px(156.0))
                    .min_w_0()
                    .min_h_0()
                    .bg(palette.surface_inset)
                    .rounded(px(radius::RADIUS_MD_PX))
                    .child(ScrollArea::new("inner-scroll", scroll_items)),
            );
        let viewport_width = f32::from(window.viewport_size().width);
        let preview_width = if self.narrow {
            super::NARROW_WIDTH
        } else {
            super::REGULAR_WIDTH
        };
        let split_limit = (viewport_width - 2.0 * spacing::SPACE_4_PX).min(preview_width)
            - 2.0 * spacing::SPACE_4_PX
            - 2.0
            - SPLIT_HIT
            - SPLIT_MIN;
        let split = column(spacing::SPACE_2_PX)
            .child(caption(palette, "拖动分隔线调整宽度，双击复位"))
            .child(SplitLayout {
                view: advanced.split.clone(),
                limit: split_limit.clamp(SPLIT_MIN, SPLIT_MAX),
                reduced: self.reduce_preview,
            });
        let code_style = div()
            .w_full()
            .min_w_0()
            .min_h_0()
            .h(px(CODE_HEIGHT))
            .style()
            .clone();
        section(
            "gallery-advanced",
            "布局与高级",
            column(spacing::SPACE_3_PX)
                .child(layout)
                .child(panel("overlay-panel", "Dialog / Tooltip", overlay))
                .child(panel("toast-panel", "Toast", toast))
                .child(panel(
                    "dock-panel",
                    "HoverExpandDock",
                    row()
                        .child(dock)
                        .child(caption(palette, "悬停展开更多操作")),
                ))
                .child(panel(
                    "code-panel",
                    "CodeView",
                    advanced.code.clone().cached(code_style),
                ))
                .child(panel("scroll-panel", "OverlayScrollbar", scroll_example))
                .child(panel("split-panel", "Splitter", split)),
        )
    }

    fn close_dialog(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.advanced.dialog_open = false;
        self.advanced.dialog_dismissed = true;
    }

    pub(super) fn render_dialog(&self, cx: &Context<Self>) -> Dialog {
        Dialog::new("gallery-dialog")
            .open(self.advanced.dialog_open)
            .initial_focus(self.advanced.dialog_close.clone())
            .on_dismiss(action(cx, Self::close_dialog))
            .child(
                column(spacing::SPACE_3_PX)
                    .w(px(224.0))
                    .child("模态对话框")
                    .child("按 Tab 可在对话框内循环，按 Esc 或点击遮罩可关闭。")
                    .child(
                        row()
                            .child(
                                Button::new("modal-close", "关闭")
                                    .focus(self.advanced.dialog_close.clone())
                                    .on_click(action(cx, Self::close_dialog)),
                            )
                            .child(
                                Button::new("modal-confirm", "确认")
                                    .variant(ButtonVariant::Secondary)
                                    .on_click(action(cx, Self::close_dialog)),
                            ),
                    ),
            )
    }
}

#[derive(gpui::IntoElement)]
struct SplitLayout {
    view: Entity<SplitPreview>,
    limit: f32,
    reduced: bool,
}

impl gpui::RenderOnce for SplitLayout {
    fn render(self, _: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        // 由窗口规格或预览开关驱动，仅在父渲染时同步约束。
        self.view.update(cx, |view, cx| {
            if (view.limit, view.reduced) != (self.limit, self.reduced) {
                view.limit = self.limit;
                view.reduced = self.reduced;
                cx.notify();
            }
        });
        self.view
    }
}

struct SplitPreview {
    target: f32,
    width: WidthTween,
    drag: Option<(f32, f32)>,
    limit: f32,
    reduced: bool,
}

impl SplitPreview {
    fn new() -> Self {
        Self {
            target: SPLIT_RESET,
            width: WidthTween::new(
                SPLIT_RESET,
                Duration::from_millis(motion::PANEL_DURATION_MS),
                Instant::now(),
            ),
            drag: None,
            limit: SPLIT_MAX,
            reduced: false,
        }
    }
}

impl Render for SplitPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let width = if self.drag.is_some() {
            self.target
        } else {
            self.width.width(now, self.reduced || cx.reduce_motion())
        };
        if self.drag.is_none() && width != self.target {
            window.request_animation_frame();
        }
        let palette = state::current(cx).palette();
        let hit = div()
            .flex_none()
            .w(px(SPLIT_HIT))
            .h_full()
            .flex()
            .justify_center();
        let splitter = Splitter::new("gallery-splitter", CursorStyle::ResizeLeftRight, 1.0)
            .dragging(self.drag.is_some())
            .on_start({
                let start = change(cx, move |this, x, _| {
                    let width = width.clamp(SPLIT_MIN, this.limit);
                    this.target = width;
                    this.drag = Some((x, width));
                });
                move |event, window, cx| start(f32::from(event.position.x), window, cx)
            })
            .on_drag({
                let drag = change(cx, |this, x, _| {
                    if let Some((origin, width)) = this.drag {
                        this.target = clamp_drag(width, x - origin, SPLIT_MIN, this.limit);
                    }
                });
                move |event, window, cx| drag(f32::from(event.position.x), window, cx)
            })
            .on_end({
                let end = action(cx, |this, _, _| {
                    this.drag = None;
                    this.width = WidthTween::new(
                        this.target,
                        Duration::from_millis(motion::PANEL_DURATION_MS),
                        Instant::now(),
                    );
                });
                move |_, window, cx| end(window, cx)
            })
            .on_double_click({
                let reset = action(cx, |this, _, _| {
                    this.target = SPLIT_RESET.min(this.limit);
                    this.width.retarget(this.target, Instant::now());
                });
                move |_, window, cx| reset(window, cx)
            })
            .render(hit, div(), window, cx);
        div()
            .flex()
            .w_full()
            .min_w_0()
            .h(px(SPLIT_HEIGHT))
            .child(
                div()
                    .flex_none()
                    .w(px(width.clamp(SPLIT_MIN, self.limit)))
                    .debug_selector(|| "gallery-split-left".into())
                    .overflow_hidden()
                    .bg(palette.surface_inset)
                    .p(sp(spacing::SPACE_2_PX))
                    .truncate()
                    .child("左预览"),
            )
            .child(splitter)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(|| "gallery-split-right".into())
                    .overflow_hidden()
                    .bg(palette.surface_raised)
                    .p(sp(spacing::SPACE_2_PX))
                    .truncate()
                    .child("右预览"),
            )
    }
}

pub(super) struct CodeSample {
    scroll: ScrollHandle,
    bar: Rc<ScrollbarState>,
    _theme: Subscription,
    #[cfg(test)]
    pub(super) renders: usize,
}

impl CodeSample {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            scroll: ScrollHandle::new(),
            bar: ScrollbarState::new(),
            _theme: cx.observe_global::<ThemeState>(|_, cx| cx.notify()),
            #[cfg(test)]
            renders: 0,
        }
    }
}

impl Render for CodeSample {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        use CodeRole::*;
        let line = |spans: &[(&str, CodeRole)]| {
            spans
                .iter()
                .map(|&(text, role)| CodeSpan::new(text, role))
                .collect()
        };
        let lines = vec![
            line(&[("// 左右滚动查看完整行", Comment)]),
            line(&[
                ("fn ", Keyword),
                ("preview", Function),
                ("(theme: ", Plain),
                ("ThemeMode", Type),
                (") {", Operator),
            ]),
            line(&[
                ("    let ", Keyword),
                ("label", Property),
                (" = ", Operator),
                ("\"中英文与 Emoji 🧪 · gallery_theme_preview\"", String),
                (";", Plain),
            ]),
            line(&[
                ("    println!", Macro),
                ("(\"{theme:?} · {label} · {}\", ", String),
                ("42", Number),
                (");", Plain),
            ]),
            line(&[
                ("− ", DiffDeleteGutter),
                ("旧预览", DiffDelete),
                ("  + ", DiffAddGutter),
                ("新预览", DiffAdd),
            ]),
            line(&[("}", Operator)]),
        ];
        let palette = state::current(cx).palette();
        let scroll = self.scroll.clone();
        let content = div()
            .id("code-horizontal")
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_x_scroll()
            .track_scroll(&self.scroll)
            .on_scroll(move |event, window, cx| {
                scrollbar::contain_horizontal_scroll(&scroll, event, window, cx);
            })
            .p(px(spacing::SPACE_2_PX))
            .child(
                div()
                    .w(px(CODE_WIDTH))
                    .flex_none()
                    .child(CodeView::new("gallery-code-view", lines)),
            );
        div()
            .relative()
            .size_full()
            .min_h_0()
            .min_w_0()
            .bg(palette.surface_inset)
            .rounded(px(radius::RADIUS_MD_PX))
            .child(content)
            .child(scrollbar::horizontal(&self.scroll, &self.bar))
    }
}

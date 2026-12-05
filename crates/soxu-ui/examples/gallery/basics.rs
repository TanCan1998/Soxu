use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Pixels, Render,
    RenderOnce, Styled as _, Subscription, Window, div,
};
use soxu_ui::{
    Icon, ThemeState,
    components::{Badge, BadgeTone, Button, ButtonVariant, IconButton, Keycap, StatusDot},
    motion::Pulse,
    px,
    theme::{
        state,
        tokens::{spacing, typography},
    },
};

use super::{
    LONG_LABEL, action, caption, column, example, hover_tip, panel, row, sample_label, secondary_k,
    section,
};

#[derive(gpui::IntoElement)]
pub(super) struct BasicsLayout {
    view: Entity<Basics>,
    width: Pixels,
}

impl BasicsLayout {
    pub(super) fn new(view: Entity<Basics>, width: Pixels) -> Self {
        Self { view, width }
    }
}

impl RenderOnce for BasicsLayout {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if self.view.read(cx).width != self.width {
            self.view.update(cx, |view, cx| {
                view.width = self.width;
                cx.notify();
            });
        }
        self.view
    }
}

pub(super) struct Basics {
    width: Pixels,
    pulse: Entity<Pulse>,
    reduce_preview: bool,
    active_icon: bool,
    pub(super) last_button: &'static str,
    _theme: Subscription,
}

impl Basics {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let color = state::current(cx).palette().semantic_running;
        Self {
            width: Pixels::ZERO,
            pulse: cx.new(|cx| {
                let mut pulse = Pulse::new(color, window, cx);
                pulse.set(true, false, color, cx);
                pulse
            }),
            reduce_preview: false,
            active_icon: true,
            last_button: "尚未触发",
            _theme: cx.observe_global::<ThemeState>(|this, cx| {
                this.sync_pulse(cx);
                cx.notify();
            }),
        }
    }

    pub(super) fn set_reduce_preview(&mut self, reduced: bool, cx: &mut Context<Self>) {
        self.reduce_preview = reduced;
        self.sync_pulse(cx);
    }

    fn sync_pulse(&self, cx: &mut Context<Self>) {
        let color = state::current(cx).palette().semantic_running;
        let reduced = self.reduce_preview;
        self.pulse
            .update(cx, |pulse, cx| pulse.set(true, reduced, color, cx));
    }
}

impl Render for Basics {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let button_width = self.width.min(px(560.0));
        let badge_width = self.width.min(px(440.0));
        let button_label = sample_label(
            window,
            (button_width - px(26.0)).max(Pixels::ZERO),
            typography::TEXT_BODY_PX,
        );
        let badge_label = sample_label(
            window,
            (badge_width - px(14.0)).max(Pixels::ZERO),
            typography::TEXT_MICRO_PX,
        );
        let buttons = row().children(
            [
                ("button-primary", "主要", ButtonVariant::Primary),
                ("button-secondary", "次要", ButtonVariant::Secondary),
                ("button-ghost", "幽灵", ButtonVariant::Ghost),
                ("button-danger", "危险", ButtonVariant::Danger),
            ]
            .map(|(id, label, variant)| {
                Button::new(id, label)
                    .variant(variant)
                    .on_click(action(cx, move |this, _, _| this.last_button = label))
            }),
        );
        let icons = row()
            .child(example(
                "gallery-icon-enabled",
                IconButton::new("icon-default", Icon::Info, "信息")
                    .on_click(action(cx, |this, _, _| this.last_button = "信息")),
            ))
            .child(hover_tip(
                "icon-tip",
                "悬停显示提示",
                IconButton::new("icon-tipped", Icon::Search, "搜索")
                    .on_click(action(cx, |this, _, _| this.last_button = "搜索")),
            ))
            .child(example(
                "gallery-icon-disabled",
                IconButton::new("icon-disabled", Icon::Copy, "复制（禁用）")
                    .on_click(action(cx, |this, _, _| this.last_button = "复制"))
                    .disabled(true),
            ))
            .child(
                IconButton::new("icon-active", Icon::PanelRight, "切换激活态")
                    .selected(self.active_icon)
                    .on_click(action(cx, |this, _, _| {
                        this.active_icon = !this.active_icon
                    })),
            );
        let badges = row().children(
            [
                ("中性", BadgeTone::Neutral),
                ("强调", BadgeTone::Accent),
                ("成功", BadgeTone::Success),
                ("注意", BadgeTone::Warning),
                ("危险", BadgeTone::Danger),
            ]
            .map(|(label, tone)| Badge::new(label, tone)),
        );
        section(
            "gallery-basics",
            "按钮与指示器",
            column(spacing::SPACE_3_PX)
                .child(panel(
                    "button-panel",
                    "Button",
                    column(spacing::SPACE_2_PX)
                        .child(buttons)
                        .child(
                            row()
                                .child(
                                    Button::new("button-icons", "查找")
                                        .leading(Icon::Search)
                                        .trailing(Icon::ChevronRight)
                                        .kbd(secondary_k())
                                        .on_click(action(cx, |this, _, _| {
                                            this.last_button = "查找"
                                        })),
                                )
                                .child(example(
                                    "gallery-button-disabled",
                                    Button::new("button-disabled", "禁用")
                                        .on_click(action(cx, |this, _, _| {
                                            this.last_button = "禁用按钮"
                                        }))
                                        .disabled(true),
                                ))
                                .child(Button::new("button-busy", "处理中…").disabled(true)),
                        )
                        .child(
                            example(
                                "long-button",
                                hover_tip(
                                    "button-long-full",
                                    LONG_LABEL,
                                    Button::new("button-long", button_label)
                                        .variant(ButtonVariant::Secondary)
                                        .on_click(action(cx, |this, _, _| {
                                            this.last_button = "长文案按钮"
                                        })),
                                ),
                            )
                            .w(button_width)
                            .truncate(),
                        )
                        .child(caption(palette, format!("最近触发 · {}", self.last_button))),
                ))
                .child(panel("icon-panel", "IconButton", icons))
                .child(panel(
                    "indicator-panel",
                    "Badge / StatusDot / Pulse / Keycap",
                    column(spacing::SPACE_2_PX)
                        .child(badges)
                        .child(
                            example(
                                "long-badge",
                                hover_tip(
                                    "badge-long-full",
                                    LONG_LABEL,
                                    Badge::new(badge_label, BadgeTone::Neutral),
                                ),
                            )
                            .w(badge_width)
                            .truncate(),
                        )
                        .child(
                            row()
                                .child(StatusDot::new(BadgeTone::Neutral, "静止"))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(spacing::SPACE_1_PX))
                                        .child(self.pulse.clone())
                                        .child(caption(palette, "运行中")),
                                ),
                        )
                        .child(
                            row()
                                .child(Keycap::new("Esc"))
                                .child(Keycap::new(secondary_k())),
                        ),
                )),
        )
    }
}

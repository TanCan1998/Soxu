//! 提示气泡：400ms 延迟、永不抢焦。

use std::time::Duration;

use gpui::{AppContext as _, StatefulInteractiveElement};

use super::common::*;
use crate::theme::rhythm;

/// 悬停触发 Tooltip 的延迟时长（设计契约 `400ms`）。
pub const TOOLTIP_DELAY_MS: u64 = 400;
/// 气泡最大宽度（设计契约 `240px`）。
const TOOLTIP_MAX_WIDTH_PX: f32 = 240.0;

/// 提示气泡：内容为纯文本，读屏朗读为 `Role::Tooltip` 节点名称。
#[derive(gpui::IntoElement)]
pub struct Tooltip {
    text: SharedString,
}

impl Tooltip {
    /// 创建文本提示气泡。
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self { text: text.into() }
    }
}

impl RenderOnce for Tooltip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        // 外层透明间距壳：保证气泡与触发图标保持 8px 垂直呼吸间距。
        let selector = format!("tooltip:{}", self.text);
        div()
            .debug_selector(move || selector)
            .pt(px(rhythm::GAP_INNER_PX))
            .child(
                div()
                    .id(SharedString::from(format!("tooltip-{}", self.text)))
                    .px(px(rhythm::GAP_CARD_PX))
                    .py(px(rhythm::GAP_INNER_PX))
                    .max_w(px(TOOLTIP_MAX_WIDTH_PX))
                    .rounded(px(tokens::radius::RADIUS_SM_PX))
                    .bg(palette.surface_floating)
                    .shadow(crate::theme::elevation::tooltip_elevation(&palette))
                    .border_1()
                    .border_color(palette.border_strong)
                    .text_size(px(tokens::typography::TEXT_CAPTION_PX))
                    .text_color(palette.text_primary)
                    .a11y(gpui::Role::Tooltip, self.text.clone())
                    .child(self.text),
            )
    }
}

/// GPUI 悬浮提示视图壳：只承载 [`Tooltip`]，由原生 tooltip 浮层绘制而不参与焦点树。
struct TooltipView(SharedString);

impl gpui::Render for TooltipView {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        Tooltip::new(self.0.clone())
    }
}

/// 为带稳定 `id` 的可交互元素统一附加延迟 `400ms`、永不抢焦的 Tooltip。
pub trait TooltipExt: StatefulInteractiveElement + Sized {
    /// 配置悬停延迟与只读提示气泡；提示不拦截指针、不进入焦点顺序。
    fn with_tooltip(self, label: impl Into<SharedString>) -> Self {
        let label: SharedString = label.into();
        self.tooltip_show_delay(Duration::from_millis(TOOLTIP_DELAY_MS))
            .tooltip(move |_, cx| cx.new(|_| TooltipView(label.clone())).into())
    }
}

impl<T: StatefulInteractiveElement + Sized> TooltipExt for T {}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Modifiers, point};

    #[test]
    fn tooltip_delay_matches_design_contract() {
        assert_eq!(TOOLTIP_DELAY_MS, 400);
        assert_eq!(TOOLTIP_MAX_WIDTH_PX, 240.0);
    }

    #[gpui::test]
    fn tooltip_never_steals_focus_from_trigger(cx: &mut gpui::TestAppContext) {
        struct Host {
            trigger: FocusHandle,
        }
        impl gpui::Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                div().size_full().child(
                    div()
                        .id("tooltip-host-trigger")
                        .size(px(48.0))
                        .track_focus(&self.trigger)
                        .with_tooltip("说明文字"),
                )
            }
        }
        let (host, cx) = cx.add_window_view(|window, cx| {
            let trigger = cx.focus_handle();
            trigger.focus(window, cx);
            Host { trigger }
        });
        let focus_handle = host.read_with(cx, |host, _| host.trigger.clone());
        cx.run_until_parked();
        assert!(cx.update(|window, _| focus_handle.is_focused(window)));
        cx.simulate_mouse_move(point(px(12.0), px(12.0)), None, Modifiers::none());
        cx.run_until_parked();
        assert!(
            cx.update(|window, _| focus_handle.is_focused(window)),
            "悬停提示不得抢走触发器焦点"
        );
    }
}

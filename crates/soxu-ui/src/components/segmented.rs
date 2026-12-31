//! 分段控制器：等分指示条。

use gpui::FontWeight;

use super::common::*;
use crate::theme::rhythm;

/// 分段控制器：指示条按选中序号等分，弹簧推进由 `with_animation` 驱动。
#[derive(gpui::IntoElement)]
pub struct Segmented {
    id: ElementId,
    items: Vec<SharedString>,
    selected: usize,
    disabled: Vec<usize>,
    width: Pixels,
    change: Option<SelectHandler>,
}

impl Segmented {
    /// 创建等宽分段控件，选中序号由宿主提供。
    pub fn new(
        id: impl Into<ElementId>,
        items: impl IntoIterator<Item = impl Into<SharedString>>,
        selected: usize,
        width: Pixels,
    ) -> Self {
        Self {
            id: id.into(),
            items: items.into_iter().map(Into::into).collect(),
            selected,
            disabled: Vec::new(),
            width,
            change: None,
        }
    }

    /// 禁用指定序号，键盘导航也会跳过该项。
    pub fn disabled(mut self, index: usize) -> Self {
        self.disabled.push(index);
        self
    }

    /// 监听用户选中的分段序号。
    pub fn on_change(mut self, handler: impl Fn(usize, &mut Window, &mut App) + 'static) -> Self {
        self.change = Some(Rc::new(handler));
        self
    }
}

/// 指示条横向偏移：等分宽度乘以选中序号。
pub fn indicator_offset(index: usize, count: usize, width: Pixels) -> Pixels {
    if count == 0 {
        return px(0.0);
    }
    width * (index as f32 / count as f32)
}

impl RenderOnce for Segmented {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use crate::motion::{AnimationExt, SpringAnimation, SpringConfig};
        let palette = state::current(cx).palette();
        let typo = crate::theme::typography::current(cx);
        let count = self.items.len();
        let selected = self.selected.min(count.saturating_sub(1));
        // 外框 1px 边线计入 4px 内缩量；GPUI/Taffy 的绝对定位原点位于边线内侧。
        let inset = px(rhythm::SEGMENTED_PAD_PX - 1.0);
        let inner_width = (self.width - px(rhythm::SEGMENTED_PAD_PX * 2.0)).max(px(0.0));
        let segment_width = inner_width / count.max(1) as f32;
        let mut bar = div()
            .id(self.id.clone())
            .relative()
            .flex()
            .items_center()
            .w(self.width)
            .h(px(rhythm::SEGMENTED_HEIGHT_PX))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .bg(palette.surface_inset)
            .border_1()
            .border_color(palette.border_hairline)
            .p(inset)
            .a11y(
                gpui::Role::RadioGroup,
                crate::labels::current(cx).segmented_aria_label.clone(),
            );
        if count == 0 {
            return bar;
        }
        bar =
            bar.child(
                div()
                    .debug_selector(|| "segmented-thumb".into())
                    .absolute()
                    .top(inset)
                    .left(inset)
                    .w(segment_width)
                    .h(px(rhythm::SEGMENTED_ITEM_HEIGHT_PX))
                    .rounded(px(tokens::radius::RADIUS_SM_PX))
                    .bg(palette.surface_raised)
                    .border_1()
                    .border_color(palette.border_subtle)
                    .shadow(crate::theme::elevation::segment_thumb_elevation(&palette))
                    .with_spring(
                        "indicator",
                        SpringAnimation::new(SpringConfig::new(400.0, 34.0, 1.0))
                            .to(indicator_offset(selected, count, inner_width)),
                        |indicator, x| indicator.ml(x),
                    ),
            );
        let group = self.id.to_string();
        let enabled: Rc<Vec<_>> = Rc::new(
            (0..count)
                .filter(|ix| !self.disabled.contains(ix))
                .collect(),
        );
        for (index, title) in self.items.into_iter().enumerate() {
            let id = ElementId::from(SharedString::from(format!("{group}-item-{index}")));
            let control = control_state(&id, window, cx);
            let picked = index == selected;
            let disabled = self.disabled.contains(&index);
            let focus = control.read(cx).focus.clone();
            let mut cell = div()
                .id(id)
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .w(segment_width)
                .h_full()
                .overflow_hidden()
                .whitespace_nowrap()
                .border_1()
                .border_color(transparent_black())
                .track_focus(&focus.clone().tab_stop(!disabled && self.change.is_some()))
                .debug_selector(|| focused_control_selector(&focus, window))
                .text_size(typo.scaled_px(tokens::typography::TEXT_CODE_PX))
                .font_weight(if picked {
                    FontWeight::MEDIUM
                } else {
                    FontWeight::NORMAL
                })
                .text_color(if picked {
                    palette.text_primary
                } else {
                    palette.text_secondary
                })
                .a11y(gpui::Role::RadioButton, title.clone())
                .aria_selected(picked)
                .child(title);
            if let Some(choose) = self.change.clone().filter(|_| !disabled) {
                let keyboard = choose.clone();
                let enabled = enabled.clone();
                cell = pressable(cell, &control, palette.border_focus_ring, false)
                    .hover(move |style| style.bg(palette.interaction_hover))
                    .on_activate(move |window, cx| choose(index, window, cx))
                    .on_key_down(move |event, window, cx| {
                        if event.keystroke.modifiers.modified() {
                            return;
                        }
                        let position = enabled.iter().position(|ix| *ix == index).unwrap_or(0);
                        let next = match event.keystroke.key.as_str() {
                            "left" => enabled.get(if position == 0 {
                                enabled.len().saturating_sub(1)
                            } else {
                                position - 1
                            }),
                            "right" => enabled.get((position + 1) % enabled.len().max(1)),
                            "home" => enabled.first(),
                            "end" => enabled.last(),
                            _ => None,
                        };
                        if let Some(next) = next {
                            keyboard(*next, window, cx);
                            cx.stop_propagation();
                        }
                    });
            } else {
                cell = cell.a11y_disabled(disabled).tab_stop(false);
            }
            bar = bar.child(cell);
        }
        bar
    }
}

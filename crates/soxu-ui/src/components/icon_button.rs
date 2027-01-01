//! 纯图标按钮：32px 命中区，必须有可读名称、400ms 延迟提示与 Sun↔Moon 旋变过渡。

use std::time::Instant;

use gpui::{Hsla, Transformation, radians, size};

use super::common::*;
use crate::components::tooltip::TooltipExt;

/// Sun↔Moon 图标切换旋变时长（`tokens.motion.themeIconDuration = 280ms`）。
pub const THEME_ICON_MOTION_MS: u64 = tokens::motion::THEME_ICON_DURATION_MS;
/// 切换时缩隐图标的起始缩放比例。
const ICON_SWAP_MIN_SCALE: f32 = 0.55;

#[derive(Default)]
struct IconMotion {
    current: Option<Icon>,
    from: Option<Icon>,
    started: Option<Instant>,
}

#[derive(Clone, Copy)]
enum IconPose {
    Static(Icon),
    Swapping { from: Icon, to: Icon, progress: f32 },
}

/// 纯图标按钮：必须有可读名称，尺寸锁 32px 命中区。
#[derive(gpui::IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    focus: Option<FocusHandle>,
    selected: bool,
    disabled: bool,
    compact: bool,
    show_tooltip: bool,
    click: Option<ClickHandler>,
}

impl IconButton {
    /// 创建带无障碍名称的图标按钮。
    pub fn new(id: impl Into<ElementId>, icon: Icon, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            focus: None,
            selected: false,
            disabled: false,
            compact: false,
            show_tooltip: true,
            click: None,
        }
    }

    /// 使用宿主提供的稳定焦点句柄，供浮层关闭时还焦。
    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// 切换按钮在对应面板显示时的选中外观。
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// 紧凑热区（28×28）：用于狭窄工具栏中与文字操作同行的次级图标键。
    pub fn compact(mut self, compact: bool) -> Self {
        self.compact = compact;
        self
    }

    /// 设置图标按钮是否禁用。
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// 宿主被覆盖时暂停提示注册，保留图标和无障碍名称。
    pub fn show_tooltip(mut self, show: bool) -> Self {
        self.show_tooltip = show;
        self
    }

    /// 设置鼠标、键盘或读屏激活时的处理器。
    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let state = control_state_with_focus(&self.id, self.focus, window, cx);
        let focus = state.read(cx).focus.clone();
        let disabled = self.disabled;
        let click = self.click.clone();
        let label = self.label.clone();
        let pose = icon_pose(&self.id, self.icon, window, cx);
        if matches!(pose, IconPose::Swapping { .. }) {
            window.request_animation_frame();
        }
        let color = palette.text_secondary;
        let mut bar = div()
            .id(self.id)
            .flex()
            .items_center()
            .justify_center()
            .size(px(if self.compact { 28.0 } else { 32.0 }))
            .rounded(px(tokens::radius::RADIUS_MD_PX))
            .border_1()
            .border_color(transparent_black())
            .track_focus(&focus.clone().tab_stop(!disabled))
            .debug_selector(|| focused_control_selector(&focus, window))
            .when(self.show_tooltip, |bar| bar.with_tooltip(label.clone()))
            .bg(if state.read(cx).pressed {
                palette.interaction_pressed
            } else if self.selected {
                palette.interaction_selected
            } else {
                transparent_black()
            })
            .a11y_button(label)
            .child(render_icon(pose, color));
        bar = pressable(bar, &state, palette.border_focus_ring, disabled);
        if !disabled {
            bar = bar.hover(move |style| style.bg(palette.interaction_hover));
        }
        if let Some(click) = click
            && !disabled
        {
            bar = bar.on_activate(move |window, cx| click(window, cx));
        }
        bar
    }
}

fn icon_pose(id: &ElementId, icon: Icon, window: &mut Window, cx: &mut App) -> IconPose {
    let reduced = cx.reduce_motion();
    let now = cx.background_executor().now();
    let motion = window.use_keyed_state(
        SharedString::from(format!("icon-motion-{id:?}")),
        cx,
        |_, _| IconMotion::default(),
    );
    motion.update(cx, |motion, _| {
        if motion.current != Some(icon) {
            let previous = motion.current;
            let animate = !reduced
                && matches!(
                    (previous, icon),
                    (Some(Icon::Sun), Icon::Moon) | (Some(Icon::Moon), Icon::Sun)
                );
            motion.from = if animate { previous } else { None };
            motion.current = Some(icon);
            motion.started = animate.then_some(now);
        }
        let (Some(from), Some(started)) = (motion.from, motion.started) else {
            return IconPose::Static(icon);
        };
        if reduced || from == icon {
            motion.from = None;
            motion.started = None;
            return IconPose::Static(icon);
        }
        let total = THEME_ICON_MOTION_MS.max(1) as f32 / 1000.0;
        let progress =
            (now.saturating_duration_since(started).as_secs_f32() / total).clamp(0.0, 1.0);
        if progress >= 1.0 {
            motion.from = None;
            motion.started = None;
            IconPose::Static(icon)
        } else {
            IconPose::Swapping {
                from,
                to: icon,
                progress,
            }
        }
    })
}

fn render_icon(pose: IconPose, color: Hsla) -> AnyElement {
    match pose {
        IconPose::Static(icon) => icon.render(16.0, color).into_any_element(),
        IconPose::Swapping { from, to, progress } => {
            let eased = crate::motion::ease_out_expo(progress);
            let quarter = std::f32::consts::FRAC_PI_2;
            let (enter_from, leave_to) = if to == Icon::Moon {
                (-quarter, quarter)
            } else {
                (quarter, -quarter)
            };
            let outgoing = from.render(16.0, color).with_transformation(
                Transformation::rotate(radians(leave_to * eased))
                    .with_scaling(size(
                        1.0 - (1.0 - ICON_SWAP_MIN_SCALE) * eased,
                        1.0 - (1.0 - ICON_SWAP_MIN_SCALE) * eased,
                    ))
                    .with_alpha(1.0 - eased),
            );
            let incoming = to.render(16.0, color).with_transformation(
                Transformation::rotate(radians(enter_from * (1.0 - eased)))
                    .with_scaling(size(
                        ICON_SWAP_MIN_SCALE + (1.0 - ICON_SWAP_MIN_SCALE) * eased,
                        ICON_SWAP_MIN_SCALE + (1.0 - ICON_SWAP_MIN_SCALE) * eased,
                    ))
                    .with_alpha(eased),
            );
            div()
                .relative()
                .size(px(16.0))
                .child(outgoing.absolute().top_0().left_0())
                .child(incoming.absolute().top_0().left_0())
                .into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_icon_motion_matches_token_duration() {
        assert_eq!(THEME_ICON_MOTION_MS, 280);
    }
}

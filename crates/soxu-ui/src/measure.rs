//! 在预绘制阶段读取容器的真实布局尺寸，不改变其布局、命中或滚动范围。

use gpui::{App, Bounds, IntoElement, Pixels, RenderOnce, Styled, Window, canvas};

/// 放在 `relative()` 容器中的绝对定位测量层。
#[derive(gpui::IntoElement)]
pub struct PrepaintMeasure<F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static>(F);

impl<F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static> PrepaintMeasure<F> {
    /// 在预绘制时将容器的逻辑像素边界交给回调。
    pub fn new(measure: F) -> Self {
        Self(measure)
    }
}

impl<F: FnOnce(Bounds<Pixels>, &mut Window, &mut App) + 'static> RenderOnce for PrepaintMeasure<F> {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        canvas(self.0, |_, (), _, _| {}).absolute().inset_0()
    }
}

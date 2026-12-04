//! 仅单测使用的实际 Render 调用计数，不统计重复回放缓存的绘制指令。

use gpui::EntityId;
use std::{cell::RefCell, collections::HashMap};

thread_local! {
    static RENDERS: RefCell<HashMap<EntityId, usize>> = RefCell::default();
}

pub fn drawing(id: EntityId) {
    RENDERS.with_borrow_mut(|renders| *renders.entry(id).or_default() += 1);
}

pub fn renders(id: EntityId) -> usize {
    RENDERS.with_borrow(|renders| renders.get(&id).copied().unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{
        AppContext, Context, IntoElement, ParentElement, Render, StyleRefinement, Styled, Window,
        div, px,
    };

    struct Cached;

    impl Render for Cached {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            drawing(cx.entity_id());
            div().child("static child")
        }
    }

    struct Host {
        cached: gpui::Entity<Cached>,
        counter: usize,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(200.0))
                .h(px(100.0))
                .child(self.cached.clone().cached(StyleRefinement::default()))
                .child(div().child(format!("count {}", self.counter)))
        }
    }

    /// 局部重绘门禁：未变的 `.cached()` 子视图在兄弟节点更新时渲染增量必须为 0。
    #[gpui::test]
    fn cached_child_renders_zero_times_on_unrelated_update(cx: &mut gpui::TestAppContext) {
        let cached = cx.new(|_| Cached);
        let id = cached.entity_id();
        let (host, cx) = cx.add_window_view(|_, _| Host { cached, counter: 0 });
        cx.run_until_parked();
        let first = renders(id);
        assert!(first >= 1, "首帧必须真实渲染一次");

        host.update(cx, |host, cx| {
            host.counter += 1;
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(renders(id), first, "兄弟状态变化不得击穿缓存子视图");
    }
}

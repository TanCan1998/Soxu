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

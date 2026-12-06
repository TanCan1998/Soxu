//! 有界动作总线。

use super::*;

/// 动作总线：记录派发历史并转发给 reducer。
///
/// `history` 只保留最近 [`ActionBus::CAPACITY`] 条，供界面证据与回归断言使用
/// （不是日志系统，不落盘）。
#[derive(Debug, Default)]
pub struct ActionBus {
    history: VecDeque<WorkbenchAction>,
}

impl ActionBus {
    /// 历史保留条数。
    pub const CAPACITY: usize = 64;

    /// 空总线。
    pub fn new() -> Self {
        Self::default()
    }

    /// 派发一条动作：执行 reducer 并记录历史。
    pub fn dispatch(
        &mut self,
        state: &mut WorkbenchState,
        action: WorkbenchAction,
        ctx: &ActionContext<'_>,
    ) -> Vec<Effect> {
        if self.history.len() >= Self::CAPACITY {
            self.history.pop_front();
        }
        self.history.push_back(action.clone());
        state.dispatch(action, ctx)
    }

    /// 历史（旧 → 新）。
    pub fn history(&self) -> impl Iterator<Item = &WorkbenchAction> {
        self.history.iter()
    }

    /// 历史条数。
    pub fn len(&self) -> usize {
        self.history.len()
    }

    /// 是否没有历史。
    pub fn is_empty(&self) -> bool {
        self.history.is_empty()
    }
}

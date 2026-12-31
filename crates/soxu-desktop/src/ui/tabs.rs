//! 会话页签模型（`pages/01-desktop-workbench.md` §三）。
//!
//! 语义要点：
//! - **状态圆点在前**：`8×8px` 语义色点由 [`TabStatus`] 决定，不使用顶部色条；
//! - **弹性缩窄**：单页签 `basis 196 / min 116 / max 220`；总数最小宽之和超出可用宽度后
//!   转为横向滚动（右侧 `+` 固定在滚动容器之外）；
//! - **关闭最后一个页签不崩溃**：返回 [`TabCloseOutcome::ClosedLast`]，界面回到空态，
//!   真实输入舱保留无会话草稿；
//! - **选中按 ID 保持**：会话列表刷新（快照/事件）时不得把选中态重置到首行。
//!
//! 本模块纯内存、无 I/O、无 GPU 依赖。

use crate::i18n::LocalizedStr;
use crate::i18n::wave_f1_text as copy;

use std::collections::BTreeSet;

use soxu_protocol::{SessionSummary, TurnLifecycleState, WorkspaceBucket};

/// 页签前状态圆点的语义。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TabStatus {
    /// 运行中（电光蓝呼吸点）。
    Running,
    /// 待人工确认（琥珀）。
    NeedsInput,
    /// 失败（绯红）。
    Failed,
    /// 新完成待查（翠绿）。
    Attention,
    /// 空闲（中性灰）。
    Idle,
}

impl TabStatus {
    /// 由状态桶推导（与左栏状态点同源，避免两套判定）。
    pub fn from_bucket(bucket: WorkspaceBucket) -> Self {
        match bucket {
            WorkspaceBucket::NeedsInput => Self::NeedsInput,
            WorkspaceBucket::Failed => Self::Failed,
            WorkspaceBucket::Running => Self::Running,
            WorkspaceBucket::Attention => Self::Attention,
            WorkspaceBucket::Done => Self::Idle,
        }
    }

    /// 由活跃回合生命周期覆盖状态桶：`Running`/`Preparing` 一律视为运行中。
    pub fn resolve(bucket: WorkspaceBucket, lifecycle: TurnLifecycleState) -> Self {
        match lifecycle {
            TurnLifecycleState::Running | TurnLifecycleState::Preparing => Self::Running,
            TurnLifecycleState::Idle => Self::from_bucket(bucket),
        }
    }

    /// 是否表示「有活跃工作」（决定状态点是否脉冲）。
    pub fn is_busy(self) -> bool {
        matches!(self, Self::Running)
    }

    /// 中文无障碍标签。
    pub const fn label(self) -> LocalizedStr {
        match self {
            Self::Running => copy::ui::STATUS_RUNNING,
            Self::NeedsInput => copy::ui::STATUS_NEEDS_INPUT,
            Self::Failed => copy::ui::STATUS_FAILED,
            Self::Attention => copy::ui::STATUS_ATTENTION,
            Self::Idle => copy::ui::STATUS_IDLE,
        }
    }
}

/// 单个会话页签。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionTab {
    /// 会话标识（选中态跨刷新按它保持）。
    pub session_id: String,
    /// 页签标题。
    pub title: String,
    /// 代理标识（页签内灰字）。
    pub agent_id: String,
    /// 状态圆点。
    pub status: TabStatus,
}

impl SessionTab {
    /// 构造一个页签。
    pub fn new(
        session_id: impl Into<String>,
        title: impl Into<String>,
        agent_id: impl Into<String>,
        status: TabStatus,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            title: title.into(),
            agent_id: agent_id.into(),
            status,
        }
    }

    /// 由协议会话摘要构造（标题为空时回落到代理名，绝不渲染空页签）。
    pub fn from_summary(summary: &SessionSummary) -> Self {
        let title = if summary.title.trim().is_empty() {
            copy::search::session_count(&summary.agent_id)
        } else {
            summary.title.clone()
        };
        Self {
            session_id: summary.session_id.clone(),
            title,
            agent_id: summary.agent_id.clone(),
            status: TabStatus::resolve(summary.bucket, summary.lifecycle),
        }
    }
}

/// 关闭页签的结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabCloseOutcome {
    /// 关闭成功，`active` 为关闭后应选中的页签。
    Closed { active: Option<String> },
    /// 关闭的是最后一个页签：界面回到空态，且**不得**崩溃或留下悬空选中。
    ClosedLast,
    /// 该页签不存在（幂等，不报错）。
    NotFound,
}

/// 页签条几何（宽度分配结果）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TabGeometry {
    /// 单个页签渲染宽度。
    pub tab_width: f32,
    /// 页签条总宽（超出可用宽度即需要横向滚动）。
    pub content_width: f32,
    /// 是否需要横向滚动条。
    pub scrollable: bool,
}

/// 页签条布局常量（`pages/01` §三：`basis 196 / max 220 / min 116`）。
pub const TAB_BASIS_PX: f32 = 196.0;
/// 单页签最小宽度。
pub const TAB_MIN_WIDTH_PX: f32 = 116.0;
/// 单页签最大宽度。
pub const TAB_MAX_WIDTH_PX: f32 = 220.0;
/// 页签条高度，与工作台栏高同源。
pub const TAB_STRIP_HEIGHT_PX: f32 = soxu_ui::rhythm::BAR_HEIGHT_PX;
/// 右侧 `+` 新建按钮占宽（固定在滚动容器之外）。
pub const NEW_TAB_BUTTON_PX: f32 = 32.0;
/// 右侧固定操作组内收件箱 / 历史图标键的独立热区边长。
pub const TAB_FIXED_ACTION_PX: f32 = 28.0;
/// 右侧固定操作组内子项间距。
pub const TAB_FIXED_ACTION_GAP_PX: f32 = 6.0;
/// 右侧固定操作组总占宽：`+`（32）+ 2 ×（28 + 6）。
pub const TAB_FIXED_ACTIONS_WIDTH_PX: f32 =
    NEW_TAB_BUTTON_PX + 2.0 * (TAB_FIXED_ACTION_PX + TAB_FIXED_ACTION_GAP_PX);

/// 会话页签集合。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionTabs {
    tabs: Vec<SessionTab>,
    active: Option<String>,
    closed: BTreeSet<String>,
}

impl SessionTabs {
    /// 空页签条（首次启动/关闭全部后的状态）。
    pub fn new() -> Self {
        Self::default()
    }

    /// 全部页签（渲染顺序即打开顺序）。
    pub fn tabs(&self) -> &[SessionTab] {
        &self.tabs
    }

    /// 页签数量。
    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    /// 是否没有页签（界面显示空态引导页）。
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// 当前选中页签 ID。
    pub fn active_id(&self) -> Option<&str> {
        self.active.as_deref()
    }

    /// 当前选中页签。
    pub fn active_tab(&self) -> Option<&SessionTab> {
        let active = self.active.as_deref()?;
        self.tabs.iter().find(|tab| tab.session_id == active)
    }

    /// 查找页签。
    pub fn tab(&self, session_id: &str) -> Option<&SessionTab> {
        self.tabs.iter().find(|tab| tab.session_id == session_id)
    }

    /// 打开（或聚焦）一个页签：已存在时只切换选中，不重复插入。
    pub fn open(&mut self, tab: SessionTab) -> bool {
        self.closed.remove(&tab.session_id);
        if let Some(existing) = self
            .tabs
            .iter_mut()
            .find(|candidate| candidate.session_id == tab.session_id)
        {
            if existing != &tab {
                *existing = tab;
            }
            self.active = Some(existing.session_id.clone());
            return false;
        }
        self.active = Some(tab.session_id.clone());
        self.tabs.push(tab);
        true
    }

    /// 选中一个已存在的页签；不存在返回 `false` 且不改变选中。
    pub fn activate(&mut self, session_id: &str) -> bool {
        if self.tab(session_id).is_none() {
            return false;
        }
        self.active = Some(session_id.to_owned());
        true
    }

    /// 关闭页签。
    ///
    /// 关闭当前选中页签后，选中态优先落到右邻，其次左邻；关闭最后一个页签时
    /// 选中态必须清空（不得留下指向不存在会话的悬空 ID）。
    pub fn close(&mut self, session_id: &str) -> TabCloseOutcome {
        let Some(index) = self
            .tabs
            .iter()
            .position(|tab| tab.session_id == session_id)
        else {
            return TabCloseOutcome::NotFound;
        };
        let was_active = self.active.as_deref() == Some(session_id);
        self.tabs.remove(index);
        self.closed.insert(session_id.to_owned());
        if self.tabs.is_empty() {
            self.active = None;
            return TabCloseOutcome::ClosedLast;
        }
        if was_active {
            let next = self
                .tabs
                .get(index)
                .or_else(|| self.tabs.get(index.saturating_sub(1)))
                .map(|tab| tab.session_id.clone());
            self.active = next;
        }
        TabCloseOutcome::Closed {
            active: self.active.clone(),
        }
    }

    /// 关闭当前选中页签（`Ctrl+W` 语义）。
    pub fn close_active(&mut self) -> TabCloseOutcome {
        match self.active.clone() {
            Some(id) => self.close(&id),
            None => TabCloseOutcome::NotFound,
        }
    }

    /// `Ctrl+PageUp/PageDown` 语义：在页签间循环切换。
    pub fn cycle_active(&mut self, delta: i32) -> Option<&str> {
        if self.tabs.is_empty() {
            return None;
        }
        let count = self.tabs.len() as i32;
        let current = self
            .active
            .as_deref()
            .and_then(|id| self.tabs.iter().position(|tab| tab.session_id == id))
            .map_or(0, |index| index as i32);
        let next = (current + delta).rem_euclid(count) as usize;
        self.active = Some(self.tabs[next].session_id.clone());
        self.active.as_deref()
    }

    /// 用最新快照同步页签：新增缺失页签、移除已消失页签、按 ID 更新标题与状态。
    ///
    /// 返回 `true` 表示页签集合或内容发生了变化（壳层据此 `cx.notify()`）。
    pub fn sync_from_sessions(&mut self, sessions: &[SessionSummary]) -> bool {
        let live: Vec<&SessionSummary> = sessions.iter().filter(|s| !s.archived).collect();
        self.closed
            .retain(|id| live.iter().any(|session| session.session_id == *id));
        let mut changed = false;

        // 1. 移除已不存在的会话（含归档）。
        let before = self.tabs.len();
        self.tabs.retain(|tab| {
            live.iter()
                .any(|session| session.session_id == tab.session_id)
        });
        if self.tabs.len() != before {
            changed = true;
        }

        // 2. 按快照顺序更新/追加。
        for session in &live {
            if self.closed.contains(&session.session_id) {
                continue;
            }
            let fresh = SessionTab::from_summary(session);
            match self
                .tabs
                .iter_mut()
                .find(|tab| tab.session_id == fresh.session_id)
            {
                Some(existing) => {
                    if existing != &fresh {
                        *existing = fresh;
                        changed = true;
                    }
                }
                None => {
                    self.tabs.push(fresh);
                    changed = true;
                }
            }
        }

        // 3. 选中态收敛：原选中消失时回落到首行；全空时清空。
        if self.tabs.is_empty() {
            if self.active.is_some() {
                self.active = None;
                changed = true;
            }
        } else if self
            .active
            .as_deref()
            .is_none_or(|id| !self.tabs.iter().any(|tab| tab.session_id == id))
        {
            self.active = self.tabs.first().map(|tab| tab.session_id.clone());
            changed = true;
        }

        changed
    }

    /// 页签条几何：给定可用宽度（已扣除右侧固定操作组与内边距）。
    ///
    /// 规则与 `pages/01` §三一致：先按 `basis 196` 均分；均分后小于 `min 116` 时
    /// 改为按最小宽横向滚动；均分后大于 `max 220` 时钳制到 `max`。
    pub fn geometry(&self, available_width: f32) -> TabGeometry {
        let count = self.tabs.len();
        if count == 0 {
            return TabGeometry {
                tab_width: 0.0,
                content_width: 0.0,
                scrollable: false,
            };
        }
        let available = (available_width - TAB_FIXED_ACTIONS_WIDTH_PX).max(0.0);
        let count_f = count as f32;
        let even = (available / count_f).clamp(TAB_MIN_WIDTH_PX, TAB_MAX_WIDTH_PX);
        let content_width = even * count_f;
        TabGeometry {
            tab_width: even,
            content_width,
            scrollable: content_width > available + 0.5,
        }
    }
}

#[cfg(test)]
mod tests;

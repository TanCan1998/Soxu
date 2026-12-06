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
    pub const fn label(self) -> &'static str {
        match self {
            Self::Running => "运行中",
            Self::NeedsInput => "待确认",
            Self::Failed => "失败",
            Self::Attention => "新完成",
            Self::Idle => "空闲",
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
            format!("{} 会话", summary.agent_id)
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
/// 页签条高度（`pages/01` §三：`40px`）。
pub const TAB_STRIP_HEIGHT_PX: f32 = 40.0;
/// 右侧 `+` 新建按钮占宽（固定在滚动容器之外）。
pub const NEW_TAB_BUTTON_PX: f32 = 32.0;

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

    /// 页签条几何：给定可用宽度（已扣除右侧 `+` 按钮与内边距）。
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
        let available = (available_width - NEW_TAB_BUTTON_PX).max(0.0);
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
mod tests {
    use super::*;
    use chrono::Utc;
    use soxu_protocol::{PermissionLevel, SessionTarget};

    fn summary(id: &str, title: &str, bucket: WorkspaceBucket) -> SessionSummary {
        SessionSummary {
            session_id: id.to_owned(),
            target: SessionTarget::QuickChat {
                chat_id: "q1".to_owned(),
            },
            title: title.to_owned(),
            agent_id: "codex".to_owned(),
            model_id: "gpt".to_owned(),
            thinking: None,
            permission: PermissionLevel::Ask,
            lifecycle: TurnLifecycleState::Idle,
            bucket,
            archived: false,
            native_session_id: None,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn status_resolves_from_bucket_and_lifecycle() {
        assert_eq!(
            TabStatus::resolve(WorkspaceBucket::Done, TurnLifecycleState::Running),
            TabStatus::Running,
            "运行中的回合优先于状态桶"
        );
        assert_eq!(
            TabStatus::resolve(WorkspaceBucket::Done, TurnLifecycleState::Preparing),
            TabStatus::Running
        );
        assert_eq!(
            TabStatus::resolve(WorkspaceBucket::NeedsInput, TurnLifecycleState::Idle),
            TabStatus::NeedsInput
        );
        assert_eq!(
            TabStatus::resolve(WorkspaceBucket::Failed, TurnLifecycleState::Idle),
            TabStatus::Failed
        );
        for status in [
            TabStatus::Running,
            TabStatus::NeedsInput,
            TabStatus::Failed,
            TabStatus::Attention,
            TabStatus::Idle,
        ] {
            assert!(!status.label().is_empty());
        }
    }

    #[test]
    fn empty_summary_title_falls_back_to_agent() {
        let tab = SessionTab::from_summary(&summary("s1", "   ", WorkspaceBucket::Done));
        assert_eq!(tab.title, "codex 会话");
    }

    #[test]
    fn sync_adds_updates_and_removes_by_id() {
        let mut tabs = SessionTabs::new();
        assert!(tabs.is_empty());

        let first = vec![
            summary("s1", "协议", WorkspaceBucket::Running),
            summary("s2", "桌面", WorkspaceBucket::Done),
        ];
        assert!(tabs.sync_from_sessions(&first));
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs.active_id(), Some("s1"), "首次同步选中首行");
        assert_eq!(tabs.tab("s1").map(|t| t.status), Some(TabStatus::Running));

        // 选中态跨刷新保持（不回到首行）。
        assert!(tabs.activate("s2"));
        let updated = vec![
            summary("s1", "协议", WorkspaceBucket::Failed),
            summary("s2", "桌面", WorkspaceBucket::Done),
            summary("s3", "移动", WorkspaceBucket::Attention),
        ];
        assert!(tabs.sync_from_sessions(&updated));
        assert_eq!(tabs.active_id(), Some("s2"), "选中态必须按 ID 保持");
        assert_eq!(
            tabs.tab("s1").map(|t| t.status),
            Some(TabStatus::Failed),
            "状态必须随快照更新"
        );

        // 选中会话消失 → 回落到首行。
        let shrunk = vec![summary("s1", "协议", WorkspaceBucket::Failed)];
        assert!(tabs.sync_from_sessions(&shrunk));
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs.active_id(), Some("s1"));

        // 全部归档 → 空页签条，选中态清空。
        let mut archived = summary("s1", "协议", WorkspaceBucket::Failed);
        archived.archived = true;
        assert!(tabs.sync_from_sessions(&[archived]));
        assert!(tabs.is_empty());
        assert_eq!(tabs.active_id(), None);
    }

    #[test]
    fn closing_selects_neighbour_then_clears_on_last() {
        let mut tabs = SessionTabs::new();
        for (id, title) in [("s1", "一"), ("s2", "二"), ("s3", "三")] {
            tabs.open(SessionTab::new(id, title, "codex", TabStatus::Idle));
        }
        assert!(tabs.activate("s2"));

        // 关中间选中项 → 落到右邻。
        assert_eq!(
            tabs.close("s2"),
            TabCloseOutcome::Closed {
                active: Some("s3".to_owned())
            }
        );
        assert_eq!(tabs.active_id(), Some("s3"));

        // 关右端选中项 → 落到左邻。
        assert_eq!(
            tabs.close("s3"),
            TabCloseOutcome::Closed {
                active: Some("s1".to_owned())
            }
        );

        // 关最后一个 → ClosedLast，选中态清空且不 panic。
        assert_eq!(tabs.close("s1"), TabCloseOutcome::ClosedLast);
        assert!(tabs.is_empty());
        assert_eq!(tabs.active_id(), None);
        assert_eq!(tabs.close("s1"), TabCloseOutcome::NotFound);
        assert_eq!(tabs.close_active(), TabCloseOutcome::NotFound);
        assert_eq!(tabs.cycle_active(1), None, "空页签条不得循环出悬空 ID");
    }

    #[test]
    fn open_is_idempotent_and_updates_in_place() {
        let mut tabs = SessionTabs::new();
        assert!(tabs.open(SessionTab::new("s1", "旧标题", "codex", TabStatus::Idle)));
        assert!(!tabs.open(SessionTab::new("s1", "新标题", "codex", TabStatus::Running)));
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs.tab("s1").map(|t| t.title.as_str()), Some("新标题"));
        assert_eq!(tabs.active_id(), Some("s1"));
        assert!(!tabs.activate("missing"));
    }

    #[test]
    fn cycle_wraps_both_directions() {
        let mut tabs = SessionTabs::new();
        for id in ["s1", "s2", "s3"] {
            tabs.open(SessionTab::new(id, id, "codex", TabStatus::Idle));
        }
        assert_eq!(tabs.active_id(), Some("s3"));
        assert_eq!(tabs.cycle_active(1), Some("s1"));
        assert_eq!(tabs.cycle_active(-1), Some("s3"));
    }

    #[test]
    fn geometry_shrinks_then_scrolls() {
        let mut tabs = SessionTabs::new();
        let empty = tabs.geometry(800.0);
        assert_eq!(empty.tab_width, 0.0);
        assert!(!empty.scrollable);

        tabs.open(SessionTab::new("s1", "一", "codex", TabStatus::Idle));
        let single = tabs.geometry(800.0);
        assert_eq!(single.tab_width, TAB_MAX_WIDTH_PX, "宽屏必须钳制到最大宽");
        assert!(!single.scrollable);

        for id in ["s2", "s3"] {
            tabs.open(SessionTab::new(id, id, "codex", TabStatus::Idle));
        }
        // 3 个页签、640 可用（扣 `+` 后 608）：按 flex-1 均分到 202.67，
        // 仍在 [basis, max] 区间内，因此不产生横向滚动。
        let three = tabs.geometry(640.0);
        assert!((three.tab_width - 608.0 / 3.0).abs() < 0.01, "{three:?}");
        assert!(three.tab_width >= TAB_BASIS_PX && three.tab_width <= TAB_MAX_WIDTH_PX);
        assert!(!three.scrollable);

        // 8 个页签、300 可用：均分 33.5 → 钳到 116 并转为横向滚动。
        for index in 4..=8 {
            tabs.open(SessionTab::new(
                format!("s{index}"),
                index.to_string(),
                "codex",
                TabStatus::Idle,
            ));
        }
        let crowded = tabs.geometry(300.0);
        assert_eq!(crowded.tab_width, TAB_MIN_WIDTH_PX);
        assert!(crowded.scrollable);
        assert!((crowded.content_width - TAB_MIN_WIDTH_PX * 8.0).abs() < 0.5);
    }
}

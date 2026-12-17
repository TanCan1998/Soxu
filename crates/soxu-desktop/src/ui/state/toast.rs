//! 提示队列与停留策略。

use super::*;
use crate::i18n::text::state as copy;
use crate::i18n::{LocalizedSource, LocalizedStr};

/// Toast 语义级别。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToastLevel {
    /// 成功。
    Success,
    /// 警告（动作已完成但需注意）。
    Warning,
    /// 危险（动作失败或未开放）。
    Danger,
    /// 信息。
    Info,
}

impl ToastLevel {
    /// 中文标签（无障碍朗读与图标语义）。
    pub const fn label(self) -> LocalizedStr {
        match self {
            Self::Success => copy::TOAST_SUCCESS,
            Self::Warning => copy::TOAST_WARNING,
            Self::Danger => copy::TOAST_ERROR,
            Self::Info => copy::TOAST_INFO,
        }
    }

    /// 自动消退时长（毫秒）。
    pub const fn dwell_ms(self) -> u64 {
        match self {
            Self::Success | Self::Info => 3_200,
            Self::Warning => 4_500,
            Self::Danger => 6_000,
        }
    }
}

/// 一条 Toast。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    /// 稳定标识（手动关闭与自动消退共用）。
    pub id: u64,
    /// 级别。
    pub level: ToastLevel,
    /// 主文案（当前语言渲染结果）。
    pub title: String,
    /// 详细文案（失败时放 `summary_zh` 与 `remediation_zh`）。
    pub detail: Option<String>,
    /// 主文案的显式 UI 结构化来源；`None` 表示外部/原始文本，切换语言时逐字保留。
    pub title_source: Option<LocalizedSource>,
    /// 详细文案的显式 UI 结构化来源；外部文本为 `None`。
    pub detail_source: Option<LocalizedSource>,
    /// 到期时刻（毫秒）。
    pub expires_at_ms: u64,
}

/// Toast 队列：可堆叠、可自动消退、不会被输入舱遮挡（可见数量有上限）。
#[derive(Debug, Default)]
pub struct ToastQueue {
    items: VecDeque<Toast>,
    next_id: u64,
    /// 因超过可见上限而被折叠掉的数量（诊断：说明确实发生过堆叠）。
    folded: u64,
}

impl ToastQueue {
    /// 同时可见的最大条数（超过后旧的先消退，保证不遮住输入舱）。
    pub const MAX_VISIBLE: usize = 3;

    /// 空队列。
    pub fn new() -> Self {
        Self::default()
    }

    /// 压入一条 Toast，返回其 ID；超过可见上限时先淘汰最旧的一条。
    pub fn push(
        &mut self,
        level: ToastLevel,
        title: impl Into<String>,
        detail: Option<String>,
        now_ms: u64,
    ) -> u64 {
        self.push_marked(level, title.into(), detail, None, None, now_ms)
    }

    /// 压入带显式结构化来源的 UI Toast；外部/原始文本实参在源内标记为 Raw。
    pub fn push_ui(
        &mut self,
        level: ToastLevel,
        title: LocalizedSource,
        detail: Option<LocalizedSource>,
        now_ms: u64,
    ) -> u64 {
        let title_text = title.render();
        let detail_text = detail.as_ref().map(LocalizedSource::render);
        self.push_marked(level, title_text, detail_text, Some(title), detail, now_ms)
    }

    /// 压入 UI 标题 + 外部原始详情（如错误修复建议）。
    pub fn push_ui_raw_detail(
        &mut self,
        level: ToastLevel,
        title: LocalizedSource,
        detail: Option<String>,
        now_ms: u64,
    ) -> u64 {
        let title_text = title.render();
        self.push_marked(level, title_text, detail, Some(title), None, now_ms)
    }

    /// 压入标题/详情并显式携带各自的结构化来源（`None` 即原始文本）。
    pub fn push_marked(
        &mut self,
        level: ToastLevel,
        title: String,
        detail: Option<String>,
        title_source: Option<LocalizedSource>,
        detail_source: Option<LocalizedSource>,
        now_ms: u64,
    ) -> u64 {
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        if self.items.len() >= Self::MAX_VISIBLE {
            self.items.pop_front();
            self.folded = self.folded.saturating_add(1);
        }
        self.items.push_back(Toast {
            id,
            level,
            title,
            detail,
            title_source,
            detail_source,
            expires_at_ms: now_ms.saturating_add(level.dwell_ms()),
        });
        id
    }

    /// 手动关闭一条。
    pub fn dismiss(&mut self, id: u64) -> bool {
        let before = self.items.len();
        self.items.retain(|toast| toast.id != id);
        self.items.len() != before
    }

    /// 推进时钟：移除已到期的 Toast，返回移除条数。
    pub fn tick(&mut self, now_ms: u64) -> usize {
        let before = self.items.len();
        self.items.retain(|toast| toast.expires_at_ms > now_ms);
        before - self.items.len()
    }

    /// 全部 Toast（渲染顺序：旧 → 新）。
    pub fn iter(&self) -> impl Iterator<Item = &Toast> {
        self.items.iter()
    }

    /// 条数。
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// 是否为空。
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 被折叠掉的历史条数。
    pub fn folded(&self) -> u64 {
        self.folded
    }

    /// 语言切换后就地重渲染全部 Toast 文案（保留队列与到期时刻）。
    pub fn relocalize_all(&mut self) {
        for toast in &mut self.items {
            if let Some(source) = &toast.title_source {
                toast.title = source.render();
            }
            if let (Some(source), Some(detail)) = (&toast.detail_source, &mut toast.detail) {
                *detail = source.render();
            }
        }
    }

    /// 最近一条（测试与状态栏诊断用）。
    pub fn latest(&self) -> Option<&Toast> {
        self.items.back()
    }
}

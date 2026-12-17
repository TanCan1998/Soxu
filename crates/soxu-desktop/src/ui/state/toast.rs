//! 提示队列与停留策略。

use super::*;
use crate::i18n::LocalizedStr;
use crate::i18n::text::state as copy;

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
    /// 主文案。
    pub title: String,
    /// 详细文案（失败时放 `summary_zh` 与 `remediation_zh`）。
    pub detail: Option<String>,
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
        self.next_id = self.next_id.saturating_add(1);
        let id = self.next_id;
        if self.items.len() >= Self::MAX_VISIBLE {
            self.items.pop_front();
            self.folded = self.folded.saturating_add(1);
        }
        self.items.push_back(Toast {
            id,
            level,
            title: title.into(),
            detail,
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
            crate::i18n::relocalize_owned(&mut toast.title);
            if let Some(detail) = &mut toast.detail {
                crate::i18n::relocalize_owned(detail);
            }
        }
    }

    /// 最近一条（测试与状态栏诊断用）。
    pub fn latest(&self) -> Option<&Toast> {
        self.items.back()
    }
}

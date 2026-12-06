//! 草稿持久化防抖（`250ms`）与单调代次版本（纯内存状态机，零同步 I/O）。
//!
//! 规范来源：`pages/02-composer-and-handoff.md` §5.1「草稿持久化守则」——
//! 文本与附件列表按 `(workspaceId, sessionId)` 以 `250ms` 防抖异步落盘，并附单调
//! `generation` 版本号；切换会话恢复草稿时禁止同步 `fs::stat`。
//!
//! 本模块只负责「何时该落盘、代次是多少、快照长什么样」，真正的 RPC 由视图通过
//! [`crate::composer::ComposerEvent::SaveDraft`] 交给壳层；因此可以纯单测。

use std::time::Duration;

use chrono::{DateTime, Utc};
use soxu_protocol::{ComposerChip, DraftSnapshot, SessionTarget};

/// 防抖窗口（`250ms`）。
pub const DRAFT_DEBOUNCE_MS: u64 = 250;

/// 防抖窗口的 [`Duration`] 形式。
pub const DRAFT_DEBOUNCE: Duration = Duration::from_millis(DRAFT_DEBOUNCE_MS);

/// `generation` 防抖状态机：每次编辑推进代次，过期回执被丢弃。
#[derive(Debug, Default)]
pub struct DraftDebounce {
    generation: u64,
    pending: bool,
}

impl DraftDebounce {
    /// 初始状态：代次 0、无待落盘内容。
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前代次（只增不减）。
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// 是否有等待落盘的编辑。
    pub fn pending(&self) -> bool {
        self.pending
    }

    /// 记录一次编辑并推进代次；返回本次代次，供异步回执比对。
    pub fn mark(&mut self) -> u64 {
        self.generation = self.generation.saturating_add(1);
        self.pending = true;
        self.generation
    }

    /// 防抖到期后消费本次代次。
    ///
    /// 返回 `true` 表示该代次仍是最新编辑，应当落盘；`false` 表示期间又有新编辑
    /// （或已消费过），本次回执必须丢弃，绝不能覆盖更新的草稿。
    pub fn take(&mut self, generation: u64) -> bool {
        if self.pending && generation == self.generation {
            self.pending = false;
            true
        } else {
            false
        }
    }

    /// 切换会话等场景丢弃待落盘内容（不推进代次，避免旧回执误判）。
    pub fn cancel(&mut self) {
        self.pending = false;
    }

    /// 构造与当前代次绑定的落盘快照。
    pub fn snapshot(
        &self,
        target: SessionTarget,
        session_id: &str,
        text: &str,
        chips: &[ComposerChip],
        generation: u64,
        updated_at: DateTime<Utc>,
    ) -> DraftSnapshot {
        DraftSnapshot {
            target,
            session_id: session_id.to_owned(),
            text: text.to_owned(),
            chips: chips.to_vec(),
            generation,
            updated_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxu_protocol::ComposerChipKind;

    fn target() -> SessionTarget {
        SessionTarget::Workspace {
            workspace_id: "w1".to_owned(),
        }
    }

    #[test]
    fn generation_only_moves_forward() {
        let mut debounce = DraftDebounce::new();
        assert_eq!(debounce.generation(), 0);
        assert!(!debounce.pending());
        assert_eq!(debounce.mark(), 1);
        assert_eq!(debounce.mark(), 2);
        assert_eq!(debounce.generation(), 2);
        assert!(debounce.pending());
        debounce.cancel();
        assert!(!debounce.pending());
        assert_eq!(debounce.mark(), 3);
    }

    #[test]
    fn stale_receipts_are_dropped_instead_of_overwriting_newer_text() {
        let mut debounce = DraftDebounce::new();
        let first = debounce.mark();
        let second = debounce.mark();
        assert!(!debounce.take(first), "旧代次回执必须丢弃");
        assert!(debounce.take(second));
        assert!(!debounce.take(second), "同一代次不得重复消费");
    }

    #[test]
    fn snapshot_carries_generation_and_chips() {
        let debounce = DraftDebounce::new();
        let chip = ComposerChip {
            id: "chip-1".to_owned(),
            kind: ComposerChipKind::File,
            label: "main.rs".to_owned(),
            path_or_ref: Some("src/main.rs".to_owned()),
            target_agent: None,
            target_model: None,
            target_thinking: None,
        };
        let now = Utc::now();
        let snapshot =
            debounce.snapshot(target(), "s1", "草稿", std::slice::from_ref(&chip), 7, now);
        assert_eq!(snapshot.session_id, "s1");
        assert_eq!(snapshot.text, "草稿");
        assert_eq!(snapshot.chips, vec![chip]);
        assert_eq!(snapshot.generation, 7);
        assert_eq!(snapshot.updated_at, now);
        assert_eq!(snapshot.target, target());
    }
}

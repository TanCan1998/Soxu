//! 连接重试阶梯：本层是传输重试的唯一所有者。
//!
//! 序列对齐 t3code `packages/client-runtime/src/connection/supervisor.ts`：
//! `RETRY_BASE_DELAY_MS = 1000`、`RETRY_MAX_DELAY_MS = 300000`、
//! `BACKOFF_RESET_AFTER_MS = 30_000`（连接稳定 ≥30s 才重置阶梯）。
//!
//! 与参考实现的差异：不做随机抖动。本项目同一守护进程只服务本机桌面客户端，
//! 不存在同端点多客户端同时重连的惊群场景，确定性序列才可被单测精确断言。

use std::time::Duration;

/// 重试策略（可注入，测试用短退避避免长时间等待）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    /// 首次重试延迟。
    pub base: Duration,
    /// 单次重试延迟上限。
    pub max: Duration,
    /// 连接维持多久才算「稳定」并重置阶梯。
    pub stable_after: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            base: Duration::from_secs(1),
            max: Duration::from_secs(300),
            stable_after: Duration::from_secs(30),
        }
    }
}

impl RetryPolicy {
    /// 测试专用短退避：毫秒级序列，保持同样的 2× 与封顶语义。
    pub fn for_tests() -> Self {
        Self {
            base: Duration::from_millis(20),
            max: Duration::from_millis(120),
            stable_after: Duration::from_millis(200),
        }
    }

    /// 第 `attempt` 次重试（0 起）的延迟：`base × 2^attempt`，封顶 `max`。
    pub fn delay(&self, attempt: u32) -> Duration {
        let mut delay = self.base.min(self.max);
        let mut remaining = attempt;
        while remaining > 0 && delay < self.max {
            delay = delay.saturating_mul(2).min(self.max);
            remaining -= 1;
        }
        delay
    }
}

/// 有状态的重试阶梯。
#[derive(Clone, Debug)]
pub struct RetryLadder {
    policy: RetryPolicy,
    attempt: u32,
}

impl RetryLadder {
    pub fn new(policy: RetryPolicy) -> Self {
        Self { policy, attempt: 0 }
    }

    pub fn policy(&self) -> &RetryPolicy {
        &self.policy
    }

    /// 已完成的重试轮次（0 起；展示层加一）。
    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// 取当前轮次的延迟并推进阶梯。
    pub fn next_delay(&mut self) -> Duration {
        let delay = self.policy.delay(self.attempt);
        self.attempt = self.attempt.saturating_add(1);
        delay
    }

    /// 重置阶梯（显式重连或连接已稳定）。
    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    /// 一次连接结束：只有稳定维持 `stable_after` 才重置阶梯。
    pub fn note_connection_closed(&mut self, connected_for: Duration) {
        if connected_for >= self.policy.stable_after {
            self.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ladder_starts_at_one_second_and_caps_at_five_minutes() {
        let mut ladder = RetryLadder::new(RetryPolicy::default());
        let observed: Vec<u64> = (0..12).map(|_| ladder.next_delay().as_secs()).collect();
        assert_eq!(
            observed,
            vec![1, 2, 4, 8, 16, 32, 64, 128, 256, 300, 300, 300]
        );
        assert_eq!(ladder.attempt(), 12);
    }

    #[test]
    fn policy_delay_is_pure_and_capped() {
        let policy = RetryPolicy::default();
        assert_eq!(policy.delay(0), Duration::from_secs(1));
        assert_eq!(policy.delay(8), Duration::from_secs(256));
        assert_eq!(policy.delay(9), Duration::from_secs(300));
        assert_eq!(policy.delay(u32::MAX), Duration::from_secs(300));
    }

    #[test]
    fn stable_connection_resets_ladder_only_after_threshold() {
        let policy = RetryPolicy::default();
        let mut ladder = RetryLadder::new(policy.clone());
        for _ in 0..3 {
            ladder.next_delay();
        }
        assert_eq!(ladder.attempt(), 3);

        ladder.note_connection_closed(Duration::from_secs(29));
        assert_eq!(ladder.attempt(), 3, "未满 30s 不得重置");

        ladder.note_connection_closed(Duration::from_secs(30));
        assert_eq!(ladder.attempt(), 0, "稳定 30s 后重置为首次延迟");
        assert_eq!(ladder.next_delay(), policy.delay(0));
    }

    #[test]
    fn explicit_reset_returns_to_base_delay() {
        let mut ladder = RetryLadder::new(RetryPolicy::default());
        ladder.next_delay();
        ladder.next_delay();
        ladder.reset();
        assert_eq!(ladder.next_delay(), Duration::from_secs(1));
    }
}

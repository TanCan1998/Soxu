//! 原生事件的有界脱敏投影；原始工具参数与输出不进入守护进程事件。
use soxu_drivers::{Telemetry, UsageScope};
use soxu_protocol::{
    DaemonEvent, EventEnvelope, SessionTelemetryStats, StateSnapshot, ToolCallCategory,
    ToolCallStatus, ToolCardSnapshot,
};
use std::collections::HashMap;
use uuid::Uuid;

const MAX_TOOLS: usize = 1024;

#[derive(Default)]
pub(super) struct ToolProjection {
    indices: HashMap<String, usize>,
}

impl ToolProjection {
    pub(super) fn update(
        &mut self,
        cards: &mut Vec<ToolCardSnapshot>,
        id: String,
        name: Option<&str>,
        finished: bool,
        succeeded: Option<bool>,
    ) -> bool {
        if id.len() > 512 || (!self.indices.contains_key(&id) && cards.len() >= MAX_TOOLS) {
            return false;
        }
        let index = *self.indices.entry(id).or_insert_with(|| {
            let (category, title) = tool_title(name);
            let index = cards.len();
            cards.push(ToolCardSnapshot {
                tool_call_id: format!("tool_{}", Uuid::new_v4().simple()),
                category,
                title: title.to_owned(),
                summary: "原生工具调用".to_owned(),
                status: ToolCallStatus::Running,
                duration_ms: None,
                mcp_route: None,
                preview_lines: Vec::new(),
                hidden_lines_count: 0,
                exit_code: None,
                linked_subagent_id: None,
            });
            index
        });
        let Some(card) = cards.get_mut(index) else {
            return false;
        };
        if card.status != ToolCallStatus::Running {
            return false;
        }
        if let Some(name) = name {
            let (category, title) = tool_title(Some(name));
            card.category = category;
            card.title = title.to_owned();
        }
        if finished {
            (card.status, card.summary) = match succeeded {
                Some(true) => (ToolCallStatus::Succeeded, "原生工具已成功结束".to_owned()),
                Some(false) => (ToolCallStatus::Failed, "原生工具报告失败".to_owned()),
                None => (
                    ToolCallStatus::Failed,
                    "工具已结束，但未确认成功".to_owned(),
                ),
            };
        }
        true
    }
}

/// 回合结束时，没有原生结果的工具不能被标记为成功。
pub(super) fn settle_tools(cards: &mut [ToolCardSnapshot], cancelled: bool) -> bool {
    let mut changed = false;
    for card in cards
        .iter_mut()
        .filter(|card| card.status == ToolCallStatus::Running)
    {
        (card.status, card.summary) = if cancelled {
            (ToolCallStatus::Cancelled, "工具随原生回合停止".to_owned())
        } else {
            (
                ToolCallStatus::Failed,
                "原生回合已结束，工具结果未确认".to_owned(),
            )
        };
        changed = true;
    }
    changed
}

pub(super) fn redact_snapshot(snapshot: &mut StateSnapshot) {
    for session in &mut snapshot.sessions {
        session.native_session_id = None;
    }
}

pub(super) fn redact_event(event: &mut DaemonEvent) {
    match event {
        DaemonEvent::SessionUpdated(session) => session.native_session_id = None,
        DaemonEvent::SnapshotSynced(snapshot) => redact_snapshot(snapshot),
        _ => {}
    }
}

pub(super) fn redact_events(
    mut events: Vec<EventEnvelope<DaemonEvent>>,
) -> Vec<EventEnvelope<DaemonEvent>> {
    for envelope in &mut events {
        redact_event(&mut envelope.payload);
    }
    events
}

fn tool_title(name: Option<&str>) -> (ToolCallCategory, &'static str) {
    use ToolCallCategory::*;
    match name
        .filter(|name| name.len() <= 128)
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "read" | "read_file" | "grep" | "glob" | "find" | "ls" | "web_search" => {
            (ReadGroup, "读取与检索")
        }
        "edit" | "write" | "write_file" | "file_change" | "apply_patch" => (FileEdit, "文件编辑"),
        "bash" | "command_execution" | "run_shell_command" | "command" => {
            (TerminalExec, "终端命令")
        }
        "task" | "agent" => (SubagentDelegate, "代理委派"),
        name if name == "mcp_tool_call" || name.starts_with("mcp__") => (McpCall, "MCP 工具"),
        _ => (ReadGroup, "原生工具"),
    }
}

#[derive(Default)]
pub(super) struct TurnUsage {
    context: Telemetry,
    steps: Telemetry,
    tool_durations: HashMap<String, f64>,
    turns: Telemetry,
    run: Telemetry,
}

impl TurnUsage {
    pub(super) fn update(&mut self, scope: UsageScope, tool_id: Option<String>, usage: &Telemetry) {
        match scope {
            UsageScope::Context => {
                self.context.used_context_tokens = usage
                    .used_context_tokens
                    .or(self.context.used_context_tokens);
                self.context.context_window_limit = usage
                    .context_window_limit
                    .or(self.context.context_window_limit);
            }
            UsageScope::ModelStep => accumulate(&mut self.steps, usage),
            UsageScope::ToolCall => {
                if let Some((id, duration)) = tool_id.zip(usage.tool_duration_sec)
                    && id.len() <= 512
                    && (self.tool_durations.len() < MAX_TOOLS
                        || self.tool_durations.contains_key(&id))
                {
                    self.tool_durations.insert(id, duration);
                }
            }
            UsageScope::Turn => accumulate(&mut self.turns, usage),
            UsageScope::Run => overlay_summary(&mut self.run, usage),
        }
    }

    /// 子进程内采用范围最宽的已报告指标，同一会话的不同子进程再累加。
    pub(super) fn total(&self) -> Telemetry {
        let mut total = self.steps.clone();
        if !self.tool_durations.is_empty() {
            total.tool_duration_sec = Some(self.tool_durations.values().sum::<f64>().min(f64::MAX));
        }
        overlay_summary(&mut total, &self.turns);
        overlay_summary(&mut total, &self.run);
        overlay(&mut total, &self.context);
        total
    }
}

fn reported_total(usage: &Telemetry) -> Option<u64> {
    usage.total_tokens.or_else(|| {
        (usage.input_tokens.is_some() || usage.output_tokens.is_some()).then(|| {
            usage
                .input_tokens
                .unwrap_or_default()
                .saturating_add(usage.output_tokens.unwrap_or_default())
        })
    })
}

/// 任一 token 指标更新时，按该报告覆盖整组，防止混入旧总计或更细范围的分项。
fn overlay_summary(target: &mut Telemetry, source: &Telemetry) {
    overlay(target, source);
    if let Some(total) = reported_total(source) {
        target.total_tokens = Some(total);
        target.input_tokens = source.input_tokens;
        target.output_tokens = source.output_tokens;
    }
}

fn overlay(target: &mut Telemetry, source: &Telemetry) {
    macro_rules! fields { ($($f:ident),*) => { $(if source.$f.is_some() { target.$f = source.$f; })* }; }
    fields!(
        turns,
        steps,
        used_context_tokens,
        context_window_limit,
        total_tokens,
        api_cost_usd,
        avg_speed_tps,
        peak_speed_tps,
        recent_speed_tps,
        cache_hit_pct,
        model_duration_sec,
        tool_duration_sec,
        ttft_sec,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_write_tokens
    );
    if source.cache_note.is_some() {
        target.cache_note.clone_from(&source.cache_note);
    }
}

/// 累计计数与耗时，瞬时指标只保留最近的原生报告。
pub(super) fn accumulate(target: &mut Telemetry, source: &Telemetry) {
    let mut result = target.clone();
    overlay(&mut result, source);
    macro_rules! counts { ($($f:ident),*) => { $(if let Some(value) = source.$f { result.$f = Some(target.$f.unwrap_or_default().saturating_add(value)); })* }; }
    macro_rules! floats { ($($f:ident),*) => { $(if let Some(value) = source.$f { result.$f = Some((target.$f.unwrap_or_default() + value).min(f64::MAX)); })* }; }
    counts!(
        turns,
        steps,
        input_tokens,
        output_tokens,
        cache_read_tokens,
        cache_write_tokens
    );
    if let Some(delta) = reported_total(source) {
        result.total_tokens = Some(
            reported_total(target)
                .unwrap_or_default()
                .saturating_add(delta),
        );
    }
    floats!(api_cost_usd, model_duration_sec, tool_duration_sec);
    *target = result;
}

pub(super) fn stats(total: &Telemetry) -> SessionTelemetryStats {
    SessionTelemetryStats {
        turns: total.turns.unwrap_or_default(),
        steps: total.steps.unwrap_or_default(),
        used_context_tokens: total.used_context_tokens.unwrap_or_default(),
        context_window_limit: total.context_window_limit.unwrap_or_default(),
        total_tokens: reported_total(total).unwrap_or_default(),
        api_cost_usd: total.api_cost_usd.unwrap_or_default(),
        avg_speed_tps: total.avg_speed_tps.unwrap_or_default(),
        peak_speed_tps: total.peak_speed_tps.unwrap_or_default(),
        recent_speed_tps: total.recent_speed_tps.unwrap_or_default(),
        cache_hit_pct: total.cache_hit_pct.unwrap_or_default(),
        cache_note: if total.cache_hit_pct.is_some() {
            "最近原生报告的缓存命中率"
        } else {
            "原生驱动未报告缓存命中率"
        }
        .to_owned(),
        model_duration_sec: total.model_duration_sec.unwrap_or_default(),
        tool_duration_sec: total.tool_duration_sec.unwrap_or_default(),
        ttft_sec: total.ttft_sec.unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn run_summary_does_not_double_count_steps() {
        let mut usage = TurnUsage::default();
        for _ in 0..2 {
            usage.update(
                UsageScope::ModelStep,
                None,
                &Telemetry {
                    total_tokens: Some(5),
                    steps: Some(1),
                    ..Telemetry::default()
                },
            );
        }
        usage.update(
            UsageScope::ToolCall,
            Some("tool-a".to_owned()),
            &Telemetry {
                tool_duration_sec: Some(2.0),
                ..Telemetry::default()
            },
        );
        usage.update(
            UsageScope::Run,
            None,
            &Telemetry {
                total_tokens: Some(12),
                turns: Some(1),
                ..Telemetry::default()
            },
        );
        usage.update(
            UsageScope::Context,
            None,
            &Telemetry {
                used_context_tokens: Some(7),
                ..Telemetry::default()
            },
        );
        let total = stats(&usage.total());
        assert_eq!(
            (
                total.total_tokens,
                total.steps,
                total.turns,
                total.used_context_tokens
            ),
            (12, 2, 1, 7)
        );
        assert_eq!(total.tool_duration_sec, 2.0);
    }
    #[test]
    fn partial_token_reports_recompute_turn_and_session_totals() {
        let mut usage = TurnUsage::default();
        usage.update(
            UsageScope::ModelStep,
            None,
            &Telemetry {
                total_tokens: Some(90),
                ..Telemetry::default()
            },
        );
        usage.update(
            UsageScope::Turn,
            None,
            &Telemetry {
                input_tokens: Some(5),
                ..Telemetry::default()
            },
        );
        usage.update(
            UsageScope::Turn,
            None,
            &Telemetry {
                output_tokens: Some(8),
                ..Telemetry::default()
            },
        );
        assert_eq!(usage.total().total_tokens, Some(13));
        usage.update(
            UsageScope::Run,
            None,
            &Telemetry {
                total_tokens: Some(100),
                ..Telemetry::default()
            },
        );
        usage.update(
            UsageScope::Run,
            None,
            &Telemetry {
                output_tokens: Some(7),
                ..Telemetry::default()
            },
        );
        assert_eq!(usage.total().total_tokens, Some(7));
        assert_eq!(usage.total().input_tokens, None);
        let mut session = Telemetry {
            total_tokens: Some(100),
            ..Telemetry::default()
        };
        accumulate(&mut session, &usage.total());
        assert_eq!(stats(&session).total_tokens, 107);
        accumulate(
            &mut session,
            &Telemetry {
                input_tokens: Some(6),
                ..Telemetry::default()
            },
        );
        assert_eq!(stats(&session).total_tokens, 113);
    }

    #[test]
    fn repeated_tool_duration_replaces_value_by_native_id() {
        let mut usage = TurnUsage::default();
        for (id, duration) in [
            (Some("a"), 2.0),
            (Some("b"), 3.0),
            (Some("a"), 2.5),
            (None, 40.0),
        ] {
            usage.update(
                UsageScope::ToolCall,
                id.map(str::to_owned),
                &Telemetry {
                    tool_duration_sec: Some(duration),
                    ..Telemetry::default()
                },
            );
        }
        assert_eq!(usage.total().tool_duration_sec, Some(5.5));
        usage.update(
            UsageScope::Run,
            None,
            &Telemetry {
                tool_duration_sec: Some(5.0),
                ..Telemetry::default()
            },
        );
        assert_eq!(usage.total().tool_duration_sec, Some(5.0));
    }

    #[test]
    fn tool_updates_same_card_without_raw_id() {
        let mut projection = ToolProjection::default();
        let mut cards = Vec::new();
        assert!(projection.update(
            &mut cards,
            "private-fixture-id".into(),
            Some("bash"),
            false,
            None
        ));
        let id = cards[0].tool_call_id.clone();
        assert!(projection.update(
            &mut cards,
            "private-fixture-id".into(),
            None,
            true,
            Some(true)
        ));
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].tool_call_id, id);
        assert_eq!(cards[0].status, ToolCallStatus::Succeeded);
        assert!(!format!("{cards:?}").contains("private-fixture-id"));
    }
}

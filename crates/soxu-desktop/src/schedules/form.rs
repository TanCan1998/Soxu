//! 新建调度表单：节奏解析、名称校验与本地可推导的运行预览。

use crate::i18n::LocalizedStr;
use crate::i18n::wave_e2_text as e2;
use chrono::{DateTime, Utc};
use soxu_protocol::{CronExpression, ScheduleCadence, ScheduleName};

/// 调度节奏类型（新建表单）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CadenceKind {
    /// 固定周期。
    #[default]
    Interval,
    /// cron 表达式。
    Cron,
    /// 空闲心跳。
    Heartbeat,
}

impl CadenceKind {
    /// 全部类型（分段控件顺序）。
    pub const ALL: [Self; 3] = [Self::Interval, Self::Cron, Self::Heartbeat];

    /// 标签。
    pub const fn label(self) -> LocalizedStr {
        match self {
            Self::Interval => e2::SCHEDULE_INTERVAL,
            Self::Cron => LocalizedStr::new("cron"),
            Self::Heartbeat => e2::SCHEDULE_HEARTBEAT,
        }
    }

    /// 取值提示。
    pub const fn hint(self) -> LocalizedStr {
        match self {
            Self::Interval => e2::SCHEDULE_INTERVAL_SECONDS,
            Self::Cron => e2::SCHEDULE_CRON_EXAMPLE,
            Self::Heartbeat => e2::SCHEDULE_HEARTBEAT_SECONDS,
        }
    }

    /// 默认取值。
    pub const fn default_value(self) -> &'static str {
        match self {
            Self::Interval => "3600",
            Self::Cron => "0 3 * * *",
            Self::Heartbeat => "600",
        }
    }

    /// 由权威摘要的节奏反推表单类型（编辑时预填）。
    pub const fn from_cadence(cadence: &soxu_protocol::ScheduleCadence) -> Self {
        match cadence {
            soxu_protocol::ScheduleCadence::Interval { .. } => Self::Interval,
            soxu_protocol::ScheduleCadence::Cron { .. } => Self::Cron,
            soxu_protocol::ScheduleCadence::Heartbeat { .. } => Self::Heartbeat,
        }
    }
}

/// 新建调度表单（内存草稿，提交时才校验）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScheduleForm {
    /// 名称。
    pub name: String,
    /// 节奏类型。
    pub kind: CadenceKind,
    /// 节奏取值（秒数或 cron 表达式）。
    pub value: String,
    /// 目标 agent。
    pub agent_id: String,
    /// 触发指令。
    pub prompt: String,
    /// 创建后是否处于停用态。
    pub paused: bool,
}

impl Default for ScheduleForm {
    fn default() -> Self {
        let kind = CadenceKind::default();
        Self {
            name: String::new(),
            kind,
            value: kind.default_value().to_owned(),
            agent_id: String::new(),
            prompt: String::new(),
            paused: false,
        }
    }
}

impl ScheduleForm {
    /// 名称与目标是否就绪（节奏由 [`Self::cadence`] 单独校验）。
    pub fn filled(&self) -> bool {
        !self.name.trim().is_empty()
            && !self.agent_id.trim().is_empty()
            && !self.prompt.trim().is_empty()
    }

    /// 解析节奏；失败返回可直接展示的当前语言原因。
    pub fn cadence(&self) -> Result<ScheduleCadence, String> {
        self.cadence_source().map_err(|source| source.render())
    }

    /// 解析节奏并返回显式结构化来源（供表单错误在切换语言后重渲染）。
    pub fn cadence_source(&self) -> Result<ScheduleCadence, crate::i18n::LocalizedSource> {
        let raw = self.value.trim();
        if raw.is_empty() {
            return Err(crate::i18n::LocalizedSource::from_localized(
                e2::SCHEDULE_CADENCE_REQUIRED,
            ));
        }
        match self.kind {
            CadenceKind::Interval | CadenceKind::Heartbeat => {
                let seconds: u32 = raw.parse().map_err(|_| {
                    crate::i18n::LocalizedSource::from_localized(e2::SCHEDULE_INTEGER_REQUIRED)
                })?;
                let cadence = if self.kind == CadenceKind::Interval {
                    ScheduleCadence::Interval {
                        every_seconds: seconds,
                    }
                } else {
                    ScheduleCadence::Heartbeat {
                        every_seconds: seconds,
                        only_when_idle: true,
                    }
                };
                // 协议只在反序列化时校验周期边界：序列化再反序列化复用同一份判据。
                let json = serde_json::to_value(&cadence).map_err(|error| {
                    crate::i18n::LocalizedSource::new("legacy.daemon.f.request_serialize_failed")
                        .with_raw("error", error.to_string())
                })?;
                serde_json::from_value::<ScheduleCadence>(json)
                    .map_err(|error| e2::schedule_interval_invalid_source(error.to_string()))
            }
            CadenceKind::Cron => {
                let expression = CronExpression::try_from(raw.to_owned())
                    .map_err(|error| e2::schedule_cron_invalid_source(error.to_string()))?;
                Ok(ScheduleCadence::Cron {
                    expression,
                    timezone: None,
                })
            }
        }
    }

    /// 名称校验后的协议值。
    pub fn schedule_name(&self) -> Result<ScheduleName, String> {
        self.schedule_name_source()
            .map_err(|source| source.render())
    }

    /// 名称校验并返回显式结构化来源。
    pub fn schedule_name_source(&self) -> Result<ScheduleName, crate::i18n::LocalizedSource> {
        ScheduleName::try_from(self.name.trim().to_owned())
            .map_err(|error| e2::schedule_name_invalid_source(error.to_string()))
    }

    /// 未来三次运行时间（仅固定周期/心跳可本地推导；cron 交由守护进程计算）。
    pub fn next_runs(&self, from: DateTime<Utc>) -> Vec<String> {
        let every: i64 = match self.cadence() {
            Ok(ScheduleCadence::Interval { every_seconds })
            | Ok(ScheduleCadence::Heartbeat { every_seconds, .. }) => i64::from(every_seconds),
            _ => return Vec::new(),
        };
        (1..=3)
            .filter_map(|step| from.checked_add_signed(chrono::Duration::seconds(every * step)))
            .map(|at| at.to_rfc3339())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cadence_bounds_and_cron_parsing() {
        let mut form = ScheduleForm {
            value: "10".to_owned(),
            ..ScheduleForm::default()
        };
        assert!(form.cadence().is_err(), "低于协议下限必须拒绝");
        form.value = "3600".to_owned();
        assert_eq!(
            form.cadence(),
            Ok(ScheduleCadence::Interval {
                every_seconds: 3600
            })
        );
        form.kind = CadenceKind::Cron;
        form.value = "0 3 * * *".to_owned();
        assert!(matches!(form.cadence(), Ok(ScheduleCadence::Cron { .. })));
        form.value = "not-a-cron".to_owned();
        assert!(form.cadence().is_err());
    }

    #[test]
    fn only_fixed_cadences_preview_locally() {
        let now = DateTime::parse_from_rfc3339("2030-03-16T00:00:00Z")
            .expect("合法时间")
            .with_timezone(&Utc);
        let form = ScheduleForm {
            value: "600".to_owned(),
            ..ScheduleForm::default()
        };
        let runs = form.next_runs(now);
        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0], "2030-03-16T00:10:00+00:00");
        let cron = ScheduleForm {
            kind: CadenceKind::Cron,
            value: "0 3 * * *".to_owned(),
            ..ScheduleForm::default()
        };
        assert!(cron.next_runs(now).is_empty(), "cron 预览由守护进程计算");
    }

    #[test]
    fn filled_requires_name_agent_and_prompt() {
        let mut form = ScheduleForm::default();
        assert!(!form.filled());
        form.name = "每日巡检".to_owned();
        form.agent_id = "agent-1".to_owned();
        assert!(!form.filled(), "缺少指令不得提交");
        form.prompt = "检查构建".to_owned();
        assert!(form.filled());
        assert!(form.schedule_name().is_ok());
    }

    /// 三个模板预填的取值必须能通过真实校验，且编辑时能反推回同一节奏类型。
    #[test]
    fn template_prefill_roundtrips_through_validation() {
        for template in super::super::view::BoardTemplate::ALL {
            let (name, kind, value, prompt) = template.prefill();
            assert!(!name.trim().is_empty());
            assert!(!prompt.trim().is_empty());
            let form = ScheduleForm {
                name: name.to_owned(),
                kind,
                value: value.to_owned(),
                agent_id: "pi".to_owned(),
                prompt: prompt.to_owned(),
                paused: false,
            };
            assert!(form.filled(), "模板必须自带名称与触发指令");
            let cadence = form.cadence().expect("模板取值必须合法");
            assert_eq!(CadenceKind::from_cadence(&cadence), kind);
        }
    }
}

//! 主题标签、时间与焦点还原。

use super::*;
use crate::i18n::LocalizedStr;
use crate::i18n::text::state as copy;

/// 壳层主题模式 → 协议偏好枚举（唯一映射点）。
pub(super) const fn theme_mode_to_protocol(mode: ThemeMode) -> soxu_protocol::ThemeMode {
    match mode {
        ThemeMode::Dark => soxu_protocol::ThemeMode::Dark,
        ThemeMode::Light => soxu_protocol::ThemeMode::Light,
        ThemeMode::System => soxu_protocol::ThemeMode::System,
    }
}

/// 由注入的毫秒时钟得到 `DateTime`（reducer 不读系统时钟，测试可确定断言）。
pub(super) fn now_dt(ctx: &ActionContext<'_>) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp_millis(i64::try_from(ctx.now_ms).unwrap_or(0))
        .unwrap_or_else(chrono::Utc::now)
}

/// 主题模式中文标签（与 i18n `settings.theme.*` 同义）。
pub fn theme_label(mode: ThemeMode) -> LocalizedStr {
    match mode {
        ThemeMode::Dark => copy::THEME_DARK,
        ThemeMode::Light => copy::THEME_LIGHT,
        ThemeMode::System => copy::THEME_SYSTEM,
    }
}

pub(super) fn focus_effect(outcome: EscOutcome) -> Vec<Effect> {
    match outcome {
        EscOutcome::ClosedDrawer {
            kind: OverlayKind::LeftDrawer,
            ..
        } => {
            vec![Effect::RestoreLeftDrawerFocus]
        }
        EscOutcome::ClosedModal { focus }
        | EscOutcome::ClosedSearch { focus }
        | EscOutcome::ClosedDrawer { focus, .. } => vec![Effect::RestoreFocus(focus)],
        _ => Vec::new(),
    }
}

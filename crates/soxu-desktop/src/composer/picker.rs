//! 一体化 `Agent · 模型 · 思考` 选择器的纯模型层与 `lost-controls` 回退提示。
//!
//! 规范来源：`pages/02-composer-and-handoff.md` §3.1 与 §5.2——
//! 触发器收敛为无外框轻触发器 `<AgentIcon /> + shortModel · 思考强度 ▾`，点击弹出
//! 一体化三区面板；切换后按当前能力矩阵自动校准失效控制项，并给出 `3.5s` 非阻塞
//! 自消退微提示，**不锁死输入**。
//!
//! 能力协商复用 `soxu_core::capabilities::reconcile_capabilities`（与守护进程同一份
//! 契约），因此本地提示与服务端回执语义一致；本模块只负责展示投影。

use std::time::{Duration, Instant};

use soxu_core::capabilities::{ReconcileOutcome, ReconcileRequest, reconcile_capabilities};
use soxu_protocol::{
    ActiveTurnBehavior, AgentCapabilityDescriptor, LostControlNotice, ModelDescriptor,
    PermissionLevel, ThinkingEffort,
};
use soxu_ui::BrandIcon;

use crate::i18n::LocalizedStr;
use crate::i18n::composer_text as copy;

/// `lost-controls` 微提示存活时长（`3.5s`）。
pub const LOST_CONTROLS_HINT_MS: u64 = 3500;

/// `lost-controls` 微提示存活时长。
pub const LOST_CONTROLS_HINT: Duration = Duration::from_millis(LOST_CONTROLS_HINT_MS);

/// 代理标识 → 官方品牌矢量；未知代理不伪造品牌图标。
pub fn brand_for(agent_id: &str) -> Option<BrandIcon> {
    match agent_id {
        "claude" => Some(BrandIcon::Claude),
        "codex" => Some(BrandIcon::Codex),
        "pi" => Some(BrandIcon::Pi),
        "agy" => Some(BrandIcon::Agy),
        "opencode" => Some(BrandIcon::OpenCode),
        "copilot" => Some(BrandIcon::Copilot),
        "qwen" => Some(BrandIcon::Qwen),
        _ => None,
    }
}

/// 思考档位的界面标签（低 / 中 / 高 / 极高 / 最高）。
pub fn thinking_label(effort: ThinkingEffort) -> LocalizedStr {
    match effort {
        ThinkingEffort::Low => copy::THINKING_LOW,
        ThinkingEffort::Medium => copy::THINKING_MEDIUM,
        ThinkingEffort::High => copy::THINKING_HIGH,
        ThinkingEffort::Xhigh => copy::THINKING_XHIGH,
        ThinkingEffort::Max => copy::THINKING_MAX,
    }
}

/// 面板「思考强度」区可选档位；不支持独立思考时只有「默认」一项。
pub fn thinking_choices(
    supports_thinking: bool,
    options: &[ThinkingEffort],
) -> Vec<Option<ThinkingEffort>> {
    if !supports_thinking || options.is_empty() {
        return vec![None];
    }
    options.iter().copied().map(Some).collect()
}

/// 模型短标签：优先目录里的展示名，缺失时用模型标识本身。
pub fn model_label(model_id: &str, models: &[ModelDescriptor]) -> String {
    models
        .iter()
        .find(|model| model.model_id == model_id)
        .map_or_else(|| model_id.to_owned(), |model| model.display_name.clone())
}

/// 触发器文案：`<shortModel> · <思考强度>`；无模型时不显示占位假数据。
pub fn trigger_label(
    model_id: &str,
    models: &[ModelDescriptor],
    thinking: Option<ThinkingEffort>,
) -> String {
    if model_id.is_empty() {
        return copy::PICKER_NO_MODELS.to_owned();
    }
    let model = model_label(model_id, models);
    match thinking {
        Some(effort) => format!("{model} · {}", thinking_label(effort)),
        None => model,
    }
}

/// 按能力矩阵协商新的代理 / 模型 / 思考 / 权限 / 投递行为组合。
pub fn reconcile(
    agents: &[AgentCapabilityDescriptor],
    models: &[ModelDescriptor],
    agent_id: &str,
    model_id: &str,
    thinking: Option<ThinkingEffort>,
    permission: PermissionLevel,
    behavior: ActiveTurnBehavior,
) -> ReconcileOutcome {
    reconcile_capabilities(
        agents,
        models,
        ReconcileRequest {
            agent_id: agent_id.to_owned(),
            current_model: (!model_id.is_empty()).then(|| model_id.to_owned()),
            current_perm: Some(permission),
            current_thinking: thinking,
            current_behavior: behavior,
        },
    )
}

/// 把协商结果中的原始原因按原始文本拼接，并用 UI 模板（分隔符随语言切换）渲染。
fn compose_lost_controls(reasons: &[String]) -> Option<String> {
    if reasons.is_empty() {
        return None;
    }
    let separator = crate::i18n::tr("legacy.composer.lost_controls_separator");
    let joined = reasons.join(separator);
    let source = copy::lost_controls_source(joined);
    Some(source.render())
}

/// 把协商出的失效控制项压成一句非阻塞提示；无降级时返回 `None`。
pub fn lost_controls_text(notices: &[LostControlNotice]) -> Option<String> {
    let reasons: Vec<String> = notices
        .iter()
        .map(|notice| notice.reason_zh.clone())
        .collect();
    compose_lost_controls(&reasons)
}

/// `3.5s` 自消退的 `lost-controls` 微提示。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LostControlsHint {
    message: String,
    until: Instant,
    /// 协商原始原因（原始文本，逐字保留；模板分隔符随语言切换）。
    reasons: Option<Vec<String>>,
}

impl LostControlsHint {
    /// 以当前时刻创建提示。
    pub fn new(message: String, now: Instant) -> Self {
        Self {
            message,
            until: now + LOST_CONTROLS_HINT,
            reasons: None,
        }
    }

    /// 由能力协商结果创建提示；无失效控制项时返回 `None`。
    pub fn from_notices(notices: &[LostControlNotice], now: Instant) -> Option<Self> {
        let reasons: Vec<String> = notices
            .iter()
            .map(|notice| notice.reason_zh.clone())
            .collect();
        let message = compose_lost_controls(&reasons)?;
        Some(Self {
            message,
            until: now + LOST_CONTROLS_HINT,
            reasons: Some(reasons),
        })
    }

    /// 是否仍在显示窗口内。
    pub fn is_active(&self, now: Instant) -> bool {
        now < self.until
    }

    /// 语言切换后仅重渲染 UI 模板与分隔符；原始原因文本逐字保留。
    pub fn relocalize(&mut self) {
        if let Some(reasons) = &self.reasons
            && let Some(message) = compose_lost_controls(reasons)
        {
            self.message = message;
        }
    }

    /// 提示正文。
    pub fn message(&self) -> &str {
        &self.message
    }

    /// 距离自动消退的剩余时长（已过期返回 `None`）。
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        self.until
            .checked_duration_since(now)
            .filter(|left| !left.is_zero())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, name: &str, options: Vec<ThinkingEffort>) -> ModelDescriptor {
        ModelDescriptor {
            model_id: id.to_owned(),
            display_name: name.to_owned(),
            tier: "frontier".to_owned(),
            note: String::new(),
            context_window_limit: 200_000,
            thinking_options: options,
            native_direct_only_agent: None,
        }
    }

    #[test]
    fn trigger_label_uses_short_model_and_thinking() {
        let models = vec![model(
            "gpt-6.2-sol",
            "GPT-6.2 Sol",
            vec![ThinkingEffort::High],
        )];
        assert_eq!(
            trigger_label("gpt-6.2-sol", &models, Some(ThinkingEffort::High)),
            "GPT-6.2 Sol · 高"
        );
        assert_eq!(trigger_label("gpt-6.2-sol", &models, None), "GPT-6.2 Sol");
        assert_eq!(thinking_label(ThinkingEffort::Xhigh), copy::THINKING_XHIGH);
    }

    #[test]
    fn thinking_choices_collapse_to_default_without_capability() {
        assert_eq!(thinking_choices(false, &[ThinkingEffort::Low]), vec![None]);
        assert_eq!(thinking_choices(true, &[]), vec![None]);
        assert_eq!(
            thinking_choices(true, &[ThinkingEffort::Low, ThinkingEffort::Max]),
            vec![Some(ThinkingEffort::Low), Some(ThinkingEffort::Max)]
        );
    }

    #[test]
    fn lost_controls_join_without_middle_dots() {
        let notices = vec![
            LostControlNotice {
                field: "thinking".to_owned(),
                previous_value: "极高".to_owned(),
                fallback_value: "中".to_owned(),
                reason_zh: "思考档位降级".to_owned(),
            },
            LostControlNotice {
                field: "model".to_owned(),
                previous_value: "a".to_owned(),
                fallback_value: "b".to_owned(),
                reason_zh: "模型切换".to_owned(),
            },
        ];
        let text = lost_controls_text(&notices).expect("有降级时必须给出提示");
        assert!(text.contains("思考档位降级"));
        assert!(text.contains("模型切换"));
        assert!(!text.contains('·'), "遥测与提示文案禁止中圆点分隔符");
        assert!(lost_controls_text(&[]).is_none());
    }

    #[test]
    fn lost_controls_notices_relocalize_across_locales() {
        let notices = vec![
            LostControlNotice {
                field: "model".to_owned(),
                previous_value: "old-model".to_owned(),
                fallback_value: "group/gpt-6.2-sol".to_owned(),
                reason_zh: "已将模型切换为 Agy 支持的 group/gpt-6.2-sol".to_owned(),
            },
            LostControlNotice {
                field: "permission".to_owned(),
                previous_value: "自主运行".to_owned(),
                fallback_value: "询问执行".to_owned(),
                reason_zh: "权限已自适应调整为「询问执行」".to_owned(),
            },
            LostControlNotice {
                field: "thinking".to_owned(),
                previous_value: "极高".to_owned(),
                fallback_value: "中".to_owned(),
                reason_zh: "已因切换至 group/gpt-6.2-sol 自动调整不支持的思考档位 (极高 -> 中)"
                    .to_owned(),
            },
        ];
        crate::i18n::set_runtime_locale("zh-CN");
        let mut hint = LostControlsHint::from_notices(&notices, Instant::now()).expect("有提示");
        assert!(!hint.message().is_empty());
        crate::i18n::set_runtime_locale("en-US");
        hint.relocalize();
        assert!(
            hint.message()
                .starts_with("Auto-calibrated to the new target's capabilities:")
        );
        assert!(
            hint.message()
                .contains("已将模型切换为 Agy 支持的 group/gpt-6.2-sol"),
            "原始外部原因必须逐字保留：{}",
            hint.message()
        );
        assert!(
            hint.message().contains("; "),
            "UI 分隔符必须切换为英文：{}",
            hint.message()
        );
        crate::i18n::set_runtime_locale("zh-TW");
        hint.relocalize();
        assert!(hint.message().starts_with("已依新目標能力自動校準："));
        assert!(
            hint.message()
                .contains("已将模型切换为 Agy 支持的 group/gpt-6.2-sol"),
            "原始外部原因不得被反向词典改写：{}",
            hint.message()
        );
        crate::i18n::set_runtime_locale("zh-CN");
    }

    #[test]
    fn hint_expires_after_three_and_a_half_seconds() {
        let now = Instant::now();
        let hint = LostControlsHint::new("降级".to_owned(), now);
        assert!(hint.is_active(now));
        assert_eq!(hint.remaining(now), Some(LOST_CONTROLS_HINT));
        assert!(!hint.is_active(now + LOST_CONTROLS_HINT));
        assert!(hint.remaining(now + LOST_CONTROLS_HINT).is_none());
        assert_eq!(hint.message(), "降级");
    }

    #[test]
    fn reconcile_downgrades_unsupported_thinking_and_reports_notice() {
        let agents = vec![AgentCapabilityDescriptor {
            agent_id: "codex".to_owned(),
            display_name: "Codex".to_owned(),
            binary_name: "codex".to_owned(),
            installed: true,
            version: None,
            supported_models: vec!["gpt-6.2-sol".to_owned()],
            permissions: Vec::new(),
            supports_thinking: true,
            supports_live_steer: true,
        }];
        let models = vec![model(
            "gpt-6.2-sol",
            "GPT-6.2 Sol",
            vec![ThinkingEffort::Medium],
        )];
        let outcome = reconcile(
            &agents,
            &models,
            "codex",
            "gpt-6.2-sol",
            Some(ThinkingEffort::Xhigh),
            PermissionLevel::Ask,
            ActiveTurnBehavior::Queue,
        );
        assert_eq!(outcome.model, "gpt-6.2-sol");
        assert_eq!(outcome.thinking, Some(ThinkingEffort::Medium));
        assert!(
            outcome
                .lost_controls
                .iter()
                .any(|notice| notice.field == "thinking"),
            "不支持的思考档位必须产生 lost-controls 提示"
        );
    }
}

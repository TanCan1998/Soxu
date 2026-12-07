//! 诊断浮层的启动环境变量透视与脱敏回归。

use gpui::{Div, ParentElement, Styled, div, px};

use crate::i18n::wave_e2_text as e2;
use crate::modals::inspector::redact_value;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use soxu_protocol::EnvironmentPresence;

/// 启动环境变量透视：只显示键名与「是否设置」，敏感键名按脱敏规则隐藏。
pub(super) fn render_env_presence(env: &EnvironmentPresence, palette: &Palette) -> Div {
    let rows = [
        ("PATH", env.path),
        ("HOME", env.home),
        ("USERPROFILE", env.userprofile),
        ("XDG_CONFIG_HOME", env.xdg_config_home),
        ("CLAUDE_CONFIG_DIR", env.claude_config_dir),
        ("CODEX_HOME", env.codex_home),
        ("PI_CODING_AGENT_DIR", env.pi_coding_agent_dir),
        ("OPENCODE_CONFIG_DIR", env.opencode_config_dir),
        ("COPILOT_HOME", env.copilot_home),
        ("QWEN_HOME", env.qwen_home),
        ("MAGPIE_ADDR", env.magpie_addr),
    ];
    let mut block = div()
        .flex()
        .flex_col()
        .gap(px(spacing::SPACE_HALF_PX))
        .p(px(spacing::SPACE_2_PX))
        .rounded(px(radius::RADIUS_XS_PX))
        .bg(palette.surface_terminal)
        .text_size(px(typography::TEXT_MICRO_PX));
    block = block.child(
        div()
            .text_color(palette.text_secondary)
            .child(e2::ENV_PRESENCE),
    );
    for (key, present) in rows {
        block = block.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(spacing::SPACE_2_PX))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(palette.text_code)
                        .child(redact_value(key, key)),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(palette.text_tertiary)
                        .child(if present {
                            e2::ENV_PRESENT
                        } else {
                            e2::ENV_ABSENT
                        }),
                ),
        );
    }
    block
}

#[cfg(test)]
mod redaction_tests {
    use super::*;
    use crate::modals::inspector::redact_home_in_paths;

    #[test]
    fn sensitive_environment_keys_are_masked_before_rendering() {
        assert_eq!(redact_value("OPENAI_API_KEY", "sk-live-value"), "••••••••");
        assert_eq!(redact_value("GH_TOKEN", "ghp_secret"), "••••••••");
        assert_eq!(redact_value("CODEX_HOME", "d:/codex"), "d:/codex");
        assert_eq!(redact_home_in_paths("C:/Users/example/proj"), "~/proj");
    }
}

//! 诊断浮层的启动环境变量透视与脱敏回归。

use gpui::{App, Div, ParentElement, Styled, div, px};

use crate::i18n::wave_e2_text as e2;
use crate::modals::inspector::redact_value;
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, typography};
use soxu_protocol::EnvironmentPresence;
use soxu_ui::{TypographyExt, rhythm};

/// 启动环境变量透视：只显示键名与「是否设置」，敏感键名按脱敏规则隐藏。
pub(super) fn render_env_presence(env: &EnvironmentPresence, palette: &Palette, cx: &App) -> Div {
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
        .gap(px(rhythm::GAP_TIGHT_PX))
        .p(px(rhythm::CARD_PAD_PX))
        .rounded(px(radius::RADIUS_SM_PX))
        .bg(palette.surface_card)
        .border_1()
        .border_color(palette.border_subtle);
    block = block.child(
        div()
            .text_meta_app(palette, cx)
            .mb(px(rhythm::GAP_INNER_PX))
            .child(e2::ENV_PRESENCE),
    );
    for (key, present) in rows {
        block = block.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(rhythm::GAP_INNER_PX))
                .min_h(px(32.0))
                .border_t_1()
                .border_color(palette.border_hairline)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(typography::FONT_MONO)
                        .text_size(px(typography::TEXT_CODE_PX))
                        .text_color(palette.text_code)
                        .child(redact_value(key, key)),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_meta_app(palette, cx)
                        .text_right()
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

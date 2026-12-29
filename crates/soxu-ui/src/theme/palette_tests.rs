use super::*;
use crate::theme::tokens;

/// 浮点比较容差：GPUI 的通道值来自 f32 除法，留半个 8 位量化步长。
const EPS: f32 = 1.0 / 512.0;

/// 按令牌编码拆分期望的 RGBA 通道；`has_alpha` 由调用方依据 tokens.rs
/// 文档注释显式给出（黑色+alpha 令牌无法从数值本身识别）。
/// 含 alpha 令牌为 `0xRRGGBBAA`：alpha 在低 8 位（与 gpui `rgba()` 的大端
/// 字节序一致，已核对 gpui-pre 0.3.14 `src/color.rs`）。
fn expected_channels(token: u32, has_alpha: bool) -> (f32, f32, f32, f32) {
    let channel = |shift: u32| ((token >> shift) & 0xff) as f32 / 255.0;
    if has_alpha {
        (channel(24), channel(16), channel(8), channel(0))
    } else {
        (channel(16), channel(8), channel(0), 1.0)
    }
}

fn assert_approx(actual: f32, expected: f32) {
    assert!(
        (actual - expected).abs() <= EPS,
        "通道值不符：actual={actual}, expected={expected}"
    );
}

fn assert_rgba(actual: Rgba, token: u32, has_alpha: bool) {
    let (r, g, b, a) = expected_channels(token, has_alpha);
    assert_approx(actual.r, r);
    assert_approx(actual.g, g);
    assert_approx(actual.b, b);
    assert_approx(actual.a, a);
}

#[test]
fn solid_keeps_rgb_and_forces_opaque_alpha() {
    // 每类各取一枚：表面、文字、边框、语义强调色。
    for token in [
        tokens::color::dark::SURFACE_CARD,
        tokens::color::dark::TEXT_PRIMARY,
        tokens::color::dark::BORDER_STRONG,
        tokens::color::dark::SEMANTIC_ACCENT,
        tokens::color::light::SURFACE_CANVAS,
    ] {
        let color = solid(token);
        assert_rgba(color, token, false);
        assert_approx(color.a, 1.0);
    }
}

#[test]
fn translucent_keeps_token_alpha() {
    // 黑底 + alpha 令牌（`0x000000c2` = R0 G0 B0 A=c2）：像素全黑、alpha 必须保留。
    let scrim = translucent(tokens::color::dark::SURFACE_SCRIM);
    assert_rgba(scrim, tokens::color::dark::SURFACE_SCRIM, true);
    assert_approx(scrim.a, 0xc2 as f32 / 255.0);
    assert_approx(scrim.r, 0.0);
    assert_approx(scrim.b, 0.0);

    // 非零 RGB 的含 alpha 令牌：像素色与 alpha 同时保留。
    let selection = translucent(tokens::color::dark::INTERACTION_SELECTION);
    assert_rgba(selection, tokens::color::dark::INTERACTION_SELECTION, true);
    assert!(selection.a < 1.0);

    // 近白像素 + alpha：玻璃材质令牌。
    let glass = translucent(tokens::color::light::SURFACE_HEADER_GLASS);
    assert_rgba(glass, tokens::color::light::SURFACE_HEADER_GLASS, true);
}

#[test]
fn hsla_mapping_preserves_alpha() {
    assert_approx(solid_hsla(tokens::color::dark::TEXT_PRIMARY).a, 1.0);
    assert_approx(
        translucent_hsla(tokens::color::dark::SURFACE_SCRIM).a,
        0xc2 as f32 / 255.0,
    );
}

/// 逐一核对 Palette 字段与源令牌的对应关系；`has_alpha` 与 tokens.rs
/// 文档注释中的「含 alpha」标记一致。
macro_rules! palette_cases {
    ($mode:ident) => {{
        let p = if stringify!($mode) == "dark" {
            Palette::dark()
        } else {
            Palette::light()
        };
        vec![
            (p.surface_inset, tokens::color::$mode::SURFACE_INSET, false),
            (
                p.surface_canvas,
                tokens::color::$mode::SURFACE_CANVAS,
                false,
            ),
            (
                p.surface_sidebar,
                tokens::color::$mode::SURFACE_SIDEBAR,
                false,
            ),
            (p.surface_card, tokens::color::$mode::SURFACE_CARD, false),
            (
                p.surface_card_muted,
                tokens::color::$mode::SURFACE_CARD_MUTED,
                false,
            ),
            (
                p.surface_raised,
                tokens::color::$mode::SURFACE_RAISED,
                false,
            ),
            (
                p.surface_composer,
                tokens::color::$mode::SURFACE_COMPOSER,
                false,
            ),
            (
                p.surface_floating,
                tokens::color::$mode::SURFACE_FLOATING,
                false,
            ),
            (
                p.surface_control,
                tokens::color::$mode::SURFACE_CONTROL,
                false,
            ),
            (
                p.surface_terminal,
                tokens::color::$mode::SURFACE_TERMINAL,
                false,
            ),
            (p.surface_scrim, tokens::color::$mode::SURFACE_SCRIM, true),
            (
                p.surface_header_glass,
                tokens::color::$mode::SURFACE_HEADER_GLASS,
                true,
            ),
            (
                p.interaction_hover,
                tokens::color::$mode::INTERACTION_HOVER,
                true,
            ),
            (
                p.interaction_selected,
                tokens::color::$mode::INTERACTION_SELECTED,
                true,
            ),
            (
                p.interaction_pressed,
                tokens::color::$mode::INTERACTION_PRESSED,
                true,
            ),
            (
                p.interaction_selection,
                tokens::color::$mode::INTERACTION_SELECTION,
                true,
            ),
            (
                p.interaction_scrollbar_thumb,
                tokens::color::$mode::INTERACTION_SCROLLBAR_THUMB,
                true,
            ),
            (
                p.interaction_scrollbar_thumb_hover,
                tokens::color::$mode::INTERACTION_SCROLLBAR_THUMB_HOVER,
                true,
            ),
            (p.text_primary, tokens::color::$mode::TEXT_PRIMARY, false),
            (
                p.text_secondary,
                tokens::color::$mode::TEXT_SECONDARY,
                false,
            ),
            (p.text_tertiary, tokens::color::$mode::TEXT_TERTIARY, false),
            (p.text_ghost, tokens::color::$mode::TEXT_GHOST, false),
            (p.text_code, tokens::color::$mode::TEXT_CODE, false),
            (
                p.border_hairline,
                tokens::color::$mode::BORDER_HAIRLINE,
                false,
            ),
            (p.border_subtle, tokens::color::$mode::BORDER_SUBTLE, false),
            (p.border_strong, tokens::color::$mode::BORDER_STRONG, false),
            (
                p.border_focus_ring,
                tokens::color::$mode::BORDER_FOCUS_RING,
                false,
            ),
            (
                p.action_inverse,
                tokens::color::$mode::ACTION_INVERSE,
                false,
            ),
            (
                p.action_inverse_hover,
                tokens::color::$mode::ACTION_INVERSE_HOVER,
                false,
            ),
            (
                p.action_on_inverse,
                tokens::color::$mode::ACTION_ON_INVERSE,
                false,
            ),
            (
                p.action_disabled_bg,
                tokens::color::$mode::ACTION_DISABLED_BG,
                false,
            ),
            (
                p.action_disabled_fg,
                tokens::color::$mode::ACTION_DISABLED_FG,
                false,
            ),
            (
                p.semantic_accent,
                tokens::color::$mode::SEMANTIC_ACCENT,
                false,
            ),
            (
                p.semantic_accent_soft,
                tokens::color::$mode::SEMANTIC_ACCENT_SOFT,
                true,
            ),
            (
                p.semantic_accent_border,
                tokens::color::$mode::SEMANTIC_ACCENT_BORDER,
                true,
            ),
            (
                p.semantic_running,
                tokens::color::$mode::SEMANTIC_RUNNING,
                false,
            ),
            (
                p.semantic_running_soft,
                tokens::color::$mode::SEMANTIC_RUNNING_SOFT,
                true,
            ),
            (
                p.semantic_running_border,
                tokens::color::$mode::SEMANTIC_RUNNING_BORDER,
                true,
            ),
            (
                p.semantic_success,
                tokens::color::$mode::SEMANTIC_SUCCESS,
                false,
            ),
            (
                p.semantic_success_soft,
                tokens::color::$mode::SEMANTIC_SUCCESS_SOFT,
                true,
            ),
            (
                p.semantic_warning,
                tokens::color::$mode::SEMANTIC_WARNING,
                false,
            ),
            (
                p.semantic_warning_soft,
                tokens::color::$mode::SEMANTIC_WARNING_SOFT,
                true,
            ),
            (
                p.semantic_warning_border,
                tokens::color::$mode::SEMANTIC_WARNING_BORDER,
                true,
            ),
            (
                p.semantic_danger,
                tokens::color::$mode::SEMANTIC_DANGER,
                false,
            ),
            (
                p.semantic_danger_soft,
                tokens::color::$mode::SEMANTIC_DANGER_SOFT,
                true,
            ),
            (
                p.semantic_danger_border,
                tokens::color::$mode::SEMANTIC_DANGER_BORDER,
                true,
            ),
            (
                p.semantic_handoff,
                tokens::color::$mode::SEMANTIC_HANDOFF,
                false,
            ),
            (
                p.semantic_handoff_soft,
                tokens::color::$mode::SEMANTIC_HANDOFF_SOFT,
                true,
            ),
            (
                p.semantic_code_wash,
                tokens::color::$mode::SEMANTIC_CODE_WASH,
                true,
            ),
        ]
    }};
}

#[test]
fn palette_dark_matches_tokens() {
    let p = Palette::dark();
    assert!(p.is_dark);
    for (field, token, has_alpha) in palette_cases!(dark) {
        let expected = if has_alpha {
            translucent_hsla(token)
        } else {
            solid_hsla(token)
        };
        assert_eq!(field, expected, "字段与令牌 0x{token:08x} 不匹配");
    }
}

#[test]
fn palette_light_matches_tokens() {
    let p = Palette::light();
    assert!(!p.is_dark);
    for (field, token, has_alpha) in palette_cases!(light) {
        let expected = if has_alpha {
            translucent_hsla(token)
        } else {
            solid_hsla(token)
        };
        assert_eq!(field, expected, "字段与令牌 0x{token:08x} 不匹配");
    }
}

#[test]
fn accent_presets_match_tokens() {
    for preset in AccentPreset::ALL {
        let expected_dark = match preset {
            AccentPreset::Emerald => tokens::accent_presets::emerald::DARK,
            AccentPreset::Ocean => tokens::accent_presets::ocean::DARK,
            AccentPreset::Violet => tokens::accent_presets::violet::DARK,
            AccentPreset::Amber => tokens::accent_presets::amber::DARK,
            AccentPreset::Rose => tokens::accent_presets::rose::DARK,
            AccentPreset::Cyan => tokens::accent_presets::cyan::DARK,
        };
        let expected_light = match preset {
            AccentPreset::Emerald => tokens::accent_presets::emerald::LIGHT,
            AccentPreset::Ocean => tokens::accent_presets::ocean::LIGHT,
            AccentPreset::Violet => tokens::accent_presets::violet::LIGHT,
            AccentPreset::Amber => tokens::accent_presets::amber::LIGHT,
            AccentPreset::Rose => tokens::accent_presets::rose::LIGHT,
            AccentPreset::Cyan => tokens::accent_presets::cyan::LIGHT,
        };
        assert_eq!(
            preset.dark(),
            solid_hsla(expected_dark),
            "{preset:?} 深色预设不符"
        );
        assert_eq!(
            preset.light(),
            solid_hsla(expected_light),
            "{preset:?} 浅色预设不符"
        );
        // 预设色为不透明色。
        assert_approx(preset.dark().a, 1.0);
        assert_approx(preset.light().a, 1.0);
    }
}

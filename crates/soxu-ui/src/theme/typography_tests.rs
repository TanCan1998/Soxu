use super::*;

#[test]
fn code_ligatures_explicitly_enable_and_disable_both_features() {
    for enabled in [true, false] {
        let config = TypographyConfig {
            code_ligatures: enabled,
            ..Default::default()
        };
        let value = u32::from(enabled);
        assert_eq!(
            config.code_font_features().tag_value_list(),
            &[("calt".to_owned(), value), ("liga".to_owned(), value)]
        );
    }
}

#[test]
fn defaults_match_the_existing_hardcoded_typography() {
    let config = TypographyConfig::default();
    assert_eq!(config.ui_family, tokens::typography::FONT_SANS);
    assert_eq!(config.code_family, tokens::typography::FONT_MONO);
    assert_eq!(config.code_size_px, 13.0);
    assert_eq!(config.effective_code_family(), config.code_family);
    assert_eq!(config.code_line_height(), px(13.0 * 1.55));
}

#[test]
fn code_follows_ui_switches_the_effective_family_and_clamps_sizes() {
    let config = TypographyConfig {
        code_follows_ui: true,
        ..TypographyConfig::default()
    };
    assert_eq!(config.effective_code_family(), config.ui_family);
    assert_eq!(
        TypographyConfig::default()
            .with_code_size_px(2.0)
            .code_size_px,
        8.0
    );
    assert_eq!(
        TypographyConfig::default()
            .with_ui_size_px(100.0)
            .ui_size_px,
        32.0
    );
    assert_eq!(
        TypographyConfig {
            tab_size: 0,
            ..TypographyConfig::default()
        }
        .tab_width(),
        1
    );
}

#[test]
fn sp_scales_with_the_ui_size_while_px_stays_fixed() {
    let config = TypographyConfig::default().with_ui_size_px(18.0);
    assert_eq!(config.sp(18.0), rems(1.0));
    assert_eq!(config.px(18.0), px(18.0));
}

#[gpui::test]
fn global_falls_back_to_defaults_before_installation(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        assert!(!cx.has_global::<TypographyConfig>());
        assert_eq!(current(cx), TypographyConfig::default());
        set(TypographyConfig::default().with_code_size_px(16.0), cx);
        assert_eq!(current(cx).code_size_px, 16.0);
    });
}

#[test]
fn ui_scale_and_scaled_px_follow_ui_size_with_clamping() {
    let default = TypographyConfig::default();
    assert!((default.ui_scale() - 1.0).abs() < 1e-6);
    assert_eq!(default.scaled_px(24.0), px(24.0));

    let enlarged = TypographyConfig::default().with_ui_size_px(21.0);
    assert!((enlarged.ui_scale() - 1.5).abs() < 1e-6);
    assert_eq!(enlarged.scaled_px(14.0), px(21.0));
    assert_eq!(enlarged.scaled_px(24.0), px(36.0));

    let tiny = TypographyConfig {
        ui_size_px: 1.0,
        ..TypographyConfig::default()
    };
    assert!((tiny.ui_scale() - 0.6).abs() < 1e-6);
    assert_eq!(tiny.scaled_px(10.0), px(6.0));

    let huge = TypographyConfig {
        ui_size_px: 100.0,
        ..TypographyConfig::default()
    };
    assert!((huge.ui_scale() - 2.5).abs() < 1e-6);
    assert_eq!(huge.scaled_px(10.0), px(25.0));
}

#[test]
fn rhythm_constants_match_design_spec() {
    assert_eq!(rhythm::GAP_TIGHT_PX, 4.0);
    assert_eq!(rhythm::GAP_INNER_PX, 8.0);
    assert_eq!(rhythm::GAP_CARD_PX, 12.0);
    assert_eq!(rhythm::GAP_SECTION_PX, 20.0);
    assert_eq!(rhythm::GAP_GROUP_PX, 24.0);
    assert_eq!(rhythm::SCROLL_BOTTOM_PAD_PX, 28.0);
    assert_eq!(rhythm::BAR_HEIGHT_PX, 42.0);
    assert_eq!(rhythm::SEGMENTED_HEIGHT_PX, 38.0);
    assert_eq!(rhythm::SEGMENTED_PAD_PX, 4.0);
    assert_eq!(rhythm::SEGMENTED_ITEM_HEIGHT_PX, 30.0);
    assert_eq!(rhythm::INPUT_HEIGHT_PX, 38.0);
    assert_eq!(rhythm::INPUT_HEIGHT_LG_PX, 40.0);
    assert_eq!(rhythm::INPUT_PAD_X_PX, 14.0);
    assert_eq!(rhythm::NAV_ROW_MIN_HEIGHT_PX, 36.0);
    assert_eq!(rhythm::NAV_ROW_COMFORT_HEIGHT_PX, 38.0);
    assert_eq!(rhythm::PILL_HEIGHT_PX, 30.0);
    assert_eq!(rhythm::PILL_HEIGHT_LG_PX, 34.0);
    assert_eq!(rhythm::PILL_PAD_X_PX, 12.0);
    assert_eq!(rhythm::PILL_PAD_X_LG_PX, 14.0);
    assert_eq!(rhythm::COMPACT_PILL_HEIGHT_PX, 26.0);
    assert_eq!(rhythm::COMPACT_PILL_HEIGHT_LG_PX, 28.0);
    assert_eq!(rhythm::COMPACT_PILL_PAD_X_PX, 10.0);
    assert_eq!(rhythm::MATRIX_BADGE_HEIGHT_PX, 24.0);
    assert_eq!(rhythm::MATRIX_BADGE_PAD_X_PX, 8.0);
    assert_eq!(rhythm::CARD_PAD_PX, 16.0);
    assert_eq!(rhythm::CARD_PAD_LG_PX, 20.0);
    assert_eq!(rhythm::MODAL_PAD_PX, 20.0);
    assert_eq!(rhythm::MODAL_PAD_LG_PX, 24.0);
}

#[test]
fn typography_ext_applies_size_weight_line_height_and_color_tokens() {
    let palette = Palette::dark();
    let typo = TypographyConfig::default().with_ui_size_px(21.0);

    let mut hero = gpui::div().text_hero(&palette, &typo);
    assert_eq!(hero.style().text.font_size, Some(px(36.0).into()));
    assert_eq!(hero.style().text.font_weight, Some(FontWeight::SEMIBOLD));
    assert_eq!(hero.style().text.line_height, Some(relative(1.3)));
    assert_eq!(hero.style().text.color, Some(palette.text_primary));

    let mut title = gpui::div().text_title(&palette, &typo);
    assert_eq!(title.style().text.font_size, Some(px(17.0 * 1.5).into()));
    assert_eq!(title.style().text.font_weight, Some(FontWeight::SEMIBOLD));
    assert_eq!(title.style().text.line_height, Some(relative(1.4)));
    assert_eq!(title.style().text.color, Some(palette.text_primary));

    let mut strong = gpui::div().text_body_strong(&palette, &typo);
    assert_eq!(strong.style().text.font_size, Some(px(21.0).into()));
    assert_eq!(strong.style().text.font_weight, Some(FontWeight::MEDIUM));
    assert_eq!(strong.style().text.line_height, Some(relative(1.5)));
    assert_eq!(strong.style().text.color, Some(palette.text_primary));

    let mut body = gpui::div().text_body(&palette, &typo);
    assert_eq!(body.style().text.font_size, Some(px(21.0).into()));
    assert_eq!(body.style().text.font_weight, Some(FontWeight::NORMAL));
    assert_eq!(body.style().text.line_height, Some(relative(1.6)));
    assert_eq!(body.style().text.color, Some(palette.text_secondary));

    let mut meta = gpui::div().text_meta(&palette, &typo);
    assert_eq!(meta.style().text.font_size, Some(px(18.0).into()));
    assert_eq!(meta.style().text.font_weight, Some(FontWeight::NORMAL));
    assert_eq!(meta.style().text.line_height, Some(relative(1.5)));
    assert_eq!(meta.style().text.color, Some(palette.text_muted()));

    let mut default_meta = gpui::div().text_meta_default(&palette);
    assert_eq!(default_meta.style().text.font_size, Some(px(12.0).into()));
    assert_eq!(default_meta.style().text.color, Some(palette.text_tertiary));
}

#[gpui::test]
fn typography_convenience_methods_match_explicit_config(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        for palette in [Palette::light(), Palette::dark()] {
            let custom = TypographyConfig::default().with_ui_size_px(21.0);
            set(custom.clone(), cx);
            macro_rules! check {
                ($base:ident, $default:ident, $app:ident) => {
                    assert_eq!(
                        gpui::div().$default(&palette).style().text,
                        gpui::div()
                            .$base(&palette, &TypographyConfig::default())
                            .style()
                            .text,
                    );
                    assert_eq!(
                        gpui::div().$app(&palette, cx).style().text,
                        gpui::div().$base(&palette, &custom).style().text,
                    );
                };
            }
            check!(text_hero, text_hero_default, text_hero_app);
            check!(text_title, text_title_default, text_title_app);
            check!(
                text_body_strong,
                text_body_strong_default,
                text_body_strong_app
            );
            check!(text_body, text_body_default, text_body_app);
            check!(text_meta, text_meta_default, text_meta_app);
        }
    });
}

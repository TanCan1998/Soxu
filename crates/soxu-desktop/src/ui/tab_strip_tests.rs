//! 页签条材质分支回归（从 `tab_strip.rs` 拆分，保持生产文件 ≤ 500 行）。

use super::*;
use crate::theme::gpui_colors::Palette;
use crate::ui::tabs::TAB_FIXED_ACTIONS_WIDTH_PX;

#[test]
fn session_tab_layout_reserves_fixed_actions_and_gaps() {
    let mut tabs = SessionTabs::new();
    for index in 0..5 {
        tabs.open(SessionTab::new(
            index.to_string(),
            "Session",
            "codex",
            TabStatus::Idle,
        ));
    }
    let fixed =
        2.0 * TAB_STRIP_PADDING_PX + TAB_ACTION_GROUP_PADDING_PX + TAB_FIXED_ACTIONS_WIDTH_PX;
    let gaps = 4.0 * rhythm::GAP_TIGHT_PX;
    let available = 5.0 * crate::ui::tabs::TAB_MIN_WIDTH_PX + fixed + gaps;
    assert_eq!(TAB_STRIP_HEIGHT_PX, 42.0);
    assert!(!strip_geometry(&tabs, available).scrollable);
    assert!(strip_geometry(&tabs, available - 1.0).scrollable);
    assert_eq!(TAB_ACTION_SIZE_PX, 20.0);
    assert_eq!(
        FIXED_ACTION_SIZE_PX, 28.0,
        "收件箱/历史固定键为 28×28 独立热区"
    );
    assert_eq!(
        TAB_FIXED_ACTIONS_WIDTH_PX, 100.0,
        "右侧固定操作组 = +（32）+ 收件箱（28）+ 历史（28）+ 两处 6px 间隙"
    );
}

#[test]
fn solid_and_mica_alt_tab_strip_branches_follow_material_contract() {
    let solid = Palette::dark();
    assert_eq!(solid.material, SurfaceMaterial::Solid);
    let solid_chrome = tab_strip_chrome(&solid);
    assert_eq!(
        solid_chrome.strip_background,
        Some(solid.surface_sidebar),
        "Solid 保留原不透明轨底"
    );
    assert_eq!(
        solid_chrome.active_tab_background,
        Some(solid.surface_canvas),
        "Solid 活跃页签贴合画布"
    );
    assert_eq!(solid_chrome.strip_bottom_border, None);
    assert_eq!(solid_chrome.active_tab_top_border, None);

    let glass = Palette::dark().with_material(SurfaceMaterial::MicaAlt);
    assert!(glass.surface_canvas.a < 1.0, "毛玻璃画布为半透明纸面");
    let glass_chrome = tab_strip_chrome(&glass);
    assert_eq!(
        glass_chrome.strip_background, None,
        "毛玻璃轨底不得在纸面上叠铺 surface_sidebar"
    );
    assert_eq!(
        glass_chrome.active_tab_background, None,
        "毛玻璃活跃页签不得二次叠铺 surface_canvas"
    );
    assert_eq!(
        glass_chrome.strip_bottom_border,
        Some(glass.border_hairline),
        "透明轨底以底部细线分隔"
    );
    assert_eq!(
        glass_chrome.active_tab_top_border,
        Some(glass.border_subtle),
        "活跃页签仅保留纯顶部细边"
    );
}

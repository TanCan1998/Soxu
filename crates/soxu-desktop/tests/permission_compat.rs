use soxu_desktop::composer::{PERMISSION_CATALOG, PermissionMeta, PermissionState};
use soxu_protocol::PermissionLevel;

#[test]
fn public_permission_glyphs_match_the_legacy_api() {
    let expected_glyphs = [
        (PermissionLevel::Plan, "◇"),
        (PermissionLevel::ReadOnly, "◌"),
        (PermissionLevel::Ask, "◐"),
        (PermissionLevel::AutoEdit, "◑"),
        (PermissionLevel::FullAccess, "●"),
        (PermissionLevel::Turbo, "◆"),
    ];

    let mut state = PermissionState::new();
    for (meta, (level, glyph)) in PERMISSION_CATALOG.iter().zip(expected_glyphs) {
        let meta: &PermissionMeta = meta;
        assert_eq!(meta.level, level);
        assert_eq!(meta.glyph, glyph, "目录档位 {level:?}");

        state.try_set(level);
        assert_eq!(state.current(), level);
        assert_eq!(state.glyph(), glyph, "状态档位 {level:?}");
    }
}

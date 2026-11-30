use std::path::Path;

use soxu_desktop::preview::{load_fixture, parse_preview_fixture_args};
use soxu_desktop::timeline::model::TimelineRowKind;

#[test]
fn preview_fixture_covers_every_rendered_row_kind() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/session-preview.json");
    let snapshot = load_fixture(&fixture).expect("随仓库提供的夹具应可加载");
    for kind in TimelineRowKind::ALL {
        assert!(
            snapshot.rows().iter().any(|row| row.kind == kind),
            "缺少行类别 {kind:?}"
        );
    }
}

#[test]
fn command_line_parser_accepts_one_fixture_path() {
    assert_eq!(
        parse_preview_fixture_args(["--preview-fixture", "session-preview.json"])
            .expect("夹具参数应解析成功"),
        Some("session-preview.json".into())
    );
}

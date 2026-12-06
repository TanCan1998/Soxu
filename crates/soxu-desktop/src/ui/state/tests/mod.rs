use super::*;
use crate::ui::tabs::{SessionTab, TabStatus};

mod dock;
mod inspector;
mod navigation;
mod workspace;

fn catalog() -> SearchCatalog {
    SearchCatalog::seeded()
}

fn ctx<'a>(now_ms: u64, catalog: &'a SearchCatalog) -> ActionContext<'a> {
    ActionContext {
        now_ms,
        catalog,
        connected: true,
        snapshot: None,
        narrow: false,
        sidebar_narrow: false,
        capabilities: None,
    }
}

fn diff_file(path: &str) -> crate::right_panel::DiffFile {
    crate::right_panel::DiffFile::new(
        soxu_protocol::GitPathChange {
            kind: soxu_protocol::GitPathChangeKind::Modified,
            path: path.to_owned(),
            previous_path: None,
        },
        3,
        1,
    )
}

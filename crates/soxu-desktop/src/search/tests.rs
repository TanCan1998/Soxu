use super::*;
use crate::search::cache::QueryOutcome;

fn catalog() -> SearchCatalog {
    let mut catalog = SearchCatalog::seeded();
    catalog.push(SearchItem::new(
        "sess-1",
        SearchSection::Sessions,
        "feat/140 搜索面板",
        SearchAction::OpenSession {
            session_id: "sess-1".to_string(),
        },
    ));
    catalog.push(SearchItem::new(
        "file-1",
        SearchSection::Files,
        "search/mod.rs",
        SearchAction::OpenFile {
            path: "crates/soxu-desktop/src/search/mod.rs".to_string(),
        },
    ));
    catalog
}

fn opened() -> (PaletteState, SearchCatalog) {
    let catalog = catalog();
    let mut state = PaletteState::new();
    state.push_layer(FocusLayer::WorkbenchGlobal);
    assert!(state.open(&catalog));
    (state, catalog)
}

/// 06 页 §二几何：宽 640 / 最高 440 / 输入区 52 / 分区头 26 / 行高 40·54·48 / 键位栏 36。
#[test]
fn palette_geometry_matches_spec() {
    assert_eq!(PALETTE_WIDTH_PX, 640.0);
    assert_eq!(PALETTE_MAX_HEIGHT_PX, 440.0);
    assert_eq!(PALETTE_INPUT_HEIGHT_PX, 52.0);
    assert_eq!(PALETTE_TOP_INSET_VH, 12.0);
    assert_eq!(PALETTE_RADIUS_PX, 16.0);
    assert_eq!(SECTION_HEADER_HEIGHT_PX, 26.0);
    assert_eq!(FOOTER_HEIGHT_PX, 36.0);
    assert_eq!(EMPTY_STATE_HEIGHT_PX, 160.0);

    let plain = SearchItem::new(
        "p",
        SearchSection::Suggested,
        "推荐",
        SearchAction::RunCommand {
            command: "p".to_string(),
        },
    );
    assert_eq!(row_height(&plain), ROW_HEIGHT_PX);
    let with_subtitle = plain.clone().with_subtitle("摘要");
    assert_eq!(row_height(&with_subtitle), ROW_WITH_SUBTITLE_HEIGHT_PX);
    let file = SearchItem::new(
        "f",
        SearchSection::Files,
        "a.rs",
        SearchAction::OpenFile {
            path: "a.rs".to_string(),
        },
    )
    .with_subtitle("src · fn");
    assert_eq!(
        row_height(&file),
        FILE_ROW_HEIGHT_PX,
        "文件结果行 48px 优先于带摘要 54px"
    );

    let empty = SearchResultSet::empty();
    assert_eq!(
        palette_height(&empty),
        PALETTE_INPUT_HEIGHT_PX + EMPTY_STATE_HEIGHT_PX + FOOTER_HEIGHT_PX
    );
}

/// 打开即定位首行并进入 CommandPalette 焦点层；关闭还原到打开前所在层。
#[test]
fn open_locates_first_row_and_close_restores_focus() {
    let (mut state, _catalog) = opened();
    assert!(state.is_open());
    assert_eq!(state.focus().effective_context(), "CommandPalette");
    assert_eq!(state.active_section(), Some(SearchSection::Suggested));
    assert_eq!(state.active_id(), state.results().first_id());
    assert!(!state.has_query());

    state.close();
    assert!(!state.is_open());
    assert_eq!(state.focus().effective_context(), "WorkbenchGlobal");
    assert!(state.results().is_empty());
    assert_eq!(state.active_id(), None);
}

/// 双段 `Esc`：第一次只清空搜索框并保留焦点，第二次才关闭并还原焦点。
#[test]
fn double_escape_clears_then_closes() {
    let (mut state, catalog) = opened();
    let ctx = KeyContext::new(0, &catalog);
    assert!(matches!(
        state.set_query("设置", 0),
        QueryOutcome::Pending | QueryOutcome::Ready(_)
    ));
    state.poll(DEBOUNCE_MS, &catalog);
    assert!(state.has_query());

    // 第一段：清空，面板仍然打开、焦点仍在面板。
    assert_eq!(
        resolve(&mut state, PaletteKey::Escape, &ctx),
        KeyOutcome::Cleared
    );
    assert!(!state.has_query());
    assert!(state.is_open());
    assert_eq!(state.focus().effective_context(), "CommandPalette");
    assert!(!state.results().is_empty(), "清空后回到空查询的默认结果");

    // 第二段：关闭并还原焦点。
    assert_eq!(
        resolve(&mut state, PaletteKey::Escape, &ctx),
        KeyOutcome::Closed
    );
    assert!(!state.is_open());
    assert_eq!(state.focus().effective_context(), "WorkbenchGlobal");

    // 已关闭时 Esc 不再被面板消费。
    assert_eq!(
        resolve(&mut state, PaletteKey::Escape, &ctx),
        KeyOutcome::Ignored
    );
}

/// `⌘K` 打开幂等；模态锁定时拒绝夺焦。
#[test]
fn toggle_opens_once_and_respects_modal_lock() {
    let catalog = catalog();
    let ctx = KeyContext::new(0, &catalog);
    let mut state = PaletteState::new();
    state.push_layer(FocusLayer::WorkbenchGlobal);
    assert_eq!(
        resolve(&mut state, PaletteKey::Toggle, &ctx),
        KeyOutcome::Opened
    );
    assert_eq!(state.focus().effective_context(), "CommandPalette");
    assert_eq!(
        resolve(&mut state, PaletteKey::Toggle, &ctx),
        KeyOutcome::Ignored
    );

    let mut locked = PaletteState::new();
    locked.push_layer(FocusLayer::ModalDialog);
    assert!(!locked.open(&catalog), "模态锁定时命令面板不得打开");
    assert_eq!(locked.focus().effective_context(), "ModalDialog");
}

/// 上下键只在既有结果集上移动选中：不重算、不查缓存、不进入防抖。
#[test]
fn arrow_keys_move_selection_without_recomputing() {
    let (mut state, _catalog) = opened();
    let before = state.results().clone();
    let cache_len = state.cache().len();
    let hits = state.cache().hits();
    let misses = state.cache().misses();

    assert_eq!(state.move_selection(1), KeyOutcome::Moved);
    let first = before.visible_ids()[0].to_string();
    let second = before.visible_ids()[1].to_string();
    assert_eq!(state.active_id(), Some(second.as_str()));
    assert_eq!(state.move_selection(-1), KeyOutcome::Moved);
    assert_eq!(state.active_id(), Some(first.as_str()));

    assert_eq!(state.results(), &before, "移动选中不得改变结果集");
    assert_eq!(state.cache().len(), cache_len, "移动选中不得触发新查询");
    assert_eq!(state.cache().hits(), hits);
    assert_eq!(state.cache().misses(), misses);
    assert!(!state.is_pending());
    assert_eq!(state.query(), "", "移动选中不得动查询串");

    // 取模回绕：首行继续向上 → 末行。
    let last = before.visible_ids()[before.total_rows() - 1].to_string();
    assert!(state.select(&first));
    assert_eq!(state.move_selection(-1), KeyOutcome::Moved);
    assert_eq!(state.active_id(), Some(last.as_str()));

    // 空结果集时上下键被忽略。
    let mut empty = PaletteState::new();
    assert_eq!(empty.move_selection(1), KeyOutcome::Ignored);
}

/// `⇥ / ⇧⇥` 按分区跳转并回绕，同样不重算结果。
#[test]
fn section_jump_lands_on_adjacent_section_head() {
    let (mut state, _catalog) = opened();
    let before = state.results().clone();
    assert_eq!(state.active_section(), Some(SearchSection::Suggested));

    assert_eq!(state.jump_section(1), KeyOutcome::SectionJumped);
    assert_eq!(state.active_section(), Some(SearchSection::Sessions));
    assert_eq!(state.active_id(), Some("sess-1"));

    assert_eq!(state.jump_section(1), KeyOutcome::SectionJumped);
    assert_eq!(state.active_section(), Some(SearchSection::Files));
    assert_eq!(state.active_id(), Some("file-1"));

    // Commands 区尾行 → 回绕到 Suggested 首行。
    assert_eq!(state.jump_section(1), KeyOutcome::SectionJumped);
    assert_eq!(state.active_section(), Some(SearchSection::Commands));
    assert_eq!(state.jump_section(1), KeyOutcome::SectionJumped);
    assert_eq!(state.active_section(), Some(SearchSection::Suggested));

    // 反向回绕。
    assert_eq!(state.jump_section(-1), KeyOutcome::SectionJumped);
    assert_eq!(state.active_section(), Some(SearchSection::Commands));

    assert_eq!(state.results(), &before, "分区跳转不得重算结果");
    assert_eq!(state.jump_section(0), KeyOutcome::Ignored);
}

/// `↵` 执行选中行动作并关闭面板。
#[test]
fn confirm_returns_action_and_closes() {
    let (mut state, _catalog) = opened();
    assert_eq!(state.active_id(), state.results().first_id());
    let outcome = state.confirm();
    match outcome {
        KeyOutcome::Confirmed(action) => {
            assert!(matches!(action, SearchAction::RunCommand { .. }))
        }
        other => panic!("期望执行动作，实际 {other:?}"),
    }
    assert!(!state.is_open());
    assert_eq!(state.focus().effective_context(), "WorkbenchGlobal");
    assert_eq!(state.confirm(), KeyOutcome::Ignored, "已关闭时 ↵ 不再执行");
}

/// 防抖与缓存贯通：连续输入只在 90ms 到点后重算一次，二次相同查询直接命中。
#[test]
fn typing_is_debounced_and_cached() {
    let (mut state, catalog) = opened();
    let base_cache = state.cache().len();
    assert_eq!(state.set_query("设", 0), QueryOutcome::Pending);
    assert_eq!(state.set_query("设置", 40), QueryOutcome::Pending);
    assert!(!state.poll(100, &catalog), "40 + 90 未到，不得重算");
    assert!(state.poll(130, &catalog), "到点必须重算一次");
    assert_eq!(state.cache().len(), base_cache + 1);

    assert!(
        state
            .results()
            .sections()
            .iter()
            .any(|section| { section.section() == SearchSection::Commands })
    );

    // 选中态跨查询刷新按 ID 保位。
    let active = state.active_id().map(str::to_string);
    assert!(active.is_some());
    assert!(matches!(
        state.set_query("设置", 500),
        QueryOutcome::Ready(_)
    ));
    assert_eq!(state.active_id().map(str::to_string), active);
}

/// 缩小查询后再放宽，选中行消失时回落到新结果首行，而不是留空。
#[test]
fn selection_falls_back_to_first_row_when_it_disappears() {
    let (mut state, catalog) = opened();
    state.set_query("命令", 0);
    state.poll(DEBOUNCE_MS, &catalog);
    let narrowed = state.results().first_id().map(str::to_string);
    assert!(narrowed.is_some());
    state.apply_results(SearchResultSet::empty());
    assert_eq!(state.active_id(), None);
    state.clear_query(&catalog);
    assert_eq!(state.active_id(), state.results().first_id());
}

/// 预览入口用占位目录即可渲染（不依赖任何 I/O 或 GPU 上下文）。
#[test]
fn preview_entry_point_uses_pure_catalog() {
    let catalog = SearchCatalog::seeded();
    let state = PaletteState::new();
    assert!(!state.is_open());
    assert!(state.active_item().is_none());
    assert!(state.cache().is_empty());
    assert_eq!(catalog.len(), 9);
}

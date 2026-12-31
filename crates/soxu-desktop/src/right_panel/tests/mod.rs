//! 右栏状态、页签、过滤与提交入口回归（原 `right_panel::mod` 内联测试）。

mod diff_parse;
mod diff_virtual;
mod files_index;
mod scripts_state;
mod terminal;
mod wave_e1;

use crate::focus::{FocusDecision, FocusLayer, FocusStack};
use crate::modals::{ModalHost, ModalKind};
use crate::right_panel::diff::model::{DiffBase, DiffFile, DiffLoadState, DiffState, DiffViewMode};
use crate::right_panel::diff::parse::MAX_DIFF_LINES;
use crate::right_panel::files::FileTree;
use crate::right_panel::{
    FileRowAction, FilterFocus, RightPanelState, RightPanelTab, SPLIT_MIN_WIDTH_PX, TAB_COUNT,
    TAB_HEADER_HEIGHT_PX,
};
use soxu_protocol::{GitPathChange, GitPathChangeKind};

fn change(kind: GitPathChangeKind, path: &str) -> GitPathChange {
    GitPathChange {
        kind,
        path: path.to_string(),
        previous_path: None,
    }
}

/// 五页签固定顺序（§8.3）、文案与审阅焦点层。
#[test]
fn tabs_follow_design_order() {
    assert_eq!(RightPanelTab::ALL.len(), TAB_COUNT);
    assert_eq!(RightPanelTab::ALL[0], RightPanelTab::Diff);
    assert_eq!(RightPanelTab::ALL[1], RightPanelTab::Artifact);
    assert_eq!(RightPanelTab::ALL[2], RightPanelTab::Files);
    assert_eq!(RightPanelTab::ALL[3], RightPanelTab::Scripts);
    assert_eq!(RightPanelTab::ALL[4], RightPanelTab::Terminal);
    assert_eq!(RightPanelTab::Diff.label(), "变更对比");
    assert_eq!(RightPanelTab::Artifact.label(), "产物");
    assert_eq!(RightPanelTab::Artifact.index(), 1);
    assert_eq!(RightPanelTab::Artifact.selector(), "right-tab:1");
    assert_eq!(RightPanelTab::Files.focus_layer(), FocusLayer::ReviewDiff);
    // 页签头高度与工作台统一栏高同源。
    assert_eq!(TAB_HEADER_HEIGHT_PX, soxu_ui::rhythm::BAR_HEIGHT_PX);
    assert_eq!(TAB_HEADER_HEIGHT_PX, 42.0);
}

/// 极窄栏即使检查点加载失败，固定操作键仍在同一行且完全可见。
#[gpui::test]
fn narrow_diff_toolbar_keeps_commit_and_review_toggle_visible(cx: &mut gpui::TestAppContext) {
    use crate::right_panel::{CheckpointListState, PanelHost, RightPanelCommand, diff, tabs};
    use crate::ui::state::WorkbenchAction;
    use gpui::{Context, Entity, IntoElement, Render, Window, div, prelude::*, px, size};
    use soxu_ui::text_input::TextField;

    struct Host {
        field: Entity<TextField>,
        state: RightPanelState,
    }
    impl Render for Host {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let palette = soxu_ui::Palette::dark();
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(tabs::tab_header(&self.state, &palette, false, cx))
                .child(diff::view::diff_toolbar(
                    &self.state,
                    &palette,
                    window.viewport_size().width.as_f32(),
                    &self.field,
                    cx,
                ))
        }
    }
    impl PanelHost for Host {
        fn dispatch_panel(&mut self, _: WorkbenchAction, _: &mut Window, _: &mut Context<Self>) {}
        fn measure_terminal(&mut self, _: f32, _: f32, _: &mut Window, _: &mut Context<Self>) {}
        fn send_panel_command(
            &mut self,
            _: RightPanelCommand,
            _: &mut Window,
            _: &mut Context<Self>,
        ) {
        }
    }
    cx.update(soxu_ui::init);
    for width in [280.0, 320.0, 380.0, 480.0] {
        let handle = cx.open_window(size(px(width), px(480.0)), |_, cx| {
            let mut state = RightPanelState::placeholder();
            state.diff.checkpoint_load = CheckpointListState::Failed {
                summary: "Error".into(),
                remediation: "Retry".into(),
            };
            Host {
                field: cx.new(|cx| TextField::new("", cx)),
                state,
            }
        });
        let visual = gpui::VisualTestContext::from_window(*handle, cx).into_mut();
        visual.run_until_parked();
        let toolbar = visual.debug_bounds("diff-toolbar").expect("工具栏");
        let inputs = visual
            .debug_bounds("diff-toolbar-inputs")
            .expect("左侧滚动槽");
        let commit = visual.debug_bounds("diff-commit").expect("提交");
        let mode = visual.debug_bounds("diff-mode").expect("单栏切换");
        let refresh = visual.debug_bounds("diff-refresh").expect("刷新");
        let tabs = visual.debug_bounds("right-tab-scroll").expect("页签滚动槽");
        let review = visual.debug_bounds("review-full-width").expect("全宽切换");
        let base = visual.debug_bounds("diff-base-group").expect("基准下拉");
        let base_value = visual
            .debug_bounds("dropdown-value:diff-base")
            .expect("基准下拉文本");
        let base_trigger = visual
            .debug_bounds("dropdown-trigger:diff-base")
            .expect("基准下拉触发器");
        let filter = visual.debug_bounds("diff-filter").expect("路径筛选槽");
        // 窄栏回归：「未提交改动」必须完整单行显示，不得被省略号截断。
        // 5 个 14px 汉字需要 70px；触发器内容盒扣除边框 2、水平内边距（紧凑 16 / 宽栏 24）、
        // 图文间距（紧凑 6 / 宽栏 8）与 14px 箭头后必须仍 ≥ 70px（旧紧凑布局仅 44px）。
        let expected_base = if width < 420.0 { 110.0 } else { 148.0 };
        assert!(
            (base.size.width.as_f32() - expected_base).abs() <= 0.5,
            "{width}px 下基准下拉预留宽度异常：{}",
            base.size.width.as_f32()
        );
        let chrome_px = if width < 420.0 {
            2.0 + 16.0 + 6.0 + 14.0
        } else {
            2.0 + 24.0 + 8.0 + 14.0
        };
        let text_capacity = base_trigger.size.width.as_f32() - chrome_px;
        assert!(
            text_capacity >= 5.0 * 14.0,
            "{width}px 下基准文本可用宽度 {text_capacity}px 不足以完整显示「未提交改动」（需 70px）"
        );
        assert!(
            base_value.size.width > px(0.0) && base_value.right() <= base.right(),
            "{width}px 基准文本节点异常：value={base_value:?} base={base:?}"
        );
        assert!(
            base.left() >= inputs.left() - px(0.5) && base.right() <= inputs.right() + px(0.5),
            "{width}px 基准下拉必须完整落在左侧槽内：base={base:?} inputs={inputs:?}"
        );
        assert!(
            filter.size.width >= px(20.0),
            "{width}px 路径筛选槽不得被挤没：{filter:?}"
        );
        assert_eq!(commit.size.height, px(32.0));
        assert!(commit.right() <= px(width) && review.right() <= px(width));
        assert!(tabs.right() <= review.left());
        assert!(
            inputs.right() <= mode.left()
                && mode.right() <= refresh.left()
                && refresh.right() <= commit.left()
        );
        for button in [mode, refresh, commit] {
            assert!(button.top() >= toolbar.top() && button.bottom() <= toolbar.bottom());
            assert!((button.center().y - commit.center().y).abs() <= px(1.0));
        }
        if width == 380.0 {
            // 默认 380px 右栏：筛选框占剩余弹性宽度且可点击聚焦、输入过滤词。
            assert!(
                filter.size.width >= px(88.0),
                "380px 筛选槽至少容纳 6 个汉字宽度：{filter:?}"
            );
            visual.simulate_click(filter.center(), gpui::Modifiers::none());
            visual.run_until_parked();
            visual.simulate_input("rs");
            visual.run_until_parked();
        }
    }
}

/// 页签循环切换回绕。
#[test]
fn tab_cycling_wraps() {
    assert_eq!(RightPanelTab::Diff.cycle(1), RightPanelTab::Artifact);
    assert_eq!(RightPanelTab::Artifact.cycle(1), RightPanelTab::Files);
    assert_eq!(RightPanelTab::Terminal.cycle(1), RightPanelTab::Diff);
    assert_eq!(RightPanelTab::Diff.cycle(-1), RightPanelTab::Terminal);

    let mut state = RightPanelState::placeholder();
    assert_eq!(state.active, RightPanelTab::Diff);
    state.cycle_tab(1);
    assert_eq!(state.active, RightPanelTab::Artifact);
    state.cycle_tab(1);
    assert_eq!(state.active, RightPanelTab::Files);
    state.activate(RightPanelTab::Terminal);
    assert_eq!(state.active, RightPanelTab::Terminal);
}

/// 视图形态：`< 480px` 强制单栏。
#[test]
fn split_forces_unified_below_480() {
    assert_eq!(DiffViewMode::Split.effective(479.0), DiffViewMode::Unified);
    assert_eq!(DiffViewMode::Split.effective(480.0), DiffViewMode::Split);
    assert_eq!(
        DiffViewMode::Unified.effective(1200.0),
        DiffViewMode::Unified
    );
    assert_eq!(DiffViewMode::Split.toggled(), DiffViewMode::Unified);
    assert_eq!(SPLIT_MIN_WIDTH_PX, 480.0);

    let diff = DiffState {
        mode: DiffViewMode::Split,
        ..DiffState::default()
    };
    assert_eq!(diff.effective_mode(380.0), DiffViewMode::Unified);
    assert_eq!(diff.effective_mode(620.0), DiffViewMode::Split);
}

/// 基准切换文案与默认值。
#[test]
fn diff_base_labels() {
    assert_eq!(DiffBase::default(), DiffBase::Uncommitted);
    assert_eq!(DiffBase::Uncommitted.label(), "未提交改动");
    assert_eq!(
        DiffBase::BaseRef("origin/main".to_string()).label(),
        "对比 origin/main"
    );
    assert_eq!(
        DiffBase::Checkpoint("#04".to_string()).label(),
        "对比检查点 #04"
    );
}

/// 三种空/错态各自给出独立文案，错误态标记为绯红。
#[test]
fn empty_and_error_states_are_distinct() {
    let mut diff = DiffState {
        load: DiffLoadState::Loading,
        ..DiffState::default()
    };
    let loading = diff.empty_state().expect("加载中应有空态");
    assert!(!loading.is_error);

    diff.fail("索引不存在");
    let failed = diff.empty_state().expect("失败应有错误态");
    assert!(failed.is_error);
    assert_eq!(failed.description, "索引不存在");
    assert!(diff.parsed.is_empty());

    diff.load = DiffLoadState::Ready;
    let empty = diff.empty_state().expect("无变更应有空态");
    assert_eq!(empty.title, "暂无变更");
    assert!(!empty.is_error);

    diff.set_files(vec![DiffFile::new(
        change(GitPathChangeKind::Modified, "src/lib.rs"),
        3,
        1,
    )]);
    assert!(diff.empty_state().is_none(), "有文件时不应再渲染空态");
}

/// 行号槽与极端上限截断在右栏模型上端到端生效。
#[test]
fn patch_is_truncated_at_extreme_line_cap() {
    let mut state = RightPanelState::placeholder();
    state.diff.set_files(vec![DiffFile::new(
        change(GitPathChangeKind::Modified, "crates/soxu-core/src/lib.rs"),
        5,
        2,
    )]);
    let body = (0..MAX_DIFF_LINES + 30)
        .map(|index| format!("+line {index}"))
        .collect::<Vec<_>>()
        .join("\n");
    state.diff.set_patch(&body);

    assert_eq!(state.diff.parsed.lines.len(), MAX_DIFF_LINES);
    assert!(state.diff.parsed.truncated);
    assert_eq!(
        state.diff.parsed.truncation_notice().as_deref(),
        Some("差异过长，仅显示前 50000 行")
    );
    // 首行新侧行号从 1 起，右对齐定宽。
    let first = state.diff.parsed.lines.first().expect("应有首行");
    assert_eq!(first.new_line, Some(1));
    assert_eq!(first.new_gutter(), "   1");
    assert_eq!(first.old_gutter(), "    ");
}

/// 选中与过滤：越界忽略，过滤大小写不敏感。
#[test]
fn selection_and_filtering() {
    let mut diff = DiffState::default();
    diff.set_files(vec![
        DiffFile::new(
            change(GitPathChangeKind::Modified, "crates/soxu-core/src/lib.rs"),
            5,
            2,
        ),
        DiffFile::new(
            change(GitPathChangeKind::Added, "docs/ops/PROGRESS.md"),
            4,
            0,
        ),
    ]);
    assert_eq!(diff.selected, Some(0));
    diff.select(1);
    assert_eq!(
        diff.selected_file().map(DiffFile::path),
        Some("docs/ops/PROGRESS.md")
    );
    diff.select(9);
    assert_eq!(diff.selected, Some(1), "越界选择应被忽略");

    diff.filter = "SOXU-CORE".to_string();
    assert_eq!(diff.filtered_files().len(), 1);
    diff.filter = String::new();
    assert_eq!(diff.filtered_files().len(), 2);

    // 行统计徽标沿用 `+28 -4` 契约。
    assert_eq!(diff.files[0].stat_label(), "+5 -2");
}

/// 提交入口只打开模态：产生一次 `ModalKind::Commit` 请求并在模态宿主中锁定焦点。
#[test]
fn commit_entry_only_opens_modal() {
    let mut state = RightPanelState::placeholder();
    assert!(!state.commit_requested());

    let kind = state.request_commit().expect("首次点击应打开模态");
    assert_eq!(kind, ModalKind::Commit);
    assert!(state.commit_requested(), "请求保持挂起直到被消费");
    assert!(
        state.request_commit().is_none(),
        "已有挂起请求时不得重复弹窗"
    );

    // 模态宿主：打开后模态锁定生效，下层无法夺焦。
    let mut host = ModalHost::new();
    let mut stack = FocusStack::new();
    stack.push(FocusLayer::ReviewDiff);
    assert_eq!(stack.push(FocusLayer::ModalDialog), FocusDecision::Allowed);
    assert_eq!(
        stack.push(FocusLayer::ComposerInput),
        FocusDecision::RejectedModalLock
    );

    assert!(host.open_modal(kind));
    assert_eq!(host.kind(), Some(ModalKind::Commit));
    assert!(state.consume_commit_request());
    assert!(!state.commit_requested());
}

/// 文件树过滤是纯 UI 状态：命中文件的祖先目录保留，未命中项隐藏。
#[test]
fn files_tree_filtering_keeps_ancestors() {
    let mut state = RightPanelState::placeholder();
    assert!(state.files.is_empty());
    state.files = FileTree::from_paths(["src/main.rs", "docs/a.md"]);
    state.file_filter = "MAIN".to_string();
    assert_eq!(state.visible_file_paths(), vec!["src/main.rs"]);
    let rows = state.file_rows();
    assert_eq!(rows.len(), 2, "src/ 目录行 + 命中文件行");
    assert_eq!(rows[0].path, "src/");
    assert!(rows[0].is_dir());

    state.file_filter = "zzz".to_string();
    assert!(state.visible_file_paths().is_empty());
    assert!(state.file_rows().is_empty());
    assert!(state.files.notice().is_none(), "完整清单不应报截断");
}

/// 目录行点击 → 展开；文件行点击 → 交给 Diff；过滤后行集仍可导航。
#[test]
fn file_rows_toggle_directories_and_open_files() {
    let mut state = RightPanelState::placeholder();
    state.files = FileTree::from_paths(["src/a.rs", "docs/b.md", "src/c.rs"]);
    state.activate(RightPanelTab::Files);

    let rows = state.file_rows();
    assert_eq!(rows.len(), 2, "根层只有 docs/ 与 src/ 两个目录行");
    assert!(rows.iter().all(|row| row.is_dir()));

    let src_index = rows
        .iter()
        .position(|row| row.path == "src/")
        .expect("应有 src/ 目录行");
    assert_eq!(
        state.activate_file_row(src_index),
        FileRowAction::ToggleDirectory {
            prefix: "src/".to_owned(),
            expanded: true,
            needs_load: false,
        },
        "完整清单里的目录展开不需要补取"
    );

    let rows = state.file_rows();
    assert_eq!(rows.len(), 4, "docs/ + src/ + src/a.rs + src/c.rs");
    let file_index = rows
        .iter()
        .position(|row| row.path == "src/a.rs")
        .expect("展开后应能看到 src/a.rs");
    assert_eq!(
        state.activate_file_row(file_index),
        FileRowAction::OpenFile {
            path: "src/a.rs".to_owned()
        }
    );

    state.file_filter = "c.rs".to_owned();
    assert_eq!(state.visible_file_paths(), vec!["src/c.rs"]);
    assert_eq!(state.file_rows().len(), 2, "src/ 祖先目录 + 命中文件");
}

fn diff_file(path: &str) -> DiffFile {
    DiffFile::new(change(GitPathChangeKind::Modified, path), 2, 1)
}

/// 选择夹紧在两端且只落在过滤命中的文件上（不回绕、不跳到被隐藏项）。
#[test]
fn selection_clamps_inside_filtered_subset() {
    let mut diff = DiffState::default();
    diff.set_files(vec![
        diff_file("src/a.rs"),
        diff_file("docs/b.md"),
        diff_file("src/c.rs"),
    ]);
    diff.filter = "src/".to_owned();
    assert_eq!(diff.filtered_position(), Some(0));

    diff.select_step(1);
    assert_eq!(diff.selected, Some(2), "必须跳过被过滤掉的文件");
    assert_eq!(diff.filtered_position(), Some(1));
    diff.select_step(1);
    assert_eq!(diff.selected, Some(2), "末项夹紧不回绕");
    diff.select_step(-9);
    assert_eq!(diff.selected, Some(0));
    diff.select_boundary(true);
    assert_eq!(diff.selected, Some(2));

    // 过滤词排除全部文件时，选择与解析结果一起清空。
    diff.filter = "zzz".to_owned();
    diff.select_step(1);
    assert_eq!(diff.selected, None);
    assert!(diff.parsed.is_empty());
}

/// 进入 `/` 过滤会清空上一次的过滤词（不可见的旧词不得继续生效）。
#[test]
fn begin_filter_resets_previous_word() {
    let mut state = RightPanelState::placeholder();
    state.diff.filter = "old".to_owned();

    assert_eq!(state.begin_filter(), Some(FilterFocus::Diff));
    assert!(state.diff.filter.is_empty());
    assert_eq!(state.filter_focus, Some(FilterFocus::Diff));

    state.set_filter("new");
    assert_eq!(state.diff.filter, "new");

    assert_eq!(state.end_filter(), Some(FilterFocus::Diff));
    assert_eq!(state.filter_focus, None);
    assert!(state.diff.filter.is_empty());
    assert_eq!(state.end_filter(), None, "重复退出不得产生第二个目标");
}

/// `Scripts` / `Terminal` 没有路径过滤：`/` 不得凭空进入输入态。
#[test]
fn non_list_tabs_have_no_filter_target() {
    let mut state = RightPanelState::placeholder();
    state.activate(RightPanelTab::Scripts);
    assert_eq!(state.begin_filter(), Some(FilterFocus::Scripts));
    state.activate(RightPanelTab::Terminal);
    assert_eq!(state.begin_filter(), None);
    assert_eq!(state.filter_focus, None);
    assert_eq!(state.filter_target(), None);
}

/// Files 页签选择随过滤词重建，不会越界。
#[test]
fn files_selection_never_escapes_visible_rows() {
    let mut state = RightPanelState::placeholder();
    state.files = FileTree::from_paths(["src/a.rs", "docs/b.md", "src/c.rs"]);
    state.activate(RightPanelTab::Files);
    // 根层两行（docs/ 与 src/ 目录），选择夹紧在两行之间。
    assert_eq!(state.file_rows().len(), 2);
    state.move_selection(1);
    assert_eq!(state.file_selected, Some(1));
    state.move_selection(99);
    assert_eq!(state.file_selected, Some(1), "末项夹紧");

    state.set_filter("src/");
    assert_eq!(state.file_selected, None, "换过滤词后旧下标失效");
    let rows = state.file_rows();
    assert_eq!(
        rows.len(),
        3,
        "过滤态自动展开命中文件的祖先目录：src/ + src/a.rs + src/c.rs"
    );
    state.move_selection(0);
    assert_eq!(state.file_selected, Some(0));
    state.selection_boundary(true);
    assert_eq!(state.file_selected, Some(rows.len() - 1));
}

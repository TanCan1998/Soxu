//! Wave E1（#359）新增能力回归：产物页签、全宽审阅、检查点基准与行级批注。

use crate::right_panel::diff::model::{CheckpointListState, DiffState};
use crate::right_panel::diff::parse::{DiffSide, PatchState};
use crate::right_panel::{
    AnnotationKey, AnnotationTarget, DiffBase, RightPanelState, RightPanelTab,
};
use soxu_protocol::CheckpointState;

const PATCH: &str =
    "@@ -10,3 +10,4 @@ fn main() {\n let a = 1;\n-let b = 2;\n+let b = 3;\n+let c = 4;\n }";

fn candidate(id: &str, turn: u32, files: u32) -> crate::right_panel::CheckpointCandidate {
    crate::right_panel::CheckpointCandidate {
        id: id.to_owned(),
        turn_index: turn,
        changed_files: files,
        state: CheckpointState::Complete,
    }
}

fn parsed_state() -> DiffState {
    let mut diff = DiffState::default();
    diff.set_files(vec![crate::right_panel::DiffFile::new(
        soxu_protocol::GitPathChange {
            kind: soxu_protocol::GitPathChangeKind::Modified,
            path: "crates/soxu-ui/src/lib.rs".to_owned(),
            previous_path: None,
        },
        4,
        2,
    )]);
    diff.set_patch(PATCH);
    diff
}

fn target(diff: &DiffState, line_index: usize, side: DiffSide) -> Option<AnnotationTarget> {
    let line = diff.parsed.lines.get(line_index)?;
    let key = AnnotationKey::for_line(diff.selected_path()?, &diff.base, line, side)?;
    Some(AnnotationTarget { line_index, key })
}

fn open_draft(diff: &mut DiffState, line_index: usize, side: DiffSide) {
    let target = target(diff, line_index, side).expect("可批注的补丁行");
    diff.toggle_annotation_target(target);
}

fn scope() -> (String, String) {
    ("w1".to_owned(), "s1".to_owned())
}

/// 五页签顺序中 `Artifact` 的序号与过滤目标（§8.3）。
#[test]
fn artifact_tab_has_no_filter_and_sits_second() {
    let mut state = RightPanelState::placeholder();
    state.activate(RightPanelTab::Artifact);
    assert_eq!(state.active.index(), 1);
    assert_eq!(state.filter_target(), None);
    assert_eq!(state.begin_filter(), None);
}

/// 产物页签：空态 → 回填 → 选择/步进/首末项/复制正文。
#[test]
fn artifact_selection_and_body() {
    let mut state = RightPanelState::placeholder();
    assert!(state.artifact.entries.is_empty());
    assert!(state.artifact.selected_entry().is_none());

    state.artifact.set_entries(vec![
        crate::right_panel::ArtifactEntry {
            id: "a1".to_owned(),
            title: "计划 A".to_owned(),
            kind: crate::right_panel::artifact::ArtifactKind::Plan,
            body: "# 计划 A".to_owned(),
            review: crate::right_panel::ArtifactReviewState::Pending,
        },
        crate::right_panel::ArtifactEntry {
            id: "a2".to_owned(),
            title: "审阅 B".to_owned(),
            kind: crate::right_panel::artifact::ArtifactKind::Review,
            body: "## 审阅 B".to_owned(),
            review: crate::right_panel::ArtifactReviewState::Approved,
        },
    ]);
    assert_eq!(state.artifact.selected, Some(0));
    assert_eq!(state.artifact.selected_body(), Some("# 计划 A"));

    state.artifact.select_step(1);
    assert_eq!(state.artifact.selected, Some(1));
    state.artifact.select_step(9);
    assert_eq!(state.artifact.selected, Some(1), "末项夹紧不回绕");
    state.artifact.select_boundary(false);
    assert_eq!(state.artifact.selected, Some(0));
    state.artifact.select_boundary(true);
    assert_eq!(state.artifact.selected, Some(1));

    // 切换权威工作区：产物与选中一起失效（不展示上一个会话的报告）。
    assert!(state.rebind_workspace(Some("w1")));
    assert!(state.artifact.entries.is_empty());
    assert!(state.artifact.selected.is_none());
}

/// 全宽审阅模式是纯呈现状态：翻转不影响页签数据与提交请求。
#[test]
fn review_full_width_toggles_without_touching_data() {
    let mut state = RightPanelState::placeholder();
    assert!(!state.review_full_width);
    assert!(state.toggle_review_full_width());
    assert!(state.review_full_width);
    assert!(!state.commit_requested());
    assert!(!state.toggle_review_full_width());
    state.set_review_full_width(true);
    assert!(state.review_full_width);
}

/// 检查点清单：令牌匹配才回填，陈旧响应与陈旧失败都丢弃。
#[test]
fn checkpoint_list_rejects_stale_responses() {
    let mut diff = DiffState::default();
    diff.begin_checkpoints(Some("req-2".to_owned()), Some(&scope()));
    assert_eq!(diff.checkpoint_load, CheckpointListState::Loading);

    assert!(
        !diff.apply_checkpoints("req-1", &scope(), vec![candidate("c1", 1, 2)]),
        "旧请求不得覆盖新清单"
    );
    assert!(diff.checkpoints.is_empty());

    assert!(diff.apply_checkpoints("req-2", &scope(), vec![candidate("c1", 1, 2)]));
    assert_eq!(diff.checkpoint_load, CheckpointListState::Ready);
    assert_eq!(diff.checkpoints.len(), 1);

    diff.begin_checkpoints(Some("req-3".to_owned()), Some(&scope()));
    assert!(!diff.fail_checkpoints(
        Some("req-2"),
        Some(&scope()),
        CheckpointListState::Failed {
            summary: "过期失败".to_owned(),
            remediation: String::new(),
        }
    ));
    assert_eq!(diff.checkpoint_load, CheckpointListState::Loading);
}

/// 基准候选包含检查点，且选中检查点后补丁与对比概览一起重置。
#[test]
fn base_candidates_include_checkpoints_and_reset_patch() {
    let mut diff = parsed_state();
    diff.begin_checkpoints(Some("req-1".to_owned()), Some(&scope()));
    assert!(diff.apply_checkpoints(
        "req-1",
        &scope(),
        vec![candidate("c1", 1, 2), candidate("c2", 4, 86)]
    ));
    let candidates = diff.base_candidates();
    assert!(candidates.contains(&DiffBase::Checkpoint("c2".to_owned())));
    assert_eq!(candidates.len(), 4, "未提交 + origin/main + 两个检查点");

    let labels = diff.base_candidate_labels();
    assert!(labels.iter().any(|label| label.contains("#4")));

    diff.compare.files = 3;
    diff.begin_checkpoints(None, Some(&scope()));
    diff.select_base(DiffBase::Checkpoint("c2".to_owned()));
    assert_eq!(diff.base, DiffBase::Checkpoint("c2".to_owned()));
    assert_eq!(diff.patch, PatchState::Idle);
    assert!(diff.parsed.is_empty());
    assert_eq!(diff.compare.files, 0, "换基准后旧的对比概览必须失效");
    assert!(!diff.base_menu_open);
}

#[test]
fn checkpoint_list_resets_when_session_or_workspace_changes() {
    let first = ("w1".to_owned(), "s1".to_owned());
    let second = ("w1".to_owned(), "s2".to_owned());
    let other = ("w2".to_owned(), "s1".to_owned());
    let mut diff = DiffState::default();
    diff.begin_checkpoints(Some("req-1".to_owned()), Some(&first));
    assert!(diff.apply_checkpoints("req-1", &first, vec![candidate("c1", 1, 2)]));
    assert_eq!(diff.checkpoints.len(), 1);

    // 同工作区切会话：迟到清单不得回填，新作用域旧清单已失效。
    diff.begin_checkpoints(Some("req-2".to_owned()), Some(&second));
    assert!(diff.checkpoints.is_empty(), "换会话后旧清单必须失效");
    assert!(!diff.apply_checkpoints("req-1", &first, vec![candidate("c9", 9, 9)]));

    // 跨工作区：作用域不再匹配即拒绝。
    diff.begin_checkpoints(Some("req-3".to_owned()), Some(&other));
    assert!(!diff.fail_checkpoints(
        Some("req-2"),
        Some(&second),
        CheckpointListState::Failed {
            summary: "旧会话失败".to_owned(),
            remediation: String::new(),
        }
    ));
    assert_eq!(diff.checkpoint_load, CheckpointListState::Loading);
}

#[test]
fn compare_drops_late_response_after_newer_request() {
    let mut diff = DiffState {
        compare_request: Some(("c4".to_owned(), "c1".to_owned())),
        ..DiffState::default()
    };
    diff.compare.token = Some("req-1".to_owned());
    diff.compare.loading = true;

    // 换端点对重发：新的 request_id 与端点一起接管。
    diff.compare_request = Some(("c3".to_owned(), "c2".to_owned()));
    diff.compare.token = Some("req-2".to_owned());
    assert!(
        !diff.compare_response_is_current("req-1", "c4", "c1"),
        "第一次请求的迟到成功必须丢弃"
    );
    assert!(
        !diff.compare_response_is_current("req-2", "c4", "c1"),
        "端点对也不得跨用"
    );
    assert!(diff.compare_response_is_current("req-2", "c3", "c2"));

    diff.apply_compare(3, 5, 1, false);
    assert_eq!(
        diff.compare.endpoints,
        Some(("c3".to_owned(), "c2".to_owned()))
    );
    // 断线重试：同一端点对重新发请求后旧失败不得覆盖新态。
    diff.compare.token = Some("req-3".to_owned());
    assert!(!diff.compare_response_is_current("req-2", "c3", "c2"));
}

/// 检查点对比概览：覆盖不完整也如实展示，失败只落摘要。
#[test]
fn checkpoint_compare_summary_is_honest() {
    let mut diff = DiffState::default();
    diff.apply_compare(86, 120, 32, true);
    assert!(diff.compare.has_summary());
    assert!(diff.compare.incomplete);
    assert_eq!(diff.compare.files, 86);

    diff.fail_compare("对比不可用");
    assert!(!diff.compare.has_summary());
    assert_eq!(diff.compare.error.as_deref(), Some("对比不可用"));
}

/// 行级批注：空正文不产生批注，同一行重复附着只保留最新一条。
#[test]
fn annotations_attach_and_replace_per_line() {
    let mut diff = parsed_state();
    open_draft(&mut diff, 3, DiffSide::New);
    let target = diff.annotation_target.clone().expect("应打开输入条");
    assert_eq!(target.key.line, 11, "新增行取新侧行号");

    assert!(diff.commit_annotation("   ").is_none(), "空白不产生批注");
    assert!(diff.annotation_target.is_none(), "空提交只收起输入条");

    open_draft(&mut diff, 3, DiffSide::New);
    let first = diff
        .commit_annotation("这条改动需要补测试")
        .expect("附着成功");
    assert_eq!(first.key.anchor(), "crates/soxu-ui/src/lib.rs:11 (新)");
    assert_eq!(diff.annotations.len(), 1);

    open_draft(&mut diff, 3, DiffSide::New);
    diff.commit_annotation("改成更明确的断言")
        .expect("重复附着");
    assert_eq!(diff.annotations.len(), 1, "同一行只保留最新批注");
    assert_eq!(diff.annotations[0].text, "改成更明确的断言");

    // 删除行取旧侧行号。
    open_draft(&mut diff, 2, DiffSide::Old);
    assert_eq!(
        diff.annotation_target.as_ref().map(|t| t.key.line),
        Some(11)
    );
    diff.cancel_annotation();
    assert!(diff.annotation_target.is_none());

    assert!(diff.remove_annotation(&first.key));
    assert!(diff.annotations.is_empty());
    assert!(
        !diff.remove_annotation(&first.key),
        "重复删除是幂等的 false"
    );
}

#[test]
fn annotations_isolate_same_number_by_side_file_and_base() {
    let mut diff = parsed_state();
    open_draft(&mut diff, 2, DiffSide::Old);
    let old = diff.commit_annotation("旧行").expect("保存旧侧");
    open_draft(&mut diff, 3, DiffSide::New);
    let new = diff.commit_annotation("新行").expect("保存新侧");
    assert_eq!(old.key.line, new.key.line);

    let mut other_file = diff.files[0].clone();
    other_file.change.path = "other.rs".to_owned();
    diff.files.push(other_file);
    diff.select(1);
    diff.set_patch(PATCH);
    open_draft(&mut diff, 3, DiffSide::New);
    let other = diff.commit_annotation("另一文件").expect("保存另一文件");

    open_draft(&mut diff, 3, DiffSide::New);
    diff.select_base(DiffBase::default_base_ref());
    assert!(diff.annotation_target.is_none());
    diff.set_patch(PATCH);
    open_draft(&mut diff, 3, DiffSide::New);
    let other_base = diff.commit_annotation("另一基准").expect("保存另一基准");
    assert!(diff.remove_annotation(&new.key));
    assert_eq!(diff.annotations, vec![old, other, other_base]);
}

#[test]
fn patch_refresh_discards_annotation_draft() {
    let mut diff = parsed_state();
    open_draft(&mut diff, 3, DiffSide::New);
    diff.set_patch(PATCH);
    assert!(diff.commit_annotation("之前的草稿").is_none());
}

/// 区段头与越界行不能打开批注输入条。
#[test]
fn annotation_target_ignores_hunk_and_out_of_range() {
    let mut diff = parsed_state();
    assert!(
        target(&diff, 0, DiffSide::New).is_none(),
        "区段头不是可批注行"
    );
    let mut stale = target(&diff, 3, DiffSide::New).expect("有效行");
    stale.line_index = 9_999;
    diff.toggle_annotation_target(stale);
    assert!(diff.annotation_target.is_none());
}

/// 双栏配对与单栏收敛共同决定补丁区行数（虚拟化行数契约）。
#[test]
fn split_rows_cover_every_line_once() {
    let mut diff = parsed_state();
    let rows = crate::right_panel::diff::split_rows(&diff.parsed.lines);
    let mut seen = 0;
    for row in &rows {
        seen += match row {
            crate::right_panel::diff::SplitRow::Span(_) => 1,
            crate::right_panel::diff::SplitRow::Pair { left, right } => {
                usize::from(left.is_some()) + usize::from(right.is_some())
            }
        };
    }
    // 跨栏区段头只占一行。
    let hunk_rows = rows.iter().filter(|row| row.is_span()).count();
    let contexts = diff
        .parsed
        .lines
        .iter()
        .filter(|line| line.kind == crate::right_panel::diff::DiffLineKind::Context)
        .count();
    assert_eq!(hunk_rows, 1);
    assert!(contexts * 2 <= seen, "上下文行左右各占一次");
    assert_eq!(
        diff.effective_mode(400.0),
        crate::right_panel::DiffViewMode::Unified
    );
    diff.mode = crate::right_panel::DiffViewMode::Split;
    assert_eq!(
        diff.effective_mode(400.0),
        crate::right_panel::DiffViewMode::Unified
    );
    assert_eq!(
        diff.effective_mode(720.0),
        crate::right_panel::DiffViewMode::Split
    );
}

use super::*;

/// 状态归位（#308）：右栏由 `WorkbenchState` 唯一持有，切换页签不清空无关状态。
#[test]
fn right_panel_state_survives_tab_and_base_switches() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state
        .right_panel
        .diff
        .set_files(vec![diff_file("src/lib.rs")]);
    state.right_panel.diff.filter = "lib".to_owned();
    let base = state.right_panel.diff.base.clone();

    state.dispatch(
        WorkbenchAction::ActivateRightPanelTab(RightPanelTab::Terminal),
        &context,
    );
    assert_eq!(state.right_panel.active, RightPanelTab::Terminal);
    assert_eq!(state.right_panel.diff.filter, "lib", "切页签不得清空过滤词");
    assert_eq!(state.right_panel.diff.base, base, "切页签不得重置基准");
    assert_eq!(state.right_panel.diff.selected, Some(0));
    assert_eq!(
        state.right_panel.diff.files.len(),
        1,
        "页签切换不得丢文件清单"
    );

    state.dispatch(WorkbenchAction::CycleDiffBase(1), &context);
    assert_eq!(state.right_panel.active, RightPanelTab::Terminal);
    assert_eq!(
        state.right_panel.diff.files.len(),
        1,
        "换基准只改变基准，不清空页签/选择"
    );
}

/// `Home` / `End` 跳首/末页签，`←/→` 循环。
#[test]
fn right_panel_tab_boundaries_and_cycle() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();

    state.dispatch(
        WorkbenchAction::RightPanelTabBoundary { last: true },
        &context,
    );
    assert_eq!(state.right_panel.active, RightPanelTab::Terminal);
    state.dispatch(
        WorkbenchAction::RightPanelTabBoundary { last: false },
        &context,
    );
    assert_eq!(state.right_panel.active, RightPanelTab::Diff);
    state.dispatch(WorkbenchAction::CycleRightPanelTab(-1), &context);
    assert_eq!(
        state.right_panel.active,
        RightPanelTab::Terminal,
        "反向循环回绕"
    );
}

/// Diff 基准在候选间循环（未提交 → `origin/main` → 未提交）。
#[test]
fn diff_base_cycles_and_wraps() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    assert_eq!(
        state.right_panel.diff.base,
        crate::right_panel::DiffBase::Uncommitted
    );

    state.dispatch(WorkbenchAction::CycleDiffBase(1), &context);
    assert_eq!(
        state.right_panel.diff.base,
        crate::right_panel::DiffBase::BaseRef("origin/main".to_owned())
    );
    state.dispatch(WorkbenchAction::CycleDiffBase(1), &context);
    assert_eq!(
        state.right_panel.diff.base,
        crate::right_panel::DiffBase::Uncommitted,
        "候选循环必须回绕"
    );
    state.dispatch(WorkbenchAction::CycleDiffBase(-1), &context);
    assert_eq!(
        state.right_panel.diff.base,
        crate::right_panel::DiffBase::BaseRef("origin/main".to_owned())
    );
}

/// `/` 聚焦过滤（清空旧词），`Esc` 清空并还焦右栏根。
#[test]
fn slash_filter_focuses_then_escape_restores_panel_focus() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state.right_panel.diff.filter = "旧词".to_owned();

    let effects = state.dispatch(WorkbenchAction::FocusDiffFilter, &context);
    assert_eq!(effects, vec![Effect::Focus(FocusTarget::DiffFilter)]);
    assert_eq!(state.right_panel.filter_focus, Some(FilterFocus::Diff));
    assert!(
        state.right_panel.diff.filter.is_empty(),
        "进入过滤必须清空不可见的旧词"
    );

    state.dispatch(WorkbenchAction::SetDiffFilter("lib".to_owned()), &context);
    assert_eq!(state.right_panel.diff.filter, "lib");

    let effects = state.dispatch(WorkbenchAction::EscapeDiffFilter, &context);
    assert_eq!(effects, vec![Effect::Focus(FocusTarget::RightPanelRoot)]);
    assert_eq!(state.right_panel.filter_focus, None);
    assert!(state.right_panel.diff.filter.is_empty());

    // 已经退出输入态再次 Esc：不重复产出还焦副作用。
    assert!(
        state
            .dispatch(WorkbenchAction::EscapeDiffFilter, &context)
            .is_empty()
    );
}

/// 选择只在过滤命中集合内移动，夹紧到两端不回绕。
#[test]
fn diff_selection_moves_inside_filtered_subset() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state.right_panel.diff.set_files(vec![
        diff_file("src/a.rs"),
        diff_file("docs/b.md"),
        diff_file("src/c.rs"),
    ]);
    assert_eq!(state.right_panel.diff.selected, Some(0));

    state.dispatch(WorkbenchAction::SetDiffFilter("src/".to_owned()), &context);
    state.dispatch(WorkbenchAction::MoveDiffSelection(1), &context);
    assert_eq!(
        state.right_panel.diff.selected,
        Some(2),
        "必须跳过被过滤掉的 docs/b.md"
    );
    state.dispatch(WorkbenchAction::MoveDiffSelection(1), &context);
    assert_eq!(state.right_panel.diff.selected, Some(2), "末项夹紧不回绕");
    state.dispatch(WorkbenchAction::MoveDiffSelection(-9), &context);
    assert_eq!(state.right_panel.diff.selected, Some(0));

    state.dispatch(
        WorkbenchAction::DiffSelectionBoundary { last: true },
        &context,
    );
    assert_eq!(state.right_panel.diff.selected, Some(2));
}

/// 联动（#308 第 7 步）：定位只切页签/选中/给焦点，不重建整栏、不清无关状态。
#[test]
fn reveal_diff_preserves_unrelated_panel_state() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state
        .right_panel
        .diff
        .set_files(vec![diff_file("docs/b.md"), diff_file("src/a.rs")]);
    state.right_panel.diff.filter = "src/".to_owned();
    state.right_panel.file_filter = "src/".to_owned();
    state.right_panel.files = crate::right_panel::FileTree::from_paths(["src/a.rs"]);
    state.right_panel.scripts.selected = Some(1);
    state.right_panel.terminal.activate("session-1");
    state.right_panel.terminal.clear("session-1");

    let effects = state.dispatch(
        WorkbenchAction::RevealDiff {
            path: Some("docs/b.md".to_owned()),
        },
        &context,
    );

    assert_eq!(state.right_panel.active, RightPanelTab::Diff);
    assert_eq!(
        state.right_panel.diff.selected_path(),
        Some("docs/b.md"),
        "必须按路径选中目标文件"
    );
    assert!(effects.contains(&Effect::Focus(FocusTarget::RightPanelRoot)));
    // 目标被 Diff 过滤词隐藏 → 只清这一个直接相关的过滤词，并给出提示。
    assert!(state.right_panel.diff.filter.is_empty());
    assert!(
        state
            .toasts
            .latest()
            .is_some_and(|toast| toast.title.contains("已清空过滤词")),
        "清过滤必须可见"
    );
    // 无关状态一个都不能丢。
    assert_eq!(
        state.right_panel.file_filter, "src/",
        "Files 过滤词必须保留"
    );
    assert_eq!(state.right_panel.files.total_entries(), 1);
    assert_eq!(state.right_panel.scripts.selected, Some(1));
    assert_eq!(state.right_panel.terminal.active_key(), Some("session-1"));
}

/// 同一文件已选中且补丁就绪时，联动不得重复发补丁请求。
#[test]
fn reveal_diff_does_not_repeat_settled_review() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    state
        .right_panel
        .diff
        .set_files(vec![diff_file("src/a.rs")]);
    state.right_panel.diff.selected = Some(0);
    state.right_panel.diff.patch = PatchState::Ready;

    let effects = state.dispatch(
        WorkbenchAction::RevealDiff {
            path: Some("src/a.rs".to_owned()),
        },
        &context,
    );
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::LoadDiffReview)),
        "补丁已就绪时不得重复请求：{effects:?}"
    );

    // 换了文件则必须重新请求。
    state
        .right_panel
        .diff
        .set_files(vec![diff_file("src/a.rs"), diff_file("src/b.rs")]);
    state.right_panel.diff.selected = Some(0);
    state.right_panel.diff.patch = PatchState::Ready;
    let effects = state.dispatch(
        WorkbenchAction::RevealDiff {
            path: Some("src/b.rs".to_owned()),
        },
        &context,
    );
    assert!(effects.contains(&Effect::LoadDiffReview));
}

/// 清单未到达时先记待定位路径，回填后自动选中。
#[test]
fn reveal_before_list_selects_after_apply() {
    let catalog = catalog();
    let context = ctx(0, &catalog);
    let mut state = WorkbenchState::new();
    assert_eq!(
        state.right_panel.diff.load,
        crate::right_panel::DiffLoadState::Idle
    );

    let effects = state.dispatch(
        WorkbenchAction::RevealDiff {
            path: Some("src/b.rs".to_owned()),
        },
        &context,
    );
    assert!(
        effects.contains(&Effect::LoadDiff),
        "Idle 时必须发起首屏请求"
    );
    assert_eq!(
        state.right_panel.diff.pending_reveal.as_deref(),
        Some("src/b.rs")
    );

    let token = crate::right_panel::DiffListToken {
        request_id: "desktop-rpc-9".to_owned(),
        base: crate::right_panel::DiffBase::Uncommitted,
    };
    state.right_panel.diff.begin_list(Some(token.clone()));
    assert!(state.right_panel.diff.apply_list(
        &token,
        vec![diff_file("src/a.rs"), diff_file("src/b.rs")],
        None
    ));
    assert_eq!(state.right_panel.diff.selected_path(), Some("src/b.rs"));
    assert!(
        state.right_panel.diff.pending_reveal.is_none(),
        "只消费一次"
    );
}

/// 检查点链接：切到对应基准并如实提示候选列表尚未接入。
#[test]
fn checkpoint_link_switches_base_and_notes_gap() {
    let catalog = catalog();
    let context = ctx(1_000, &catalog);
    let mut state = WorkbenchState::new();

    let effects = state.dispatch(
        WorkbenchAction::RevealCheckpointDiff {
            checkpoint_id: "#04".to_owned(),
        },
        &context,
    );
    assert_eq!(
        state.right_panel.diff.base,
        crate::right_panel::DiffBase::Checkpoint("#04".to_owned())
    );
    assert!(effects.contains(&Effect::LoadDiff));
    assert!(effects.contains(&Effect::Focus(FocusTarget::RightPanelRoot)));
    let toast = state.toasts.latest().expect("必须说明现状");
    assert!(toast.title.contains("检查点基准"));
    assert!(
        toast
            .detail
            .as_deref()
            .is_some_and(|text| text.contains("候选列表未加载")),
        "必须如实说明候选列表缺口"
    );
}

use super::*;

#[gpui::test]
fn settings_reuses_overlay_and_restores_trigger_focus(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    for (width, height) in [(1280.0, 720.0), (800.0, 600.0), (480.0, 560.0)] {
        let window = cx.open_window(gpui::size(px(width), px(height)), WorkbenchShell::new);
        let visual = gpui::VisualTestContext::from_window(*window, cx).into_mut();
        let (search, trigger) = window
            .update(cx, |shell, window, cx| {
                shell.dispatch_workbench(WorkbenchAction::OpenSettings, window, cx);
                (
                    shell.settings_field.read(cx).focus_handle(cx),
                    shell.focus_handles.settings.clone(),
                )
            })
            .expect("设置可打开");
        for _ in 0..3 {
            visual.run_until_parked();
            visual.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
        }
        visual.run_until_parked();
        visual.update(|window, _| assert!(search.is_focused(window)));
        use crate::settings::SettingsSection;
        let sections = [
            (
                SettingsSection::Appearance,
                "setting-row-label:主题模式",
                &[
                    ("setting-row-label:主题模式", "setting-row-control:主题模式"),
                    ("setting-row-label:界面语言", "setting-row-control:界面语言"),
                    ("setting-row-label:减弱动效", "setting-row-control:减弱动效"),
                ][..],
            ),
            (
                SettingsSection::Fonts,
                "setting-row-label:界面字体",
                &[(
                    "setting-row-label:代码字体跟随界面字体",
                    "setting-row-control:代码字体跟随界面字体",
                )][..],
            ),
            (
                SettingsSection::Agents,
                "setting-row-label:协同与原生直连检测",
                &[][..],
            ),
            (
                SettingsSection::Workspace,
                "setting-row-label:默认基准分支",
                &[][..],
            ),
            (
                SettingsSection::Security,
                "setting-row-label:默认权限档位",
                &[][..],
            ),
            (
                SettingsSection::Remote,
                "setting-row-label:局域网直连服务",
                &[][..],
            ),
            (
                SettingsSection::Shortcuts,
                "setting-row-label:分类快捷键对照表",
                &[(
                    "setting-row-label:分类快捷键对照表",
                    "setting-row-control:分类快捷键对照表",
                )][..],
            ),
        ];
        for (section, first, slots) in sections {
            window
                .update(cx, |shell, window, cx| {
                    shell.dispatch_workbench(
                        WorkbenchAction::SelectSettingsSection(section),
                        window,
                        cx,
                    );
                })
                .expect("设置分区可切换");
            visual.run_until_parked();
            let panel = visual
                .debug_bounds("settings-section")
                .expect("内容区已布局");
            let first = visual
                .debug_bounds(first)
                .expect("该分区首行必须由 SettingRow 渲染");
            assert!(first.left() >= panel.left() && first.right() <= panel.right());
            for &(label, control) in slots {
                let label = visual.debug_bounds(label).expect(label);
                let control = visual.debug_bounds(control).expect(control);
                assert!(
                    label.right() <= control.left() && control.right() <= panel.right(),
                    "{width}×{height} · {section:?}"
                );
            }
        }
        assert!(visual.debug_bounds("setting-row-label:主题模式").is_none());

        visual.simulate_keystrokes("escape");
        visual.run_until_parked();
        assert!(visual.debug_bounds("settings-section").is_none());
        visual.update(|window, _| assert!(trigger.is_focused(window)));
    }
}

#[test]
fn session_pair_follows_the_selected_workspace() {
    let target = soxu_protocol::SessionTarget::Workspace {
        workspace_id: "workspace:a".to_owned(),
    };
    assert_eq!(
        session_workspace_pair(&target, "s1", None),
        Some(("workspace:a".to_owned(), "s1".to_owned())),
        "未选中时允许用会话推断"
    );
    assert_eq!(
        session_workspace_pair(&target, "s1", Some("workspace:a")),
        Some(("workspace:a".to_owned(), "s1".to_owned()))
    );
    assert_eq!(
        session_workspace_pair(&target, "s1", Some("workspace:b")),
        None,
        "选中别的工作区时不得用旧会话代答"
    );
}

/// 阻断 5：切换选中后，旧工作区的响应（含失败）必须被判为陈旧。
#[test]
fn stale_request_contexts_are_detected_by_workspace_authority() {
    let context = RequestContext::DirectoryListing {
        workspace_id: "workspace:a".to_owned(),
        prefix: String::new(),
    };
    assert!(!request_is_stale(&context, Some("workspace:a")));
    assert!(request_is_stale(&context, Some("workspace:b")));
    assert!(request_is_stale(&context, None), "无选中时旧响应也算陈旧");

    // 非工作区级上下文（如审批、终端写入）不参与该判定。
    let approval = RequestContext::ResolveApproval {
        approval_id: "a1".to_owned(),
        action: ApprovalResolutionKind::ApproveOnce,
        guidance_note: None,
    };
    assert!(!request_is_stale(&approval, None));
}

#[test]
fn panel_rendering_matches_plan() {
    let wide = LayoutPlan::for_breakpoint(Breakpoint::Wide);
    assert!(rendered(wide.sidebar));
    assert!(rendered(wide.inspector));

    let compact = LayoutPlan::for_breakpoint(Breakpoint::Compact);
    assert!(!rendered(compact.sidebar));
    assert!(!rendered(compact.inspector));

    let ultra = LayoutPlan::for_breakpoint(Breakpoint::UltraCompact);
    assert!(!rendered(ultra.sidebar));
    assert!(!rendered(ultra.inspector));
}

#[test]
fn vertical_stack_matches_viewport_for_all_evidence_sizes() {
    for (width, height) in [
        (1280.0, 720.0),
        (1120.0, 720.0),
        (800.0, 600.0),
        (800.0, 480.0),
    ] {
        let geometry = WorkbenchGeometry::for_logical_size(width, height);
        assert!(
            geometry.vertical_stack_matches_viewport(),
            "{width}x{height} 三段高度必须等于逻辑视口"
        );
        assert!(geometry.canvas_width > 0.0);
    }
    // 常量级联守卫改用运行时取值比较，避免 `assert!` 常量断言告警。
    let tabbar: f32 = sizing::TABBAR_HEIGHT_PX;
    let (default_sidebar, min_sidebar): (f32, f32) =
        (layout::SIDEBAR_DEFAULT_PX, layout::SIDEBAR_MIN_PX);
    assert!(tabbar <= 40.0);
    assert!(default_sidebar >= min_sidebar);
}

#[test]
fn approval_guard_rejects_redline_session_allow_and_empty_guidance() {
    assert_eq!(
        validate_approval_decision(ApprovalResolutionKind::AllowSession, true, true, None,)
            .map_err(|error| error.text()),
        Err("高危审批禁止会话级放行；请选择「允许一次」或「拒绝并指导修改」")
    );
    assert_eq!(
        validate_approval_decision(ApprovalResolutionKind::AllowSession, false, false, None,)
            .map_err(|error| error.text()),
        Err("高危审批禁止会话级放行；请选择「允许一次」或「拒绝并指导修改」")
    );
    assert_eq!(
        validate_approval_decision(
            ApprovalResolutionKind::RejectWithGuidance,
            false,
            true,
            Some("   "),
        )
        .map_err(|error| error.text()),
        Err("拒绝审批必须填写非空指导意见")
    );
}

#[test]
fn approval_guard_trims_guidance_and_allows_routine_session_scope() {
    assert_eq!(
        validate_approval_decision(
            ApprovalResolutionKind::RejectWithGuidance,
            false,
            true,
            Some("  改用只读命令  "),
        ),
        Ok(Some("改用只读命令".to_owned()))
    );
    assert_eq!(
        validate_approval_decision(ApprovalResolutionKind::AllowSession, false, true, None,),
        Ok(None)
    );
}

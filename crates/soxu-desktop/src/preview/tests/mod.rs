use super::build::build_snapshot;
use super::schema::FixtureFile;
use super::{PreviewTimeline, load_fixture, parse_preview_fixture_args};
use crate::timeline::model::{TimelineRowKind, TimelineRowTarget, ToolKind};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

mod targets;

#[test]
fn parses_fixture_argument_and_keeps_empty_default() {
    assert_eq!(
        parse_preview_fixture_args(Vec::<OsString>::new()).expect("空参数应保留默认启动"),
        None
    );
    assert_eq!(
        parse_preview_fixture_args(["--preview-fixture", "sample.json"])
            .expect("夹具参数应解析成功"),
        Some(PathBuf::from("sample.json"))
    );
    assert!(parse_preview_fixture_args(["--preview-fixture"]).is_err());
    assert!(parse_preview_fixture_args(["--other"]).is_err());
    assert!(
        parse_preview_fixture_args(["--preview-fixture", "a.json", "--preview-fixture", "b.json"])
            .is_err()
    );
}

#[test]
fn validates_fixture_rows_turns_and_pins() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/session-preview.json");
    let snapshot = load_fixture(&path).expect("仓库夹具应能加载");
    assert_eq!(snapshot.turns().len(), 8);
    assert_eq!(snapshot.retained_turns(), 8);
    assert!(
        snapshot
            .rows()
            .iter()
            .any(|row| row.kind == TimelineRowKind::ApprovalGate)
    );
    assert!(
        snapshot
            .rows()
            .iter()
            .all(|row| snapshot.target(row.id).is_none()),
        "既有旧夹具未提供类型化展示目标，应保持原有 generic_card 兜底行为"
    );
    assert!(snapshot.turns().iter().any(|turn| turn.needs_input));
    assert_eq!(snapshot.live_steps(), Some("正在检查渲染状态 · 2/3"));
}

#[test]
fn loads_typed_fonts_preview_fixture_with_tool_and_approval_targets() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/timeline-fonts-preview.json");
    let snapshot = load_fixture(&path).expect("类型化字体预览夹具应能加载");

    let tool_row = snapshot
        .rows()
        .iter()
        .find(|row| row.kind == TimelineRowKind::ToolCard)
        .expect("夹具应包含工具卡行");
    assert!(tool_row.expanded, "工具卡应默认展开以直接展示代码表面");
    let Some(TimelineRowTarget::Tool(tool)) = snapshot.target(tool_row.id) else {
        panic!("工具卡行必须构造真正的 ToolTarget");
    };
    assert_eq!(tool.kind, ToolKind::Terminal);
    assert!(
        tool.pseudo_lines
            .iter()
            .any(|line| line.contains("preview-demo")),
        "工具卡应携带脱敏伪命令行"
    );
    assert!(
        tool.preview_lines
            .iter()
            .any(|line| line.contains("surface=tool-preview")),
        "工具卡应携带脱敏输出预览"
    );

    let approval_row = snapshot
        .rows()
        .iter()
        .find(|row| row.kind == TimelineRowKind::ApprovalGate)
        .expect("夹具应包含审批卡行");
    assert!(approval_row.expanded, "审批卡应默认展开以直接展示命令块");
    let Some(TimelineRowTarget::Approval(approval)) = snapshot.target(approval_row.id) else {
        panic!("审批卡行必须构造真正的 ApprovalTarget");
    };
    assert_eq!(approval.approval_id, "preview-approval-01");
    assert!(approval.command.contains("preview-noop"));
    assert!(approval.audit.is_none(), "命令文本仅在未消解态渲染");
    assert!(!approval.high_risk, "离线预览审批固定为非高危");
    assert!(
        !approval.allow_session_permitted,
        "离线预览审批不得开启会话级放行"
    );
}

#[test]
fn rejects_mismatched_invalid_duplicate_and_unknown_preview_targets() {
    let build_err = |json: &str| {
        let fixture: FixtureFile = serde_json::from_str(json).expect("结构应能反序列化");
        build_snapshot(fixture).expect_err("非法目标配置必须被拒绝")
    };

    // 1. 行类型错配：tool 挂在 approval_gate；approval 挂在 tool_card。
    assert!(
        build_err(
            r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"approval_gate","title":"t","tool":{"pseudo_lines":["demo"]}}]}"#
        )
        .contains("tool_card")
    );
    assert!(
        build_err(
            r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"tool_card","title":"t","approval":{"approval_id":"a-1","command":"demo"}}]}"#
        )
        .contains("approval_gate")
    );
    // 2. 同一行同时指定 tool 与 approval。
    assert!(
        build_err(
            r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"tool_card","title":"t","tool":{"pseudo_lines":["demo"]},"approval":{"approval_id":"a-1","command":"demo"}}]}"#
        )
        .contains("both tool and approval")
    );
    // 3. 无效 approval_id / 重复 approval_id / 空命令 / 空工具代码文本。
    for bad_id in ["", "   ", "bad id", "a/b", "a:1"] {
        let json = format!(
            r#"{{"version":1,"turns":[{{"id":1,"index":0,"prompt_preview":"p","first_row":0}}],"rows":[{{"id":1,"kind":"approval_gate","title":"t","approval":{{"approval_id":"{bad_id}","command":"demo"}}}}]}}"#
        );
        assert!(build_err(&json).contains("invalid approval_id"));
    }
    assert!(
        build_err(
            r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"approval_gate","title":"t1","approval":{"approval_id":"dup-1","command":"demo-1"}},{"id":2,"kind":"approval_gate","title":"t2","approval":{"approval_id":"dup-1","command":"demo-2"}}]}"#
        )
        .contains("duplicate approval_id")
    );
    assert!(
        build_err(
            r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"approval_gate","title":"t","approval":{"approval_id":"ok-1","command":"   "}}]}"#
        )
        .contains("command must not be empty")
    );
    assert!(
        build_err(
            r#"{"version":1,"turns":[{"id":1,"index":0,"prompt_preview":"p","first_row":0}],"rows":[{"id":1,"kind":"tool_card","title":"t","tool":{"intent":"空"}}]}"#
        )
        .contains("non-empty pseudo_lines or preview_lines")
    );
    // 4. 未知字段与禁止注入字段（high_risk / allow_session_permitted / audit）。
    for json in [
        r#"{"version":1,"turns":[],"rows":[{"id":1,"kind":"tool_card","title":"t","tool":{"pseudo_lines":["demo"],"extra":true}}]}"#,
        r#"{"version":1,"turns":[],"rows":[{"id":1,"kind":"approval_gate","title":"t","approval":{"approval_id":"a-1","command":"demo","allow_session_permitted":true}}]}"#,
        r#"{"version":1,"turns":[],"rows":[{"id":1,"kind":"approval_gate","title":"t","approval":{"approval_id":"a-1","command":"demo","high_risk":true}}]}"#,
        r#"{"version":1,"turns":[],"rows":[{"id":1,"kind":"approval_gate","title":"t","approval":{"approval_id":"a-1","command":"demo","audit":"done"}}]}"#,
    ] {
        assert!(
            serde_json::from_str::<FixtureFile>(json).is_err(),
            "未知或禁注字段必须被 serde deny_unknown_fields 拒绝"
        );
    }
}

#[gpui::test]
fn typed_preview_fixture_renders_all_three_card_code_font_surfaces(cx: &mut gpui::TestAppContext) {
    use crate::timeline::view::{
        TimelineView, clear_card_code_families, rendered_card_code_family,
    };
    use gpui::{VisualTestContext, px, size};
    use soxu_ui::theme::typography::{self, TypographyConfig};

    let settle = |visual: &mut VisualTestContext| {
        for _ in 0..4 {
            visual.run_until_parked();
            visual.update(|window, cx| window.simulate_next_frame(cx));
        }
        visual.run_until_parked();
    };

    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/timeline-fonts-preview.json");
    let snapshot = load_fixture(&path).expect("类型化字体预览夹具应能加载");
    let tool_id = snapshot
        .rows()
        .iter()
        .find(|r| r.kind == TimelineRowKind::ToolCard)
        .expect("夹具含工具卡")
        .id;
    let approval_id = snapshot
        .rows()
        .iter()
        .find(|r| r.kind == TimelineRowKind::ApprovalGate)
        .expect("夹具含审批卡")
        .id;
    let surfaces = [
        (tool_id, "tool-pseudo"),
        (tool_id, "tool-preview"),
        (approval_id, "approval-command"),
    ];

    clear_card_code_families();
    cx.update(|app| {
        soxu_ui::init(app);
        app.set_reduce_motion(true);
        typography::set(
            TypographyConfig {
                ui_family: "IBM Plex Sans".into(),
                code_family: "Maple Mono".into(),
                code_follows_ui: false,
                ..Default::default()
            },
            app,
        );
        app.set_global(PreviewTimeline(snapshot));
    });
    let window = cx.open_window(size(px(1000.0), px(900.0)), |_, cx| TimelineView::new(cx));
    let entity = window.update(cx, |_, _, cx| cx.entity_id()).expect("窗口");
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let sink = std::rc::Rc::clone(&events);
    window
        .update(cx, |_, _, cx| {
            cx.subscribe_self(move |_, event: &crate::timeline::view::TimelineEvent, _| {
                sink.borrow_mut().push(event.clone());
            })
            .detach();
        })
        .expect("订阅");
    let visual = VisualTestContext::from_window(*window, cx).into_mut();
    settle(visual);

    // 离线预览审批卡的「本会话允许」处于禁用态：点击不得发出任何审批事件。
    let bounds = visual
        .debug_bounds("approval-session:preview-approval-01")
        .expect("审批卡应渲染「本会话允许」按钮");
    visual.simulate_click(bounds.center(), gpui::Modifiers::none());
    visual.run_until_parked();
    assert!(events.borrow().is_empty(), "「本会话允许」禁用不得发事件");

    for (row_id, surface) in surfaces {
        assert_eq!(
            rendered_card_code_family(entity, row_id, surface).as_deref(),
            Some("Maple Mono"),
            "夹具渲染必须经真实卡片路径命中 {surface}"
        );
    }

    // 切换「代码跟随界面」后，三处表面同步切换为界面字体族。
    clear_card_code_families();
    cx.update(|app| {
        typography::set(
            TypographyConfig {
                ui_family: "IBM Plex Sans".into(),
                code_family: "Maple Mono".into(),
                code_follows_ui: true,
                ..Default::default()
            },
            app,
        );
    });
    settle(visual);
    for (row_id, surface) in surfaces {
        assert_eq!(
            rendered_card_code_family(entity, row_id, surface).as_deref(),
            Some("IBM Plex Sans"),
            "切换跟随模式后 {surface} 应实时跟随界面字体族"
        );
    }
}

#[test]
fn reports_missing_and_malformed_fixture_files() {
    let missing = Path::new("missing-session-preview-fixture.json");
    assert!(
        load_fixture(missing)
            .expect_err("缺失文件应返回读取错误")
            .contains("无法读取")
    );

    let temp = std::env::temp_dir().join(format!(
        "soxu-preview-malformed-{}.json",
        std::process::id()
    ));
    fs::write(&temp, b"{not json").expect("临时畸形夹具应能写入");
    let error = load_fixture(&temp).expect_err("畸形 JSON 应返回解析错误");
    let _ = fs::remove_file(&temp);
    assert!(error.contains("不是有效的版本化 JSON"));
}

#[test]
fn six_hundred_turn_fixture_obeys_default_retention_and_pins() {
    let turns = (0..600)
        .map(|i| {
            format!(
                r#"{{"id":{id},"index":{i},"prompt_preview":"第 {i} 轮","first_row":{i},"needs_input":{a}}}"#,
                id = i + 1,
                a = i == 1
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let rows = (0..600)
        .map(|i| {
            format!(r#"{{"id":{i},"kind":"user_message","title":"第 {i} 轮","body_lines":1}}"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    let json = format!(
        r#"{{"version":1,"turns":[{turns}],"rows":[{rows}],"pins":{{"live_turn":1,"selected_turn":3}}}}"#
    );
    let fixture: FixtureFile = serde_json::from_str(&json).expect("600 轮夹具应符合 DTO");
    let snapshot = build_snapshot(fixture).expect("600 轮夹具应通过校验");

    assert!(snapshot.retained_turns() <= 500);
    assert!(snapshot.estimated_bytes() <= 8 * 1024 * 1024);
    assert!(snapshot.turns().iter().any(|turn| turn.id == 1));
    assert!(snapshot.turns().iter().any(|turn| turn.id == 2));
    assert!(snapshot.turns().iter().any(|turn| turn.id == 3));
    assert_eq!(
        snapshot.retention().dropped_turns + snapshot.retained_turns(),
        600
    );
}

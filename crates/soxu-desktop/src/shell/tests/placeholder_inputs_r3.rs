//! R3 P1-2 真实渲染回归：批注输入与调度表单 4 个单行输入的空态占位由独立占位层观察
//! 输入实体，首字/清空/换语即时反映，无需父视图订阅；输入实体、焦点与编辑态不丢失。

use super::*;
use crate::daemon::{ConnectionState, DaemonConnection};
use crate::i18n::{lookup_str, set_runtime_locale};
use crate::preview::PreviewTimeline;
use crate::right_panel::diff::DiffSide;
use crate::right_panel::{AnnotationKey, AnnotationTarget, DiffFile, DiffState, RightPanelTab};
use crate::timeline::model::TimelineSnapshot;
use crate::ui::input_refresh::{last_rendered_placeholder, last_rendered_placeholder_label};
use gpui::{Focusable, Modifiers, TestAppContext, VisualTestContext};
use soxu_protocol::{DaemonFeature, DaemonFeatureSet, GitPathChange, GitPathChangeKind};

const PATCH: &str =
    "@@ -10,3 +10,4 @@ fn main() {\n let a = 1;\n-let b = 2;\n+let b = 3;\n+let c = 4;\n }";

/// 全选快捷键随平台主修饰键切换（macOS `cmd-a`，其他平台 `ctrl-a`）。
const SELECT_ALL: &str = if cfg!(target_os = "macos") {
    "cmd-a"
} else {
    "ctrl-a"
};

fn draw(visual: &mut VisualTestContext) {
    for _ in 0..3 {
        visual.run_until_parked();
        visual.update(|window, cx| window.simulate_next_frame(cx));
    }
    visual.run_until_parked();
}

fn init(cx: &mut TestAppContext) {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
}

fn switch_locale(
    shell: &mut WorkbenchShell,
    window: &mut Window,
    cx: &mut Context<WorkbenchShell>,
    locale: &str,
) {
    shell.dispatch_workbench(WorkbenchAction::SetLocale(locale.to_owned()), window, cx);
    assert_eq!(shell.i18n.active_locale(), locale);
}

fn has_han(text: &str) -> bool {
    text.chars().any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}'))
}

fn has_common_simplified(text: &str) -> bool {
    const WORDS: &[&str] = &[
        "这", "们", "为", "与", "发", "时", "开", "关", "设", "语", "应", "确", "认", "选", "择",
        "项", "编", "辑", "删", "档", "数", "据", "网", "络", "连", "状", "态", "运", "进", "过",
        "还", "没", "无", "错", "误", "显", "异", "单", "双", "侧", "栏", "页", "签", "视", "图",
        "标", "题", "检", "测", "试", "执", "录", "动", "频", "镜", "缩", "贴", "复", "载", "启",
        "闭", "创", "规", "则", "务", "记", "历", "问", "请", "输", "处", "环", "诊", "断", "员",
        "权", "许", "绝", "钮", "键", "盘", "体", "验", "费", "额", "余", "锁", "库", "码", "译",
        "径", "夹", "层", "级", "导", "变", "并", "对", "帮", "线", "号", "账", "证", "凭", "户",
        "备", "称", "败", "钟", "质", "长", "宽", "边", "响", "该", "让", "给", "带", "师", "传",
        "统", "议", "讲", "话", "读", "写", "审", "阅", "书", "软", "属", "达", "远", "递", "邮",
        "隐", "随", "险", "难", "预", "览", "顾", "类", "计", "续", "暂", "丢", "弃", "识", "约",
        "离", "会", "从", "价", "优", "伤", "债", "倾", "偿", "储",
    ];
    WORDS.iter().any(|word| text.contains(word))
}

#[gpui::test]
fn annotation_placeholder_tracks_input_and_locale_switch(cx: &mut TestAppContext) {
    set_runtime_locale("zh-CN");
    init(cx);
    let handle = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    let field = handle
        .update(cx, |shell, _window, cx| {
            shell.state.inspector.visible = true;
            shell.state.right_panel.active = RightPanelTab::Diff;
            let mut diff = DiffState::default();
            diff.set_files(vec![DiffFile::new(
                GitPathChange {
                    kind: GitPathChangeKind::Modified,
                    path: "src/lib.rs".to_owned(),
                    previous_path: None,
                },
                4,
                2,
            )]);
            diff.set_patch(PATCH);
            let target = diff
                .parsed
                .lines
                .iter()
                .enumerate()
                .find_map(|(line_index, line)| {
                    let key = AnnotationKey::for_line(
                        diff.selected_path()?,
                        &diff.base,
                        line,
                        DiffSide::New,
                    )?;
                    Some(AnnotationTarget { line_index, key })
                })
                .expect("补丁存在可批注新行");
            diff.toggle_annotation_target(target);
            shell.state.right_panel.diff = diff;
            shell.publish_right_panel(cx);
            shell.sync_chrome(cx);
            shell.right_panel.read(cx).annotation_field()
        })
        .expect("挂载批注输入");
    draw(visual);
    assert!(
        visual.debug_bounds("diff-annotation-bar").is_some(),
        "批注输入条应可见"
    );
    let key = crate::i18n::right_panel_text::ANN_PLACEHOLDER.key();
    assert_eq!(key, "legacy.panel.ann_placeholder");
    let selector = "input-placeholder:legacy.panel.ann_placeholder";
    let field_id = field.entity_id();
    let zh = lookup_str("zh-CN", key).expect("中文批注占位");
    assert!(
        visual.debug_bounds(selector).is_some(),
        "空批注输入显示占位层"
    );
    assert_eq!(
        last_rendered_placeholder(field_id, key),
        Some(Some(zh.to_owned()))
    );
    assert_eq!(
        last_rendered_placeholder_label(field_id, key).as_deref(),
        Some(zh)
    );

    // 真实点击批注输入容器（占位层位于输入之上）仍可聚焦底层输入。
    let input_bounds = visual
        .debug_bounds("annotation-input")
        .expect("批注输入容器边界");
    visual.simulate_click(input_bounds.center(), Modifiers::none());
    visual.run_until_parked();
    assert!(
        handle
            .update(cx, |_, window, cx| field
                .read(cx)
                .focus_handle(cx)
                .is_focused(window))
            .expect("批注焦点可读"),
        "点击批注输入容器必须聚焦输入实体"
    );
    visual.simulate_input("改");
    visual.run_until_parked();
    assert_eq!(
        handle
            .update(cx, |_, _, cx| field.read(cx).text().to_owned())
            .expect("批注内容可读"),
        "改"
    );
    assert!(
        visual.debug_bounds(selector).is_none(),
        "输入首字后占位层必须立即消失且不得重复"
    );
    assert_eq!(last_rendered_placeholder(field_id, key), Some(None));
    assert!(
        handle
            .update(cx, |_, window, cx| field
                .read(cx)
                .focus_handle(cx)
                .is_focused(window))
            .expect("批注焦点保持")
    );

    visual.simulate_keystrokes(SELECT_ALL);
    visual.simulate_keystrokes("backspace");
    visual.run_until_parked();
    assert!(
        visual.debug_bounds(selector).is_some(),
        "清空后批注占位层必须恢复"
    );
    assert_eq!(
        last_rendered_placeholder(field_id, key),
        Some(Some(zh.to_owned()))
    );

    for locale in ["en-US", "zh-TW"] {
        handle
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
            })
            .expect("切换语言");
        draw(visual);
        let expected = lookup_str(locale, key).expect("当前语言批注占位");
        assert_ne!(expected, zh);
        assert_eq!(
            last_rendered_placeholder(field_id, key),
            Some(Some(expected.to_owned())),
            "{locale}: 批注占位必须换语"
        );
        assert_eq!(
            last_rendered_placeholder_label(field_id, key).as_deref(),
            Some(expected),
            "{locale}: 批注无障碍标签必须换语"
        );
        assert!(
            visual.debug_bounds(selector).is_some(),
            "{locale}: 空批注输入仍显示当前语言占位"
        );
        assert_eq!(field.entity_id(), field_id, "换语不得重建输入实体");
        if locale == "en-US" {
            assert!(!has_han(expected), "en-US 批注占位不得残留中文");
        } else {
            assert!(
                !has_common_simplified(expected),
                "zh-TW 批注占位不得残留简体"
            );
        }
    }
    set_runtime_locale("zh-CN");
}

#[gpui::test]
fn schedule_four_fields_placeholders_track_input_and_locale_switch(cx: &mut TestAppContext) {
    set_runtime_locale("zh-CN");
    init(cx);
    let handle = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    let visual = VisualTestContext::from_window(*handle, cx).into_mut();
    let (connection, _requests) = DaemonConnection::recording();
    let fields = handle
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status = crate::daemon::DaemonStatus {
                state: ConnectionState::Online,
                capabilities: Some(DaemonFeatureSet::from_features([
                    DaemonFeature::Schedules,
                    DaemonFeature::Heartbeats,
                ])),
                ..crate::daemon::DaemonStatus::default()
            };
            shell.state.active_workspace = Some("w".to_owned());
            shell.open_schedules(window, cx);
            shell.toggle_schedule_form(window, cx);
            let (name, value, agent, prompt) = shell.overlay_host.read(cx).schedule_fields();
            (name, value, agent, prompt)
        })
        .expect("打开调度表单");
    draw(visual);
    assert!(
        visual.debug_bounds("soxu-dialog-panel").is_some(),
        "调度看板弹窗应可见"
    );

    let specs = [
        (
            &fields.0,
            crate::i18n::wave_e2_text::SCHEDULE_NAME_PLACEHOLDER.key(),
            "input-placeholder:legacy.e2.schedule_name_placeholder",
            "巡检",
        ),
        (
            &fields.1,
            crate::i18n::wave_e2_text::SCHEDULE_VALUE_PLACEHOLDER.key(),
            "input-placeholder:legacy.e2.schedule_value_placeholder",
            "3600",
        ),
        (
            &fields.2,
            crate::i18n::wave_e2_text::SCHEDULE_AGENT_PLACEHOLDER.key(),
            "input-placeholder:legacy.e2.schedule_agent_placeholder",
            "agent-1",
        ),
        (
            &fields.3,
            crate::i18n::wave_e2_text::SCHEDULE_PROMPT_PLACEHOLDER.key(),
            "input-placeholder:legacy.e2.schedule_prompt_placeholder",
            "检查构建",
        ),
    ];

    for (field, key, selector, sample) in specs {
        let field_id = field.entity_id();
        // 先确保字段为空：值字段在打开表单时带有默认 3600。
        let has_text = handle
            .update(cx, |_, window, cx| {
                let text = field.read(cx).text().to_owned();
                if !text.is_empty() {
                    field.read(cx).focus_handle(cx).focus(window, cx);
                }
                text
            })
            .expect("读取初始字段");
        if !has_text.is_empty() {
            visual.simulate_keystrokes(SELECT_ALL);
            visual.simulate_keystrokes("backspace");
            visual.run_until_parked();
        }
        let zh = lookup_str("zh-CN", key).expect("中文调度占位");
        assert!(
            visual.debug_bounds(selector).is_some(),
            "空调度字段显示占位层：{key}"
        );
        assert_eq!(
            last_rendered_placeholder(field_id, key),
            Some(Some(zh.to_owned()))
        );
        assert_eq!(
            last_rendered_placeholder_label(field_id, key).as_deref(),
            Some(zh),
            "调度字段外侧无障碍标签使用当前语言占位"
        );

        // 真实点击占位区域聚焦；输入首字后占位层应即时消失，无需父视图手动重绘。
        let bounds = visual.debug_bounds(selector).expect("占位层可点击区域");
        visual.simulate_click(bounds.center(), Modifiers::none());
        draw(visual);
        assert!(
            handle
                .update(cx, |_, window, cx| field
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window))
                .expect("调度字段焦点可读"),
            "点击占位层应聚焦底层调度输入"
        );
        visual.simulate_input(sample);
        visual.run_until_parked();
        assert_eq!(
            handle
                .update(cx, |_, _, cx| field.read(cx).text().to_owned())
                .expect("调度字段内容可读"),
            sample
        );
        assert!(
            visual.debug_bounds(selector).is_none(),
            "首字输入后调度占位必须立即消失：{key}"
        );
        assert_eq!(
            last_rendered_placeholder(field_id, key),
            Some(None),
            "非空调度字段不得残留或重复占位：{key}"
        );
        assert!(
            handle
                .update(cx, |_, window, cx| field
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window))
                .expect("调度字段焦点保持")
        );
        visual.simulate_keystrokes(SELECT_ALL);
        visual.simulate_keystrokes("backspace");
        visual.run_until_parked();
        assert!(
            visual.debug_bounds(selector).is_some(),
            "清空后调度占位必须恢复：{key}"
        );
        assert_eq!(
            last_rendered_placeholder(field_id, key),
            Some(Some(zh.to_owned())),
            "清空后占位文案恢复当前语言：{key}"
        );
        assert_eq!(field.entity_id(), field_id);
    }

    for locale in ["en-US", "zh-TW"] {
        handle
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
            })
            .expect("切换语言");
        draw(visual);
        for (field, key, _, _) in specs {
            let expected = lookup_str(locale, key).expect("当前语言调度占位");
            let field_id = field.entity_id();
            assert_eq!(
                last_rendered_placeholder(field_id, key),
                Some(Some(expected.to_owned())),
                "{locale}: 调度占位必须换语：{key}"
            );
            assert_eq!(
                last_rendered_placeholder_label(field_id, key).as_deref(),
                Some(expected),
                "{locale}: 调度无障碍标签必须换语：{key}"
            );
            if locale == "en-US" {
                assert!(!has_han(expected), "en-US 调度占位残留中文：{key}");
            } else {
                assert!(
                    !has_common_simplified(expected),
                    "zh-TW 调度占位残留简体：{key}"
                );
            }
        }
    }
    set_runtime_locale("zh-CN");
}

//! R3 P1-1 回归：UI 生成的 Toast / 内联状态 / 表单错误 / 协议违约 / 本地传输错误
//! 必须带显式结构化来源，切到 en-US / zh-TW 立即重渲染，外部原始文本逐字保留。

use super::*;
use crate::composer::view::ComposerEvent;
use crate::daemon::{ConnectionState, DaemonConnection, DaemonStatus, RequestOutcome};
use crate::i18n::{
    LocalizedErrorText, LocalizedSource, LocalizedStr, lookup_str, set_runtime_locale,
};
use crate::preview::PreviewTimeline;
use crate::right_panel::{
    ArtifactEntry, ArtifactReviewState, RightPanelCommand, artifact::ArtifactKind,
    diff::parse::PatchState,
};
use crate::timeline::model::TimelineSnapshot;
use crate::ui::Toast;
use crate::ui::keyboard::{SETTINGS_SUBMIT_BOUNDARY_DETAIL, SETTINGS_SUBMIT_BOUNDARY_TITLE};
use gpui::TestAppContext;
use soxu_protocol::{
    ActionableError, DaemonFeature, DaemonFeatureSet, DiffReviewPayload, ErrorCode,
    GitPathChangeKind, RpcResponse, WorkspaceDiffBase,
};

fn expected(locale: &str, value: LocalizedStr) -> String {
    lookup_str(locale, value.key())
        .expect("文案 key 必须存在于三语词典")
        .to_owned()
}

fn expected_key(locale: &str, key: &'static str) -> String {
    lookup_str(locale, key)
        .unwrap_or_else(|| panic!("文案 key 必须存在：{key}"))
        .to_owned()
}

fn open_shell(cx: &mut TestAppContext) -> gpui::WindowHandle<WorkbenchShell> {
    cx.update(|cx| {
        soxu_ui::init(cx);
        cx.set_reduce_motion(true);
        cx.set_global(PreviewTimeline(TimelineSnapshot::default()));
    });
    let window = cx.open_window(gpui::size(px(1280.0), px(720.0)), WorkbenchShell::new);
    cx.run_until_parked();
    window
}

fn switch_locale(
    shell: &mut WorkbenchShell,
    window: &mut Window,
    cx: &mut Context<WorkbenchShell>,
    locale: &str,
) {
    shell.dispatch_workbench(WorkbenchAction::SetLocale(locale.to_owned()), window, cx);
    assert_eq!(shell.i18n.active_locale(), locale, "语言应即时切换");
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

fn toast_by_id(shell: &WorkbenchShell, id: u64) -> &Toast {
    shell
        .state
        .toasts
        .iter()
        .find(|toast| toast.id == id)
        .unwrap_or_else(|| panic!("Toast {id} 应保留"))
}

#[gpui::test]
fn composer_notice_offline_and_queue_refill_relocalize(cx: &mut TestAppContext) {
    let window = open_shell(cx);
    let (connection, _requests) = DaemonConnection::recording();
    let (notice_toast, offline_toast) = window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            switch_locale(shell, window, cx, "zh-CN");
            shell.on_composer_event(
                &ComposerEvent::Notice {
                    message: crate::i18n::composer_text::STATUS_NO_SESSION,
                },
                window,
                cx,
            );
            let notice_toast = shell.state.toasts.latest().expect("Notice Toast").id;
            assert_eq!(
                shell
                    .composer
                    .read(cx)
                    .inline_status
                    .as_ref()
                    .map(|(_, text)| text.as_str()),
                Some(crate::i18n::composer_text::STATUS_NO_SESSION.text())
            );
            shell.on_composer_event(
                &ComposerEvent::OfflineNotice {
                    message: crate::i18n::composer_text::STATUS_OFFLINE_SEND,
                },
                window,
                cx,
            );
            let offline_toast = shell.state.toasts.latest().expect("Offline Toast").id;
            (notice_toast, offline_toast)
        })
        .expect("触发输入舱事件");

    for locale in ["en-US", "zh-TW"] {
        window
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
                let no_session = expected(locale, crate::i18n::composer_text::STATUS_NO_SESSION);
                let inline = shell
                    .composer
                    .read(cx)
                    .inline_status
                    .as_ref()
                    .expect("内联状态保留")
                    .1
                    .clone();
                assert_eq!(inline, no_session, "{locale}: Notice 内联文案必须换语");
                let notice = toast_by_id(shell, notice_toast);
                assert_eq!(notice.title, no_session, "{locale}: Notice Toast 必须换语");
                let offline = toast_by_id(shell, offline_toast);
                assert_eq!(
                    offline.title,
                    expected(locale, crate::i18n::composer_text::STATUS_OFFLINE_SEND),
                    "{locale}: OfflineNotice Toast 必须换语"
                );
                if locale == "en-US" {
                    assert!(!has_han(&inline), "en-US 内联残留中文：{inline}");
                    assert!(
                        !has_han(&offline.title),
                        "en-US 离线 Toast 残留中文：{}",
                        offline.title
                    );
                } else {
                    assert!(
                        !has_common_simplified(&inline),
                        "zh-TW 内联残留简体：{inline}"
                    );
                    assert!(
                        !has_common_simplified(&offline.title),
                        "zh-TW 离线 Toast 残留简体：{}",
                        offline.title
                    );
                }
            })
            .expect("切换语言校验事件 Toast");
    }

    window
        .update(cx, |shell, window, cx| {
            switch_locale(shell, window, cx, "zh-CN");
            // 选中会话后队列回填提示才会写入当前输入舱；成功提示同样带来源。
            shell.composer.update(cx, |composer, cx| {
                composer.set_active_session(Some("s1"), window, cx);
            });
            shell.composer.update(cx, |composer, cx| {
                composer.refill_queued("s1", "queued".to_owned(), Vec::new(), window, cx);
            });
            assert_eq!(
                shell
                    .composer
                    .read(cx)
                    .inline_status
                    .as_ref()
                    .map(|(_, text)| text.as_str()),
                Some(crate::i18n::composer_text::STATUS_QUEUE_REFILLED.text())
            );
            switch_locale(shell, window, cx, "en-US");
            assert_eq!(
                shell
                    .composer
                    .read(cx)
                    .inline_status
                    .as_ref()
                    .map(|(_, text)| text.as_str()),
                Some(expected("en-US", crate::i18n::composer_text::STATUS_QUEUE_REFILLED).as_str())
            );
            // 原始 show_notice 必须清空旧来源，避免后续换语用旧来源覆盖外部文本。
            shell.composer.update(cx, |composer, cx| {
                composer.show_notice("外部原文提示", cx);
            });
            switch_locale(shell, window, cx, "zh-TW");
            assert_eq!(
                shell
                    .composer
                    .read(cx)
                    .inline_status
                    .as_ref()
                    .map(|(_, text)| text.as_str()),
                Some("外部原文提示"),
                "原始内联文案不得被旧结构化来源覆盖"
            );
            switch_locale(shell, window, cx, "zh-CN");
        })
        .expect("队列回填与原始清来源");
}

#[gpui::test]
fn notify_action_and_art_copied_toasts_relocalize(cx: &mut TestAppContext) {
    let window = open_shell(cx);
    let (connection, _requests) = DaemonConnection::recording();
    let (notify_toast, art_toast) = window
        .update(cx, |shell, window, cx| {
            shell.connection = Some(connection);
            shell.daemon.status.state = ConnectionState::Online;
            switch_locale(shell, window, cx, "zh-CN");
            shell.dispatch_workbench(
                WorkbenchAction::Notify {
                    level: ToastLevel::Warning,
                    title: SETTINGS_SUBMIT_BOUNDARY_TITLE,
                    detail: Some(SETTINGS_SUBMIT_BOUNDARY_DETAIL),
                },
                window,
                cx,
            );
            let notify_toast = shell.state.toasts.latest().expect("Notify Toast").id;
            shell
                .state
                .right_panel
                .artifact
                .set_entries(vec![ArtifactEntry {
                    id: "art-1".to_owned(),
                    title: "计划".to_owned(),
                    kind: ArtifactKind::Plan,
                    body: "# 正文".to_owned(),
                    review: ArtifactReviewState::Pending,
                }]);
            shell.apply_right_panel_command(RightPanelCommand::CopyArtifact, None, window, cx);
            let art_toast = shell.state.toasts.latest().expect("复制 Toast").id;
            (notify_toast, art_toast)
        })
        .expect("触发通知与复制");

    for locale in ["en-US", "zh-TW"] {
        window
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
                let notify = toast_by_id(shell, notify_toast);
                assert_eq!(
                    notify.title,
                    expected(locale, SETTINGS_SUBMIT_BOUNDARY_TITLE)
                );
                assert_eq!(
                    notify.detail.as_deref(),
                    Some(expected(locale, SETTINGS_SUBMIT_BOUNDARY_DETAIL).as_str())
                );
                let art = toast_by_id(shell, art_toast);
                assert_eq!(
                    art.title,
                    expected(locale, crate::i18n::right_panel_text::ART_COPIED)
                );
                let combined = format!(
                    "{} {} {}",
                    notify.title,
                    notify.detail.as_deref().unwrap_or_default(),
                    art.title
                );
                if locale == "en-US" {
                    assert!(!has_han(&combined), "en-US Toast 残留中文：{combined}");
                } else {
                    assert!(
                        !has_common_simplified(&combined),
                        "zh-TW Toast 残留简体：{combined}"
                    );
                }
            })
            .expect("切换语言校验 Notify/ART Toast");
    }
    set_runtime_locale("zh-CN");
}

#[gpui::test]
fn schedule_offline_and_form_validation_errors_relocalize(cx: &mut TestAppContext) {
    let window = open_shell(cx);
    window
        .update(cx, |shell, window, cx| {
            shell.daemon.status.state = ConnectionState::Offline;
            shell.open_schedules(window, cx);
            let panel = shell.schedule_panel.as_ref().expect("离线调度看板");
            assert_eq!(
                panel.error.as_deref(),
                Some(crate::i18n::text::OFFLINE_HINT.text())
            );
            assert!(panel.error_source.is_some(), "离线原因必须带来源");
        })
        .expect("离线打开调度");
    for locale in ["en-US", "zh-TW"] {
        window
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
                let panel = shell.schedule_panel.as_ref().expect("离线调度看板");
                let expected = expected(locale, crate::i18n::text::OFFLINE_HINT);
                assert_eq!(panel.error.as_deref(), Some(expected.as_str()));
                if locale == "en-US" {
                    assert!(!has_han(&expected));
                } else {
                    assert!(!has_common_simplified(&expected));
                }
            })
            .expect("语言切换刷新离线错误");
    }
    window
        .update(cx, |shell, window, cx| {
            shell.close_schedules(window, cx);
        })
        .expect("关闭离线看板");

    let (connection, _requests) = DaemonConnection::recording();
    window
        .update(cx, |shell, window, cx| {
            switch_locale(shell, window, cx, "zh-CN");
            shell.connection = Some(connection);
            shell.daemon.status = DaemonStatus {
                state: ConnectionState::Online,
                capabilities: Some(DaemonFeatureSet::from_features([
                    DaemonFeature::Schedules,
                    DaemonFeature::Heartbeats,
                ])),
                ..DaemonStatus::default()
            };
            shell.state.active_workspace = Some("w".to_owned());
            shell.open_schedules(window, cx);
            shell.toggle_schedule_form(window, cx);
            shell.submit_schedule(cx);
            let panel = shell.schedule_panel.as_ref().expect("调度面板");
            assert_eq!(
                panel.error.as_deref(),
                Some(expected_key("zh-CN", "legacy.e2.schedule_fields_required").as_str())
            );
            assert!(panel.error_source.is_some(), "表单必填错误必须带来源");
        })
        .expect("空表单校验");
    for locale in ["en-US", "zh-TW"] {
        window
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
                let panel = shell.schedule_panel.as_ref().expect("调度面板");
                let expected = expected_key(locale, "legacy.e2.schedule_fields_required");
                assert_eq!(panel.error.as_deref(), Some(expected.as_str()));
                if locale == "en-US" {
                    assert!(!has_han(&expected));
                } else {
                    assert!(!has_common_simplified(&expected));
                }
            })
            .expect("切换语言刷新必填错误");
    }
    window
        .update(cx, |shell, window, cx| {
            // 填入必填字段但周期越界：模板重渲染，原始解析错误保留。
            switch_locale(shell, window, cx, "zh-CN");
            let (name, value, agent, prompt) = shell.overlay_host.read(cx).schedule_fields();
            name.update(cx, |field, cx| field.set_value("巡检", cx));
            value.update(cx, |field, cx| field.set_value("1", cx));
            agent.update(cx, |field, cx| field.set_value("agent-1", cx));
            prompt.update(cx, |field, cx| field.set_value("检查构建", cx));
            shell.submit_schedule(cx);
            let panel = shell.schedule_panel.as_ref().expect("调度面板");
            let error = panel.error.clone().expect("周期错误");
            assert!(error.contains("间隔不在协议允许区间"), "{error}");
            assert!(panel.error_source.is_some(), "周期错误必须带来源");
        })
        .expect("越界周期校验");
    for locale in ["en-US", "zh-TW"] {
        window
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
                let panel = shell.schedule_panel.as_ref().expect("调度面板");
                let error = panel.error.as_deref().expect("周期错误保留");
                let template = expected_key(locale, "legacy.e2.f.schedule_interval_invalid");
                let prefix = template.split("{error}").next().expect("模板前缀");
                assert!(
                    error.starts_with(prefix),
                    "{locale}: 周期错误模板未换语：{error}"
                );
                assert!(
                    !error.contains("间隔不在协议允许区间"),
                    "{locale}: 周期错误残留旧语言模板：{error}"
                );
                if locale == "en-US" {
                    assert!(!has_han(prefix));
                } else {
                    assert!(!has_common_simplified(prefix));
                }
            })
            .expect("切换语言刷新周期错误");
    }
    set_runtime_locale("zh-CN");
}

#[gpui::test]
fn local_inspector_transport_and_protocol_violation_errors_relocalize(cx: &mut TestAppContext) {
    let window = open_shell(cx);
    window
        .update(cx, |shell, window, cx| {
            switch_locale(shell, window, cx, "zh-CN");
            // 无连接发起右栏请求：本地生成的 DAEMON_THREAD_MISSING 必须带来源。
            shell.state.active_workspace = Some("w".to_owned());
            shell.daemon.status.capabilities = Some(DaemonFeatureSet::from_features([
                DaemonFeature::WorkspaceDiff,
            ]));
            let base = shell.state.right_panel.diff.base.clone();
            shell.state.right_panel.diff.begin_list(None);
            let command = crate::daemon::inspector::workspace_diff_command("w", "s1", &base);
            let context = RequestContext::DiffList {
                workspace_id: "w".to_owned(),
                session_id: "s1".to_owned(),
                base,
                generation: shell.overlay_host.read(cx).connection_generation(),
            };
            assert!(
                shell
                    .send_inspector_request(PendingRequestKind::WorkspaceDiff, command, context, cx)
                    .is_none()
            );
            let (summary, remediation) = shell
                .state
                .right_panel
                .diff
                .load
                .error()
                .expect("本地传输错误必须可见");
            assert_eq!(
                summary,
                crate::i18n::text::shell::DAEMON_THREAD_MISSING.text()
            );
            assert_eq!(
                remediation,
                crate::i18n::text::shell::DAEMON_THREAD_HINT.text()
            );
            assert!(
                matches!(
                    shell.state.right_panel.diff.load,
                    crate::right_panel::DiffLoadState::Localized(_)
                ),
                "本地发送失败必须落结构化态"
            );
        })
        .expect("本地右栏发送失败");
    for locale in ["en-US", "zh-TW"] {
        window
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
                let (summary, remediation) = shell
                    .state
                    .right_panel
                    .diff
                    .load
                    .error()
                    .expect("传输错误保留");
                let summary = summary.to_owned();
                let remediation = remediation.to_owned();
                assert_eq!(
                    summary,
                    expected(locale, crate::i18n::text::shell::DAEMON_THREAD_MISSING)
                );
                assert_eq!(
                    remediation,
                    expected(locale, crate::i18n::text::shell::DAEMON_THREAD_HINT)
                );
                if locale == "en-US" {
                    assert!(!has_han(&summary));
                    assert!(!has_han(&remediation));
                } else {
                    assert!(!has_common_simplified(&summary));
                    assert!(!has_common_simplified(&remediation));
                }
            })
            .expect("切换语言刷新本地传输错误");
    }

    // 协议违约：缺补丁且无跳过原因 → 本地化 PatchState，换语就地重渲染。
    let payload = DiffReviewPayload {
        workspace_id: "w".to_owned(),
        session_id: "s1".to_owned(),
        base: WorkspaceDiffBase::Uncommitted,
        path: "src/lib.rs".to_owned(),
        previous_path: None,
        kind: GitPathChangeKind::Modified,
        binary: false,
        patch: None,
        patch_bytes: 0,
        truncated: false,
        skip_reason: None,
        base_commit_oid: None,
        base_tree_oid: None,
        head_commit_oid: None,
        head_tree_oid: None,
        observed_at: chrono::Utc::now(),
    };
    let mut violation = crate::daemon::inspector::review_view(&payload).state;
    assert!(matches!(violation, PatchState::Localized(_)));
    set_runtime_locale("en-US");
    violation.relocalize();
    let (summary, remediation) = violation.error().expect("违约错误体");
    assert_eq!(
        summary,
        expected_key("en-US", "legacy.daemon.patch_missing_summary")
    );
    assert_eq!(
        remediation,
        expected_key("en-US", "legacy.shell.unexpected_rpc_hint")
    );
    assert!(!has_han(summary));
    set_runtime_locale("zh-TW");
    violation.relocalize();
    let (summary, _) = violation.error().expect("违约错误体");
    assert_eq!(
        summary,
        expected_key("zh-TW", "legacy.daemon.patch_missing_summary")
    );
    assert!(!has_common_simplified(summary));

    // 本地传输 outcome：RequestOutcome::TransportLocalized 的摘要/建议跨语言重渲染；
    // 外部 Transport 错误逐字保留。
    set_runtime_locale("zh-TW");
    let ui_outcome = crate::daemon::transport_outcome(
        LocalizedSource::from_localized(crate::i18n::wave_f1_text::daemon::SNAPSHOT_STALE),
        LocalizedSource::from_localized(crate::i18n::wave_f1_text::daemon::SNAPSHOT_RETRY_LATER),
    );
    let RequestOutcome::TransportLocalized(info) = ui_outcome else {
        panic!("UI 传输错误必须为 TransportLocalized");
    };
    set_runtime_locale("en-US");
    let current = info.current_error();
    assert_eq!(
        current.summary_zh,
        expected("en-US", crate::i18n::wave_f1_text::daemon::SNAPSHOT_STALE)
    );
    assert_eq!(
        current.remediation_zh,
        expected(
            "en-US",
            crate::i18n::wave_f1_text::daemon::SNAPSHOT_RETRY_LATER
        )
    );
    assert!(!has_han(&current.summary_zh));

    let external = ActionableError::new(
        ErrorCode::InternalError,
        "外部摘要；原样".to_owned(),
        "外部影响；原样".to_owned(),
        "外部建议；原样".to_owned(),
    );
    let external_outcome =
        RequestOutcome::from_response(RpcResponse::err("desktop-rpc-ext", external.clone()));
    assert_eq!(external_outcome.error(), Some(&external));
    let RequestOutcome::Transport(raw) = RequestOutcome::Transport(Box::new(external.clone()))
    else {
        unreachable!();
    };
    assert_eq!(*raw, external);

    // RequestError 的 summary/remediation 来源在换语后确实改变渲染值。
    let error = crate::daemon::RequestError::channel_full();
    let mut text = LocalizedErrorText::new(error.summary_source(), error.remediation_source());
    set_runtime_locale("en-US");
    text.relocalize();
    assert_eq!(
        text.summary,
        expected_key("en-US", "legacy.daemon.f.busy_unreachable").replace(
            "{message}",
            &expected(
                "en-US",
                crate::i18n::wave_f1_text::daemon::COMMAND_CHANNEL_FULL
            )
        )
    );
    assert_eq!(
        text.remediation,
        expected("en-US", crate::i18n::wave_f1_text::daemon::BUSY_REMEDIATION)
    );
    assert!(!has_han(&text.summary));
    assert!(!has_han(&text.remediation));

    // 服务端 ok=false 且缺错误体：UI 兜底错误必须带来源并随语言重渲染。
    set_runtime_locale("zh-CN");
    let fallback = RequestOutcome::from_response(RpcResponse {
        request_id: "desktop-rpc-fallback".to_owned(),
        ok: false,
        result: None,
        error: None,
    });
    let RequestOutcome::FailedLocalized(info) = fallback else {
        panic!("缺错误体的拒绝必须使用 UI 结构化失败态");
    };
    assert_eq!(
        info.current_error().summary_zh,
        expected(
            "zh-CN",
            crate::i18n::wave_f1_text::daemon::REJECTED_WITHOUT_REASON
        )
    );
    set_runtime_locale("en-US");
    let fallback_en = info.current_error();
    assert_eq!(
        fallback_en.summary_zh,
        expected(
            "en-US",
            crate::i18n::wave_f1_text::daemon::REJECTED_WITHOUT_REASON
        )
    );
    assert_eq!(
        fallback_en.remediation_zh,
        expected(
            "en-US",
            crate::i18n::wave_f1_text::daemon::RETRY_WITH_REQUEST_ID
        )
    );
    assert!(!has_han(&fallback_en.summary_zh));

    // 本地生成错误进入真实宿主：切换语言后内联状态/Toast/右栏状态同步重渲染。
    let window_handle = window;
    let (inline, toast_id) = window_handle
        .update(cx, |shell, window, cx| {
            switch_locale(shell, window, cx, "zh-CN");
            let text = LocalizedErrorText::new(
                LocalizedSource::new("legacy.shell.unexpected_rpc_result"),
                LocalizedSource::new("legacy.shell.unexpected_rpc_hint"),
            );
            let error = ActionableError::new(
                ErrorCode::InternalError,
                text.summary.clone(),
                "本次操作未生效".to_owned(),
                text.remediation.clone(),
            );
            shell.on_request_failed_ui(
                PendingRequestKind::SubmitTurn,
                None,
                None,
                &error,
                &text,
                cx,
            );
            shell.push_error_toast_ui(
                PendingRequestKind::SubmitTurn.failure_title(),
                text.summary_source.clone(),
                text.remediation_source.clone(),
                cx,
            );
            let toast_id = shell.state.toasts.latest().expect("本地错误 Toast").id;
            (
                shell
                    .composer
                    .read(cx)
                    .inline_status
                    .as_ref()
                    .expect("内联错误")
                    .1
                    .clone(),
                toast_id,
            )
        })
        .expect("准备本地 UI 错误");
    let zh_unexpected = expected_key("zh-CN", "legacy.shell.unexpected_rpc_result");
    assert!(inline.contains(zh_unexpected.as_str()), "{inline}");
    for locale in ["en-US", "zh-TW"] {
        window_handle
            .update(cx, |shell, window, cx| {
                switch_locale(shell, window, cx, locale);
                let expected_inline = crate::i18n::text::shell::error_detail_source(
                    LocalizedSource::new("legacy.shell.unexpected_rpc_result"),
                    LocalizedSource::new("legacy.shell.unexpected_rpc_hint"),
                )
                .render();
                let inline = shell
                    .composer
                    .read(cx)
                    .inline_status
                    .as_ref()
                    .expect("内联错误保留")
                    .1
                    .clone();
                assert_eq!(inline, expected_inline, "{locale}: 本地错误内联重渲染");
                let toast = toast_by_id(shell, toast_id);
                assert_eq!(
                    toast.detail.as_deref(),
                    Some(
                        expected(
                            locale,
                            crate::i18n::wave_f1_text::daemon::RETRY_WITH_REQUEST_ID
                        )
                        .as_str()
                    )
                );
                if locale == "en-US" {
                    assert!(!has_han(&inline));
                    assert!(!has_han(toast.title.as_str()));
                } else {
                    assert!(!has_common_simplified(&inline));
                    assert!(!has_common_simplified(toast.title.as_str()));
                }
            })
            .expect("切换语言刷新本地 UI 错误");
    }
    set_runtime_locale("zh-CN");
}

#[gpui::test]
fn inspector_send_failures_are_not_auto_retried_by_every_frame(cx: &mut TestAppContext) {
    set_runtime_locale("zh-CN");
    let window = open_shell(cx);
    window
        .update(cx, |shell, _, cx| {
            shell.state.inspector.visible = true;
            shell.state.active_workspace = Some("w".to_owned());
            shell.daemon.status.capabilities = Some(DaemonFeatureSet::from_features([
                DaemonFeature::WorkspaceDiff,
                DaemonFeature::WorkspaceFileTree,
                DaemonFeature::ManagedScripts,
            ]));

            // `open_shell` 的首帧已按默认能力写入过初始降级态；重置右栏数据后从 Idle 起测。
            shell.state.right_panel.diff = Default::default();
            shell.state.right_panel.files = Default::default();
            shell.state.right_panel.scripts = Default::default();

            // Diff：连接命令通道已关闭，发送失败必须落终态 `Localized`。
            let (closed, closed_receiver) = DaemonConnection::recording();
            drop(closed_receiver);
            shell.connection = Some(closed);
            shell.state.right_panel.active = crate::right_panel::RightPanelTab::Diff;
            shell.ensure_inspector_data(cx);
            let diff = &shell.state.right_panel.diff.load;
            assert!(matches!(
                diff,
                crate::right_panel::DiffLoadState::Localized(_)
            ));
            assert!(!diff.retries_when_ready(), "发送失败不得标记为可自动补取");

            // Files / Scripts：无连接，发送阶段失败必须写回对应前缀/清单状态。
            shell.connection = None;
            shell.state.right_panel.active = crate::right_panel::RightPanelTab::Files;
            shell.ensure_inspector_data(cx);
            let root_state = &shell
                .state
                .right_panel
                .files
                .root()
                .expect("无连接失败也必须写入根清单终态")
                .state;
            assert!(matches!(
                root_state,
                crate::right_panel::ListingState::Localized(_)
            ));
            assert!(!root_state.retries_when_ready());

            shell.state.right_panel.active = crate::right_panel::RightPanelTab::Scripts;
            shell.ensure_inspector_data(cx);
            let scripts = &shell.state.right_panel.scripts.load;
            assert!(matches!(
                scripts,
                crate::right_panel::ScriptsLoadState::Localized(_)
            ));
            assert!(!scripts.retries_when_ready());

            // 恢复可用连接后连续触发首屏加载：失败终态不得产生任何自动重试请求。
            let (connection, mut next) = DaemonConnection::recording();
            shell.connection = Some(connection);
            for tab in [
                crate::right_panel::RightPanelTab::Diff,
                crate::right_panel::RightPanelTab::Files,
                crate::right_panel::RightPanelTab::Scripts,
            ] {
                shell.state.right_panel.active = tab;
                shell.ensure_inspector_data(cx);
                shell.ensure_inspector_data(cx);
            }
            assert!(
                next().is_none(),
                "发送失败终态不得被 ensure_inspector_data 自动重发"
            );
            assert!(matches!(
                shell.state.right_panel.diff.load,
                crate::right_panel::DiffLoadState::Localized(_)
            ));
            assert!(matches!(
                shell.state.right_panel.files.root().map(|root| &root.state),
                Some(crate::right_panel::ListingState::Localized(_))
            ));
            assert!(matches!(
                shell.state.right_panel.scripts.load,
                crate::right_panel::ScriptsLoadState::Localized(_)
            ));
        })
        .expect("失败终态不自动重试");
    set_runtime_locale("zh-CN");
}

#[gpui::test]
fn missing_workspace_gate_auto_retries_once_when_workspace_appears(cx: &mut TestAppContext) {
    set_runtime_locale("zh-CN");
    let window = open_shell(cx);
    window
        .update(cx, |shell, _, cx| {
            shell.state.inspector.visible = true;
            shell.state.active_workspace = None;
            shell.connection = None;
            shell.daemon.status.capabilities = Some(DaemonFeatureSet::from_features([
                DaemonFeature::WorkspaceDiff,
                DaemonFeature::WorkspaceFileTree,
                DaemonFeature::ManagedScripts,
            ]));
            // `open_shell` 的首帧已按默认能力写入过初始降级态；重置右栏数据后从 Idle 起测。
            shell.state.right_panel.diff = Default::default();
            shell.state.right_panel.files = Default::default();
            shell.state.right_panel.scripts = Default::default();

            shell.state.right_panel.active = crate::right_panel::RightPanelTab::Diff;
            shell.ensure_inspector_data(cx);
            assert!(
                shell.state.right_panel.diff.load.retries_when_ready(),
                "diff={:?}",
                shell.state.right_panel.diff.load
            );
            shell.state.right_panel.active = crate::right_panel::RightPanelTab::Files;
            shell.ensure_inspector_data(cx);
            shell.state.right_panel.active = crate::right_panel::RightPanelTab::Scripts;
            shell.ensure_inspector_data(cx);
            assert!(
                shell.state.right_panel.diff.load.retries_when_ready(),
                "diff={:?}",
                shell.state.right_panel.diff.load
            );
            assert!(
                shell
                    .state
                    .right_panel
                    .files
                    .root()
                    .is_some_and(|root| root.state.retries_when_ready())
            );
            assert!(shell.state.right_panel.scripts.load.retries_when_ready());

            // 依赖就绪后每帧检查只补发一次，进入 Loading 后不再重复。
            let (connection, mut next) = DaemonConnection::recording();
            shell.connection = Some(connection);
            shell.state.active_workspace = Some("w".to_owned());
            for tab in [
                crate::right_panel::RightPanelTab::Diff,
                crate::right_panel::RightPanelTab::Files,
                crate::right_panel::RightPanelTab::Scripts,
            ] {
                shell.state.right_panel.active = tab;
                shell.ensure_inspector_data(cx);
                shell.ensure_inspector_data(cx);
            }
            let mut count = 0;
            while next().is_some() {
                count += 1;
            }
            assert_eq!(count, 3, "Diff/Files/Scripts 各只补发一次");
            assert_eq!(
                shell.state.right_panel.diff.load,
                crate::right_panel::DiffLoadState::Loading
            );
            assert_eq!(
                shell.state.right_panel.files.root().map(|root| &root.state),
                Some(&crate::right_panel::ListingState::Loading)
            );
            assert_eq!(
                shell.state.right_panel.scripts.load,
                crate::right_panel::ScriptsLoadState::Loading
            );
        })
        .expect("缺工作区门控态就绪后只补发一次");
    set_runtime_locale("zh-CN");
}

//! 脚本页签状态机回归：风险确认、乐观态、事件覆盖与详情令牌。

use chrono::{DateTime, TimeZone, Utc};
use soxu_protocol::{
    ManagedScriptEntry, ScriptArgumentPolicy, ScriptEnvPolicy, ScriptFixedArguments, ScriptId,
    ScriptLifecycleEvent, ScriptLifecyclePhase, ScriptManifestListing, ScriptProgram,
    ScriptRiskLevel, ScriptRunSnapshot, ScriptRunState, ScriptWorkdirPolicy,
};

use crate::right_panel::scripts::model::{ScriptsLoadState, StartDecision, StopDecision};
use crate::right_panel::scripts::{ScriptsState, phase_of};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0)
        .single()
        .expect("固定时刻")
}

fn entry(id: &str, risk: ScriptRiskLevel) -> ManagedScriptEntry {
    ManagedScriptEntry {
        script_id: ScriptId::try_from(id.to_owned()).expect("合法 ID"),
        display_name: format!("脚本 {id}"),
        description: None,
        program: ScriptProgram::try_from("cargo".to_owned()).expect("合法程序"),
        argument_policy: ScriptArgumentPolicy {
            fixed_arguments: ScriptFixedArguments::try_from(Vec::new()).expect("空参数"),
            accepts_user_arguments: false,
            max_user_arguments: 0,
            max_user_argument_bytes: 1,
        },
        workdir: ScriptWorkdirPolicy::WorkspaceRoot,
        env_policy: ScriptEnvPolicy::default(),
        risk,
        service: false,
        timeout_seconds: Some(60),
    }
}

fn listing(scripts: Vec<ManagedScriptEntry>) -> ScriptManifestListing {
    ScriptManifestListing {
        workspace_id: "w1".to_owned(),
        manifest_file: "paseo.json".to_owned(),
        scripts,
    }
}

fn snapshot(script_id: &str, state: ScriptRunState) -> ScriptRunSnapshot {
    ScriptRunSnapshot {
        run_id: "run-1".to_owned(),
        workspace_id: "w1".to_owned(),
        script_id: ScriptId::try_from(script_id.to_owned()).expect("合法 ID"),
        state,
        exit_code: None,
        started_at: Some(now()),
        finished_at: None,
        idempotency_key: None,
    }
}

fn ready(scripts: Vec<ManagedScriptEntry>) -> ScriptsState {
    let mut state = ScriptsState::default();
    state.begin_list(Some("desktop-rpc-1".to_owned()));
    assert!(state.apply_listing("desktop-rpc-1", &listing(scripts)));
    state
}

/// 高风险必须逐次确认：确认前不产生任何副作用。
#[test]
fn high_risk_start_requires_confirmation_first() {
    let mut state = ready(vec![entry("risky", ScriptRiskLevel::High)]);
    assert_eq!(
        state.request_start(0, now()),
        StartDecision::NeedsConfirm,
        "高风险不得直接启动"
    );
    assert!(state.entries[0].run.is_none(), "确认前不得落乐观态");
    let (title, detail) = state.confirm_copy().expect("必须给出确认文案");
    assert!(
        title.contains("脚本 risky"),
        "确认标题必须含脚本名：{title}"
    );
    assert!(detail.contains("高"), "确认文案必须含风险等级：{detail}");
    assert!(detail.contains("cargo"), "确认文案必须含实际命令：{detail}");

    let script_id = state.confirm_start(now()).expect("确认后应启动");
    assert_eq!(script_id, "risky");
    assert!(state.entries[0].run.is_some());
    assert!(state.confirm.is_none());
}

/// 低风险直接启动并落乐观态；已在运行时不重复启动。
#[test]
fn low_risk_start_is_immediate_and_not_repeated() {
    let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
    assert_eq!(
        state.request_start(0, now()),
        StartDecision::Start {
            script_id: "dev".to_owned()
        }
    );
    let run = state.entries[0].run.clone().expect("乐观态");
    assert!(run.optimistic);
    assert_eq!(run.state, ScriptRunState::Running);
    assert!(run.run_id.is_empty(), "乐观态不得伪造 run_id");

    assert_eq!(state.request_start(0, now()), StartDecision::AlreadyRunning);
}

/// 事件到达后覆盖乐观态，并带上真实退出码与耗时。
#[test]
fn lifecycle_event_overrides_optimistic_run() {
    let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
    state.request_start(0, now());

    let mut run = snapshot("dev", ScriptRunState::Exited);
    run.exit_code = Some(0);
    run.finished_at = Some(now() + chrono::Duration::milliseconds(2_500));
    let event = ScriptLifecycleEvent {
        phase: ScriptLifecyclePhase::Exited,
        run,
        occurred_at: now(),
    };
    assert!(state.apply_event(&event));
    let view = state.entries[0].run.clone().expect("运行态");
    assert!(!view.optimistic, "事件必须覆盖乐观态");
    assert_eq!(view.exit_code, Some(0));
    assert_eq!(view.duration_ms(), Some(2_500));
    assert_eq!(
        ScriptsState::run_details(&state.entries[0]),
        vec!["退出码 0".to_owned(), "耗时 2.5 s".to_owned()]
    );
}

/// 运行中不给耗时、不给退出码（不得凭空补值）。
#[test]
fn running_state_has_no_exit_code_or_duration() {
    let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
    state.apply_run(&snapshot("dev", ScriptRunState::Running));
    let view = state.entries[0].run.clone().expect("运行态");
    assert_eq!(view.exit_code, None);
    assert_eq!(view.duration_ms(), None);
    assert_eq!(
        ScriptsState::run_details(&state.entries[0]),
        Vec::<String>::new()
    );
}

/// 温和停止直接落 Stopping；强制停止必须先确认并解释后果。
#[test]
fn stop_paths_distinguish_gentle_and_forced() {
    let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
    state.apply_run(&snapshot("dev", ScriptRunState::Running));

    assert_eq!(
        state.request_stop(0),
        StopDecision::Stop {
            run_id: "run-1".to_owned()
        }
    );
    assert_eq!(
        state.entries[0].run.as_ref().map(|run| run.state),
        Some(ScriptRunState::Stopping)
    );

    state.apply_run(&snapshot("dev", ScriptRunState::Running));
    assert_eq!(state.request_force_stop(0), StopDecision::NeedsConfirm);
    let (title, detail) = state.confirm_copy().expect("强制停止要确认");
    assert!(title.contains("强制停止"));
    assert!(detail.contains("进程树"), "必须说明后果：{detail}");
    assert_eq!(state.confirm_force_stop().as_deref(), Some("run-1"));
    assert_eq!(
        state.entries[0].run.as_ref().map(|run| run.state),
        Some(ScriptRunState::Stopping)
    );
}

/// 没有运行 ID 时不得伪造停止请求。
#[test]
fn optimistic_run_without_id_cannot_be_stopped() {
    let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
    state.request_start(0, now());
    assert_eq!(state.request_stop(0), StopDecision::NotRunning);
}

/// 清单陈旧响应丢弃；刷新保留正在跑的运行态。
#[test]
fn stale_listing_is_dropped_and_runs_survive_refresh() {
    let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
    state.apply_run(&snapshot("dev", ScriptRunState::Running));

    state.begin_list(Some("desktop-rpc-2".to_owned()));
    assert!(
        !state.apply_listing("desktop-rpc-1", &listing(vec![])),
        "旧清单必须丢弃"
    );
    assert_eq!(state.entries.len(), 1, "旧响应不得清空清单");

    assert!(state.apply_listing(
        "desktop-rpc-2",
        &listing(vec![entry("dev", ScriptRiskLevel::Medium)])
    ));
    let run = state.entries[0].run.clone().expect("刷新后运行态应保留");
    assert_eq!(run.state, ScriptRunState::Running);
    assert_eq!(state.entries[0].risk(), ScriptRiskLevel::Medium);
}

/// 详情：有运行 ID 才发起查询；令牌必须是 **RPC request_id**（不是 run_id）。
#[test]
fn detail_requests_only_with_run_and_uses_request_id_as_token() {
    let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
    // 尚未运行：只打开面板，不发请求。
    assert_eq!(state.open_detail(0), None);
    assert!(state.detail.is_some());
    assert_eq!(
        state
            .detail
            .as_ref()
            .and_then(|detail| detail.token.clone()),
        None,
        "打开面板本身不得伪造令牌"
    );
    state.close_detail();

    state.apply_run(&snapshot("dev", ScriptRunState::Running));
    assert_eq!(state.open_detail(0).as_deref(), Some("run-1"));
    state.set_inspect_token("desktop-rpc-7".to_owned());

    let mut exited = snapshot("dev", ScriptRunState::Exited);
    exited.exit_code = Some(0);
    exited.finished_at = Some(now() + chrono::Duration::milliseconds(900));

    // 用 run_id 当令牌必须**不**匹配（这正是旧实现的缺陷）。
    assert!(
        !state.apply_inspected("run-1", &exited),
        "run_id 不是请求令牌"
    );
    assert!(
        !state.apply_inspected("desktop-rpc-other", &exited),
        "其他请求 ID 必须丢弃"
    );
    assert!(state.apply_inspected("desktop-rpc-7", &exited));
    assert_eq!(
        state.detail_run().and_then(|snapshot| snapshot.exit_code),
        Some(0),
        "详情必须使用服务端快照"
    );
    assert_eq!(
        state.entries[0].run.as_ref().and_then(|run| run.exit_code),
        Some(0),
        "详情快照同时刷新列表运行态"
    );
}

/// 同一个 run 的旧请求晚到，不得覆盖更新的详情快照。
#[test]
fn late_inspect_response_for_same_run_is_dropped() {
    let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
    state.apply_run(&snapshot("dev", ScriptRunState::Running));
    assert_eq!(state.open_detail(0).as_deref(), Some("run-1"));

    state.set_inspect_token("desktop-rpc-new".to_owned());
    let mut newer = snapshot("dev", ScriptRunState::Exited);
    newer.exit_code = Some(0);
    newer.finished_at = Some(now() + chrono::Duration::milliseconds(500));
    assert!(state.apply_inspected("desktop-rpc-new", &newer));

    let mut older = snapshot("dev", ScriptRunState::Running);
    older.exit_code = None;
    older.finished_at = None;
    assert!(
        !state.apply_inspected("desktop-rpc-old", &older),
        "同 run 的旧请求晚到必须丢弃"
    );
    assert_eq!(
        state.detail_run().and_then(|snapshot| snapshot.exit_code),
        Some(0),
        "详情必须保持新快照"
    );
}

/// 详情失败：陈旧失败不覆盖新代号，且错误可见。
#[test]
fn detail_failure_is_bound_to_its_token() {
    let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
    state.apply_run(&snapshot("dev", ScriptRunState::Running));
    assert_eq!(state.open_detail(0).as_deref(), Some("run-1"));
    state.set_inspect_token("desktop-rpc-8".to_owned());

    assert!(!state.fail_inspected(
        Some("desktop-rpc-old"),
        "旧错误".to_owned(),
        "重试".to_owned()
    ));
    assert!(
        state
            .detail
            .as_ref()
            .is_some_and(|detail| detail.error.is_none())
    );

    assert!(state.fail_inspected(
        Some("desktop-rpc-8"),
        "读取失败".to_owned(),
        "重试一次".to_owned()
    ));
    assert!(
        state
            .detail
            .as_ref()
            .and_then(|detail| detail.error.as_ref())
            .is_some_and(|(summary, _)| summary.contains("读取失败"))
    );
}

/// UI 生成的脚本行/详情错误带结构化来源：切换语言后就地重渲染，外部原文保留。
#[test]
fn script_errors_relocalize_from_structured_sources() {
    use crate::i18n::text::shell::{INVALID_SCRIPT_ID, SCRIPT_WORKSPACE_MISSING};
    use crate::i18n::{LocalizedErrorText, LocalizedSource, set_runtime_locale};

    set_runtime_locale("zh-CN");
    let mut state = ready(vec![entry("dev", ScriptRiskLevel::Low)]);
    state.request_start(0, now());
    state.mark_failed_source(
        "dev",
        LocalizedSource::from_localized(SCRIPT_WORKSPACE_MISSING),
    );
    assert_eq!(
        state.entries[0].last_error.as_deref(),
        Some(SCRIPT_WORKSPACE_MISSING.text())
    );

    state.apply_run(&snapshot("dev", ScriptRunState::Running));
    assert!(
        state.entries[0].last_error.is_none(),
        "新运行快照覆盖旧错误"
    );
    state.mark_failed_source(
        "dev",
        LocalizedSource::from_localized(SCRIPT_WORKSPACE_MISSING),
    );
    assert_eq!(state.open_detail(0).as_deref(), Some("run-1"));
    state.set_inspect_token("desktop-rpc-i18n".to_owned());
    assert!(state.fail_inspected_source(
        Some("desktop-rpc-i18n"),
        LocalizedErrorText::from_strs(SCRIPT_WORKSPACE_MISSING, INVALID_SCRIPT_ID),
    ));

    set_runtime_locale("en-US");
    state.relocalize();
    let en_summary = crate::i18n::lookup_str("en-US", "legacy.shell.script_workspace_missing")
        .expect("英文脚本错误");
    let en_hint =
        crate::i18n::lookup_str("en-US", "legacy.shell.invalid_script_id").expect("英文脚本建议");
    assert_eq!(state.entries[0].last_error.as_deref(), Some(en_summary));
    let (detail_summary, detail_remediation) = state
        .detail
        .as_ref()
        .and_then(|detail| detail.error.as_ref())
        .expect("详情错误保留");
    assert_eq!(detail_summary, en_summary);
    assert_eq!(detail_remediation, en_hint);
    assert!(
        !en_summary
            .chars()
            .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}')),
        "en-US 脚本错误不得残留中文：{en_summary}"
    );

    set_runtime_locale("zh-TW");
    state.relocalize();
    let tw_summary = crate::i18n::lookup_str("zh-TW", "legacy.shell.script_workspace_missing")
        .expect("繁体脚本错误");
    assert_eq!(state.entries[0].last_error.as_deref(), Some(tw_summary));
    assert!(
        !tw_summary.contains("工作区"),
        "zh-TW 脚本错误不得残留简体：{tw_summary}"
    );
    assert_eq!(
        state
            .detail
            .as_ref()
            .and_then(|detail| detail.error.as_ref())
            .map(|(summary, _)| summary.as_str()),
        Some(tw_summary)
    );

    // 外部原始摘要不带来源：切换语言后逐字保留。
    set_runtime_locale("en-US");
    state.mark_failed("dev", "外部脚本失败".to_owned());
    state.relocalize();
    assert_eq!(state.entries[0].last_error.as_deref(), Some("外部脚本失败"));
    set_runtime_locale("zh-CN");
}

/// 空态区分：无脚本 / 能力缺失 / 权限不足。
#[test]
fn empty_states_are_actionable_and_distinct() {
    let mut state = ready(vec![]);
    let empty = state.empty_state().expect("无脚本要有空态");
    assert!(empty.title.contains("没有受管脚本"));
    assert!(
        empty
            .remediation
            .as_deref()
            .is_some_and(|text| text.contains("paseo.json")),
        "必须说明在哪配置"
    );

    state.load = ScriptsLoadState::Denied {
        summary: "需要执行权限".to_owned(),
        remediation: "把会话权限提升到「执行」后重试".to_owned(),
    };
    let empty = state.empty_state().expect("权限不足要有空态");
    assert!(empty.is_error);
    assert!(empty.title.contains("权限不足"));

    state.load = ScriptsLoadState::Unavailable {
        summary: "未协商 managed_scripts".to_owned(),
        remediation: "声明能力位后重试".to_owned(),
    };
    let empty = state.empty_state().expect("能力缺失要有降级空态");
    assert!(!empty.is_error);
    assert!(empty.title.contains("未开启脚本能力"));
}

/// 相位与快照状态映射一一对应。
#[test]
fn lifecycle_phases_map_to_run_states() {
    assert_eq!(
        phase_of(ScriptLifecyclePhase::Started),
        Some(ScriptRunState::Running)
    );
    assert_eq!(
        phase_of(ScriptLifecyclePhase::Stopped),
        Some(ScriptRunState::Cancelled)
    );
    assert_eq!(
        phase_of(ScriptLifecyclePhase::Failed),
        Some(ScriptRunState::Failed)
    );
}

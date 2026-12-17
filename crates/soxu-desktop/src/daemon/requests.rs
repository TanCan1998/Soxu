//! UI → 后台的请求通道契约（Soxu #306）。
//!
//! 语义边界：
//! - **非阻塞**：渲染线程只 `try_send` 命令并立即拿回 `request_id`，绝不 `block_on`；
//! - **单读循环**：请求响应与事件帧、追平响应共用后台线程的同一条 WS 读循环，
//!   按 `request_id` 精确关联，不额外开 socket、不另起线程；
//! - **不悬空**：断线、连接关闭、命令通道拒收、绝对超时都会为每个在途请求产出
//!   一次明确结局，UI 侧据此显示可执行 Toast（`summary_zh` + `remediation_zh`）。
//!
//! 本模块只承载纯数据与常量，不持有线程、不包含 I/O。

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::i18n::wave_f1_text as copy;
use soxu_protocol::{ActionableError, ErrorCode, RpcResponse, RpcResultData};

/// 桌面 UI 请求 ID 前缀（与追平内部请求 `desktop-catchup-*` 明确区分）。
pub const DESKTOP_REQUEST_PREFIX: &str = "desktop-rpc-";

/// 单个在途请求的绝对等待上限（超过即判定为传输失败，不无限等待）。
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// 单帧写入（把请求帧推入 WS）的等待上限。
pub const REQUEST_SEND_TIMEOUT: Duration = Duration::from_secs(5);

/// 一次性请求 ID 生成器（进程内单调递增，测试可确定性断言前缀）。
#[derive(Debug, Default)]
pub struct RequestIdGenerator {
    next: AtomicU64,
}

impl RequestIdGenerator {
    /// 生成下一个请求 ID。
    pub fn next_id(&self) -> String {
        let seq = self.next.fetch_add(1, Ordering::Relaxed).saturating_add(1);
        format!("{DESKTOP_REQUEST_PREFIX}{seq}")
    }
}

/// 一个请求的最终结局。
#[derive(Clone, Debug, PartialEq)]
pub enum RequestOutcome {
    /// 守护进程成功返回结果载荷。
    Ok(Box<RpcResultData>),
    /// 副连接握手快照已与主连接游标对齐，沿用主连接的状态与能力。
    SnapshotReconciled {
        snapshot: std::sync::Arc<soxu_protocol::StateSnapshot>,
        status: Box<super::status::DaemonStatus>,
        snapshot_floor_seq: u64,
    },
    /// 守护进程返回可执行错误（三要素中文文案）；外部原文逐字保留。
    Failed(Box<ActionableError>),
    /// 传输层失败（外部/原始错误体）；`code` 固定为传输类错误码。
    Transport(Box<ActionableError>),
    /// 桌面端 UI 生成的传输层失败（带显式结构化来源，可随语言重渲染）。
    TransportLocalized(Box<UiTransportError>),
    /// 桌面端 UI 生成的可执行失败（如服务端拒绝但缺错误体：结构化来源，随语言重渲染）。
    FailedLocalized(Box<UiTransportError>),
}

/// 桌面端本地生成的传输错误：协议三要素的显式来源与当前渲染缓存。
#[derive(Clone, Debug, PartialEq)]
pub struct UiTransportError {
    /// 当前语言渲染的协议错误体（保留 code/diagnostic）。
    pub error: ActionableError,
    /// 摘要结构化来源。
    pub summary: crate::i18n::LocalizedSource,
    /// 影响范围结构化来源。
    pub impact: crate::i18n::LocalizedSource,
    /// 修复建议结构化来源。
    pub remediation: crate::i18n::LocalizedSource,
}

impl UiTransportError {
    /// 由结构化三要素构造。
    pub fn new(
        summary: crate::i18n::LocalizedSource,
        impact: crate::i18n::LocalizedSource,
        remediation: crate::i18n::LocalizedSource,
    ) -> Self {
        let error = ActionableError::new(
            ErrorCode::InternalError,
            summary.render(),
            impact.render(),
            remediation.render(),
        );
        Self {
            error,
            summary,
            impact,
            remediation,
        }
    }

    /// 在当前语言下重新渲染完整协议错误体。
    pub fn current_error(&self) -> ActionableError {
        let mut error = self.error.clone();
        error.summary_zh = self.summary.render();
        error.impact_scope_zh = self.impact.render();
        error.remediation_zh = self.remediation.render();
        error
    }
}

impl RequestOutcome {
    /// 由守护进程响应构造结局：`ok=false` 且缺错误体时补默认文案，绝不产生空错误。
    pub fn from_response(response: RpcResponse) -> Self {
        if response.ok {
            return response
                .result
                .map_or_else(missing_result_outcome, |result| Self::Ok(Box::new(result)));
        }
        match response.error {
            Some(error) => Self::Failed(Box::new(error)),
            None => failed_localized_outcome(),
        }
    }

    /// 是否为成功结局。
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok(_) | Self::SnapshotReconciled { .. })
    }

    /// 用于 Toast 的错误体（成功为 `None`）。
    pub fn error(&self) -> Option<&ActionableError> {
        match self {
            Self::Ok(_) | Self::SnapshotReconciled { .. } => None,
            Self::Failed(error) | Self::Transport(error) => Some(error),
            Self::TransportLocalized(info) | Self::FailedLocalized(info) => Some(&info.error),
        }
    }
}

/// 传输层失败的统一文案构造器。
pub fn transport_error(
    summary: impl Into<String>,
    remediation: impl Into<String>,
) -> ActionableError {
    ActionableError::new(
        ErrorCode::InternalError,
        summary,
        copy::daemon::NOT_APPLIED_DETAIL,
        remediation,
    )
}

#[allow(dead_code)]
fn missing_result_error() -> ActionableError {
    transport_error(
        copy::daemon::MISSING_PAYLOAD,
        copy::daemon::RETRY_WITH_REQUEST_ID,
    )
}

/// 未连接时拒绝请求的可执行错误。
pub fn not_connected_error() -> ActionableError {
    transport_error(
        copy::daemon::NOT_CONNECTED,
        copy::daemon::NOT_CONNECTED_REMEDIATION,
    )
}

/// 断线导致在途请求失败的可执行错误。
pub fn disconnected_error(reason: &str) -> ActionableError {
    transport_error(
        copy::daemon::transport_interrupted(reason),
        copy::daemon::TRANSPORT_REMEDIATION,
    )
}

/// 请求超时的可执行错误。
pub fn timeout_error() -> ActionableError {
    transport_error(
        copy::daemon::TIMEOUT_SUMMARY,
        copy::daemon::TIMEOUT_REMEDIATION,
    )
}

/// 连接正忙于追平事件时无法插入新请求的可执行错误。
///
/// 追平分页与 UI 请求共用同一条读循环，若在追平期间插入写帧会与分页响应交错，
/// 因此以明确错误结案，**不因为一次新建/查询请求而整条重连**。
pub fn busy_error() -> ActionableError {
    transport_error(
        copy::daemon::CATCH_UP_BUSY,
        copy::daemon::CATCH_UP_BUSY_REMEDIATION,
    )
}

/// UI 生成的传输错误 outcome（摘要/修复建议走显式结构化来源）。
pub fn transport_outcome(
    summary: crate::i18n::LocalizedSource,
    remediation: crate::i18n::LocalizedSource,
) -> RequestOutcome {
    let impact = crate::i18n::LocalizedSource::from_localized(copy::daemon::NOT_APPLIED_DETAIL);
    RequestOutcome::TransportLocalized(Box::new(UiTransportError::new(
        summary,
        impact,
        remediation,
    )))
}

fn ui_constant_outcome(
    summary: crate::i18n::LocalizedStr,
    remediation: crate::i18n::LocalizedStr,
) -> RequestOutcome {
    transport_outcome(
        crate::i18n::LocalizedSource::from_localized(summary),
        crate::i18n::LocalizedSource::from_localized(remediation),
    )
}

fn missing_result_outcome() -> RequestOutcome {
    ui_constant_outcome(
        copy::daemon::MISSING_PAYLOAD,
        copy::daemon::RETRY_WITH_REQUEST_ID,
    )
}

/// 服务端 `ok=false` 但缺错误体：UI 兜底文案也必须带显式来源，切换语言就地重渲染。
fn failed_localized_outcome() -> RequestOutcome {
    RequestOutcome::FailedLocalized(Box::new(UiTransportError::new(
        crate::i18n::LocalizedSource::from_localized(copy::daemon::REJECTED_WITHOUT_REASON),
        crate::i18n::LocalizedSource::from_localized(copy::daemon::NOT_APPLIED),
        crate::i18n::LocalizedSource::from_localized(copy::daemon::RETRY_WITH_REQUEST_ID),
    )))
}

/// 未连接时拒绝请求的 UI 结构化 outcome。
pub fn not_connected_outcome() -> RequestOutcome {
    ui_constant_outcome(
        copy::daemon::NOT_CONNECTED,
        copy::daemon::NOT_CONNECTED_REMEDIATION,
    )
}

/// 断线导致在途请求失败的 UI 结构化 outcome（reason 保持原始实参）。
pub fn disconnected_outcome(reason: &str) -> RequestOutcome {
    transport_outcome(
        copy::daemon::transport_interrupted_source(reason.to_owned()),
        crate::i18n::LocalizedSource::from_localized(copy::daemon::TRANSPORT_REMEDIATION),
    )
}

/// 断线原因本身为 UI 结构化文案时，模板与原因一起按当前语言重渲染。
pub fn disconnected_outcome_source(reason: crate::i18n::LocalizedSource) -> RequestOutcome {
    transport_outcome(
        copy::daemon::transport_interrupted_ui_source(reason),
        crate::i18n::LocalizedSource::from_localized(copy::daemon::TRANSPORT_REMEDIATION),
    )
}

/// 请求超时的 UI 结构化 outcome。
pub fn timeout_outcome() -> RequestOutcome {
    ui_constant_outcome(
        copy::daemon::TIMEOUT_SUMMARY,
        copy::daemon::TIMEOUT_REMEDIATION,
    )
}

/// 连接追平繁忙的 UI 结构化 outcome。
pub fn busy_outcome() -> RequestOutcome {
    ui_constant_outcome(
        copy::daemon::CATCH_UP_BUSY,
        copy::daemon::CATCH_UP_BUSY_REMEDIATION,
    )
}

/// 请求序列化失败的 UI 结构化 outcome（底层错误保持原始实参）。
pub fn request_serialize_failed_outcome(error: impl std::fmt::Display) -> RequestOutcome {
    transport_outcome(
        copy::daemon::request_serialize_failed_source(error.to_string()),
        crate::i18n::LocalizedSource::from_localized(copy::daemon::LOCAL_ERROR_HINT),
    )
}

/// 快照刷新失败的 UI 结构化 outcome（摘要为 UI 词典项，保持主连接建议）。
pub fn snapshot_refresh_outcome(summary: crate::i18n::LocalizedStr) -> RequestOutcome {
    transport_outcome(
        crate::i18n::LocalizedSource::from_localized(summary),
        crate::i18n::LocalizedSource::from_localized(copy::daemon::SNAPSHOT_KEEP_CONNECTION),
    )
}

/// UI 侧提交请求的即时失败原因（保持 locale-neutral，展示时再按当前语言渲染）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestErrorKind {
    /// 后台命令通道已满。
    ChannelFull,
    /// 后台线程已退出 / 通道关闭。
    ThreadClosed,
}

/// UI 侧提交请求的即时失败（命令未能进入后台线程）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequestError {
    kind: RequestErrorKind,
}

impl RequestError {
    /// 后台命令通道已满。
    pub fn channel_full() -> Self {
        Self {
            kind: RequestErrorKind::ChannelFull,
        }
    }

    /// 后台线程已退出。
    pub fn thread_closed() -> Self {
        Self {
            kind: RequestErrorKind::ThreadClosed,
        }
    }

    /// 失败原因（按当前界面语言渲染）。
    pub fn message(&self) -> String {
        match self.kind {
            RequestErrorKind::ChannelFull => copy::daemon::COMMAND_CHANNEL_FULL.to_owned(),
            RequestErrorKind::ThreadClosed => copy::daemon::NOT_CONNECTED.to_owned(),
        }
    }

    /// 面向用户的错误摘要结构化来源（消息类别为 UI 词典项）。
    pub fn summary_source(&self) -> crate::i18n::LocalizedSource {
        let message = match self.kind {
            RequestErrorKind::ChannelFull => copy::daemon::COMMAND_CHANNEL_FULL,
            RequestErrorKind::ThreadClosed => copy::daemon::NOT_CONNECTED,
        };
        crate::i18n::LocalizedSource::new("legacy.daemon.f.busy_unreachable")
            .with_ui_str("message", message)
    }

    /// 面向用户的修复建议结构化来源。
    pub fn remediation_source(&self) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::from_localized(copy::daemon::BUSY_REMEDIATION)
    }

    /// 面向用户的可执行错误（按当前界面语言渲染）。
    pub fn actionable(&self) -> ActionableError {
        transport_error(
            self.summary_source().render(),
            self.remediation_source().render(),
        )
    }
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message())
    }
}

impl std::error::Error for RequestError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_ids_are_prefixed_and_monotonic() {
        let generator = RequestIdGenerator::default();
        let first = generator.next_id();
        let second = generator.next_id();
        assert!(first.starts_with(DESKTOP_REQUEST_PREFIX));
        assert_ne!(first, second);
        assert!(second.ends_with('2'), "序号必须单调递增：{second}");
        assert!(!first.contains("catchup"), "不得与追平请求 ID 混淆");
    }

    #[test]
    fn ok_response_without_payload_never_yields_empty_success() {
        let outcome =
            RequestOutcome::from_response(RpcResponse::ok("desktop-rpc-1", RpcResultData::Ack));
        assert!(outcome.is_ok());

        let empty = RequestOutcome::from_response(RpcResponse {
            request_id: "desktop-rpc-2".to_owned(),
            ok: true,
            result: None,
            error: None,
        });
        let error = empty.error().expect("缺载荷必须给出错误");
        assert!(!error.summary_zh.is_empty());
        assert!(!error.remediation_zh.is_empty());
    }

    #[test]
    fn failed_response_without_error_body_gets_default_copy() {
        let outcome = RequestOutcome::from_response(RpcResponse {
            request_id: "desktop-rpc-3".to_owned(),
            ok: false,
            result: None,
            error: None,
        });
        let error = outcome.error().expect("拒绝必须有错误体");
        assert!(!error.summary_zh.is_empty());
        assert!(!error.remediation_zh.is_empty());
        assert!(!error.impact_scope_zh.is_empty());
    }

    #[test]
    fn daemon_error_is_preserved_verbatim() {
        let original = ActionableError::new(
            ErrorCode::ValidationFailed,
            "标题过长",
            "会话未创建",
            "把标题缩短到 72 字以内后重试",
        );
        let outcome =
            RequestOutcome::from_response(RpcResponse::err("desktop-rpc-4", original.clone()));
        assert_eq!(outcome.error(), Some(&original));
    }

    #[test]
    fn request_error_renders_in_current_locale_without_prebaked_chinese() {
        crate::i18n::set_runtime_locale("zh-CN");
        assert_eq!(
            RequestError::channel_full().to_string(),
            crate::i18n::lookup_str("zh-CN", "legacy.daemon.command_channel_full")
                .expect("测试文案 key 必须存在")
        );
        crate::i18n::set_runtime_locale("en-US");
        let english = RequestError::channel_full();
        assert_eq!(
            english.to_string(),
            crate::i18n::lookup_str("en-US", "legacy.daemon.command_channel_full")
                .expect("测试文案 key 必须存在")
        );
        let actionable = english.actionable();
        for text in [
            actionable.summary_zh.as_str(),
            actionable.remediation_zh.as_str(),
            actionable.impact_scope_zh.as_str(),
        ] {
            assert!(
                !text.chars().any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}')),
                "en-US RequestError 不得残留中文：{text}"
            );
        }
        crate::i18n::set_runtime_locale("zh-TW");
        assert!(
            RequestError::channel_full()
                .to_string()
                .contains("命令通道已滿")
        );
        crate::i18n::set_runtime_locale("zh-CN");
    }

    #[test]
    fn shared_worker_locale_drives_from_response_until_unbound() {
        let handle = std::sync::Arc::new(crate::i18n::SharedLocale::new("en-US"));
        let guard = crate::i18n::bind_worker_locale(handle.clone());
        let empty = RequestOutcome::from_response(RpcResponse {
            request_id: "desktop-rpc-shared".to_owned(),
            ok: true,
            result: None,
            error: None,
        });
        let error = empty.error().expect("缺载荷必须给出错误");
        assert_eq!(
            error.summary_zh,
            crate::i18n::lookup_str("en-US", "legacy.daemon.missing_payload")
                .expect("测试文案 key 必须存在")
        );
        assert_eq!(
            error.remediation_zh,
            crate::i18n::lookup_str("en-US", "legacy.shell.unexpected_rpc_hint")
                .expect("测试文案 key 必须存在")
        );
        assert!(
            !error
                .summary_zh
                .chars()
                .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}')),
            "en-US 共享语言下不得产出中文：{}",
            error.summary_zh
        );
        handle.set("zh-TW");
        let empty = RequestOutcome::from_response(RpcResponse {
            request_id: "desktop-rpc-shared-2".to_owned(),
            ok: false,
            result: None,
            error: None,
        });
        let error = empty.error().expect("拒绝必须有错误体");
        assert_eq!(
            error.summary_zh,
            crate::i18n::lookup_str("zh-TW", "legacy.daemon.rejected_without_reason")
                .expect("测试文案 key 必须存在")
        );
        drop(guard);
    }

    #[test]
    fn transport_errors_always_carry_remediation() {
        for error in [
            not_connected_error(),
            disconnected_error("守护进程关闭了连接"),
            timeout_error(),
            missing_result_error(),
        ] {
            assert!(!error.summary_zh.is_empty());
            assert!(!error.remediation_zh.is_empty());
            assert!(!error.impact_scope_zh.is_empty());
        }
    }

    #[test]
    fn disconnected_outcome_relocalizes_ui_reason_and_preserves_external() {
        use crate::i18n::{LocalizedSource, lookup_str, set_runtime_locale};

        set_runtime_locale("zh-CN");
        let outcome = disconnected_outcome_source(LocalizedSource::from_localized(
            copy::daemon::SNAPSHOT_STALE,
        ));
        let RequestOutcome::TransportLocalized(info) = outcome else {
            panic!("UI 断线原因必须保持结构化传输失败");
        };
        set_runtime_locale("en-US");
        let error = info.current_error();
        let expected_en = copy::daemon::transport_interrupted_ui_source(LocalizedSource::new(
            "legacy.daemon.snapshot_stale",
        ))
        .render();
        assert_eq!(error.summary_zh, expected_en);
        assert!(
            error.summary_zh.contains(
                lookup_str("en-US", "legacy.daemon.snapshot_stale").expect("英文断线原因")
            )
        );
        assert!(
            !error
                .summary_zh
                .chars()
                .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}')),
            "en-US 断线原因不得残留中文：{}",
            error.summary_zh
        );
        set_runtime_locale("zh-TW");
        let error = info.current_error();
        assert!(
            error.summary_zh.contains(
                lookup_str("zh-TW", "legacy.daemon.snapshot_stale").expect("繁体断线原因")
            )
        );
        assert!(!error.summary_zh.contains("主连接已收到更新"));
        set_runtime_locale("en-US");
        let external = disconnected_outcome("外部关闭原因");
        let RequestOutcome::TransportLocalized(info) = external else {
            panic!("外部断线原因仍走带模板的结构化传输失败");
        };
        let error = info.current_error();
        assert_eq!(
            error.summary_zh,
            copy::daemon::transport_interrupted_source("外部关闭原因").render()
        );
        assert!(
            error.summary_zh.contains("外部关闭原因"),
            "外部断线原因必须逐字保留"
        );
        set_runtime_locale("zh-CN");
    }
}

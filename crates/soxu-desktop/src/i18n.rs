//! 最小可扩展 i18n 骨架：强类型 `MsgKey` + 语言注册表，中文（zh-CN）默认。
//!
//! 设计约束（任务书 #124 / `pages/07-settings-fonts-and-motion.md` §2.2 分区 1）：
//! - **不引入 i18n 框架依赖**：静态表 + 运行时注册足够 M4 骨架使用；
//! - **三语同源**：`zh-CN` / `zh-TW` / `en-US` 由
//!   `design-system/soxu/i18n/*.json` 经 `node scripts/sync-i18n.mjs --write` 编译为
//!   [`generated`] 子模块，禁止手工编辑生成文件；
//! - **可扩展**：新 locale 通过 [`I18n::register_locale`] 热注册（对齐偏好 Schema 的
//!   `registerLocalePack` 语义），key 缺失时逐级回落 zh-CN；
//! - 默认语言 `zh-CN`（偏好 Schema `locale` 默认值）。
//!
//! 后续接 `preferences.json` 持久化时，仅需把 [`LOCALE_DEFAULT`] 换成用户偏好读取。

#[allow(clippy::large_const_arrays)]
#[path = "i18n_generated.rs"]
mod generated;

pub use generated::MsgKey;

use std::cell::RefCell;
use std::fmt;
use std::ops::Deref;
use std::sync::{Arc, RwLock};

use gpui::{ElementId, IntoElement};

thread_local! {
    static ACTIVE_LOCALE: RefCell<String> = RefCell::new(LOCALE_DEFAULT.to_owned());
    /// 后台 worker 线程绑定的共享语言句柄；UI 线程为 `None`，仍用线程本地语言。
    static WORKER_LOCALE: RefCell<Option<Arc<SharedLocale>>> = const { RefCell::new(None) };
}

/// UI 与后台守护进程 worker 之间共享的当前界面语言。
///
/// 仅后台线程读取；每个连接持有独立句柄，避免测试或多窗口间相互污染。
#[derive(Debug)]
pub struct SharedLocale {
    code: RwLock<String>,
}

impl SharedLocale {
    /// 用初始语言创建共享句柄。
    pub fn new(locale: impl Into<String>) -> Self {
        Self {
            code: RwLock::new(locale.into()),
        }
    }

    /// 读取当前语言（读锁中毒时仍取回内容）。
    pub fn get(&self) -> String {
        self.code
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// 更新当前语言。
    pub fn set(&self, locale: &str) {
        *self
            .code
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = locale.to_owned();
    }
}

/// 在给定线程绑定共享语言句柄，并返回退出时恢复原绑定的守卫。
pub(crate) fn bind_worker_locale(handle: Arc<SharedLocale>) -> WorkerLocaleGuard {
    let previous = WORKER_LOCALE.with(|slot| slot.borrow_mut().replace(handle));
    WorkerLocaleGuard { previous }
}

/// 后台 worker 线程语言绑定守卫。
pub(crate) struct WorkerLocaleGuard {
    previous: Option<Arc<SharedLocale>>,
}

impl Drop for WorkerLocaleGuard {
    fn drop(&mut self) {
        WORKER_LOCALE.with(|slot| {
            *slot.borrow_mut() = self.previous.take();
        });
    }
}

fn effective_locale() -> String {
    if let Some(handle) = WORKER_LOCALE.with(|slot| slot.borrow().clone()) {
        return handle.get();
    }
    ACTIVE_LOCALE.with(|cell| {
        let locale = cell.borrow();
        if locale.is_empty() {
            LOCALE_DEFAULT.to_owned()
        } else {
            locale.clone()
        }
    })
}

/// 设置线程级当前界面语言（由 [`I18n::set_locale`] 同步）。
pub fn set_runtime_locale(locale: &str) {
    ACTIVE_LOCALE.with(|cell| {
        *cell.borrow_mut() = locale.to_owned();
    });
}

/// 读取当前界面语言（后台 worker 线程优先读取共享句柄）。
pub fn runtime_locale() -> String {
    effective_locale()
}

/// 按当前界面语言查词；缺失时回落 zh-CN，再缺失返回 key。
pub fn tr(key: &'static str) -> &'static str {
    let active = effective_locale();
    generated::lookup_str(&active, key)
        .or_else(|| generated::lookup_str(LOCALE_DEFAULT, key))
        .unwrap_or(key)
}

/// 按当前界面语言插值；支持 `{name}`、`{name:spec}` 与按顺序的 `{}`。
pub fn tf(key: &'static str, args: &[(&str, String)]) -> String {
    let template = tr(key);
    let mut rendered = String::with_capacity(template.len());
    let mut rest = template;
    let mut positional = 0usize;
    while let Some(open) = rest.find('{') {
        rendered.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let token = &after[..close];
                let name = token.split(':').next().unwrap_or("");
                let value = if name.is_empty() {
                    let found = args
                        .iter()
                        .filter(|entry| entry.0.is_empty())
                        .nth(positional)
                        .map(|entry| entry.1.as_str());
                    positional += 1;
                    found
                } else {
                    args.iter()
                        .find(|entry| entry.0 == name)
                        .map(|entry| entry.1.as_str())
                };
                match value {
                    Some(value) => rendered.push_str(value),
                    None => {
                        rendered.push('{');
                        rendered.push_str(token);
                        rendered.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                rendered.push('{');
                rest = after;
            }
        }
    }
    rendered.push_str(rest);
    rendered
}

/// 本地化模板实参的显式来源。
///
/// 只有明确标记为 [`LocalizedArg::Ui`] 的 UI 生成结构才按当前语言重渲染；
/// 外部协议/用户文本一律使用 [`LocalizedArg::Raw`]，切换语言时逐字保留，绝不参与
/// 词典匹配或二次翻译。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalizedArg {
    /// 外部/协议/用户原始文本（不翻译、不匹配词典）。
    Raw(String),
    /// UI 生成的嵌套结构化文案（渲染时按当前语言递归解析）。
    Ui(Box<LocalizedSource>),
}

impl LocalizedArg {
    /// 按当前界面语言渲染实参（Raw 原样返回，Ui 递归解析）。
    pub fn text(&self) -> String {
        self.render(0)
    }

    fn render(&self, depth: usize) -> String {
        match self {
            Self::Raw(value) => value.clone(),
            Self::Ui(source) => source.render_depth(depth.saturating_add(1)),
        }
    }
}

/// UI 生成的结构化本地化文案：词典键 + 显式来源标记的实参。
///
/// 渲染总是发生在展示/刷新阶段，因此语言切换后按当前 locale 重新求值；
/// 外部实参保持逐字不变，UI 标签与模板分隔符随语言切换。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalizedSource {
    /// 词典键。
    pub key: &'static str,
    /// 占位符实参（空键表示按顺序的 `{}` 实参）。
    pub args: Vec<(String, LocalizedArg)>,
}

impl LocalizedSource {
    /// 无实参的词典键。
    pub fn new(key: &'static str) -> Self {
        Self {
            key,
            args: Vec::new(),
        }
    }

    /// 绑定动态键常量。
    pub fn from_localized(value: LocalizedStr) -> Self {
        Self::new(value.key())
    }

    /// 追加外部/原始文本实参（不参与翻译）。
    pub fn with_raw(mut self, name: &str, value: impl Into<String>) -> Self {
        self.args
            .push((name.to_owned(), LocalizedArg::Raw(value.into())));
        self
    }

    /// 追加显式来源实参（Raw 或 Ui）。
    pub fn with_arg(mut self, name: &str, value: LocalizedArg) -> Self {
        self.args.push((name.to_owned(), value));
        self
    }

    /// 追加 UI 生成的结构化实参（按当前语言递归渲染）。
    pub fn with_ui(mut self, name: &str, source: LocalizedSource) -> Self {
        self.args
            .push((name.to_owned(), LocalizedArg::Ui(Box::new(source))));
        self
    }

    /// 追加 UI 词典键实参（按当前语言解析）。
    pub fn with_ui_str(self, name: &str, value: LocalizedStr) -> Self {
        self.with_ui(name, Self::from_localized(value))
    }

    /// 按当前界面语言重新渲染。
    pub fn render(&self) -> String {
        self.render_depth(0)
    }

    fn render_depth(&self, depth: usize) -> String {
        if depth > MAX_LOCALIZED_SOURCE_DEPTH {
            return self.key.to_owned();
        }
        let pairs: Vec<(&str, String)> = self
            .args
            .iter()
            .map(|(key, value)| (key.as_str(), value.render(depth)))
            .collect();
        tf(self.key, &pairs)
    }
}

/// 可在切换语言时原地重渲染的 UI 生成错误摘要 + 修复建议。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalizedErrorText {
    /// 当前语言摘要。
    pub summary: String,
    /// 当前语言修复建议。
    pub remediation: String,
    /// 摘要结构化来源。
    pub summary_source: LocalizedSource,
    /// 修复建议结构化来源。
    pub remediation_source: LocalizedSource,
}

impl LocalizedErrorText {
    /// 由结构化摘要/修复建议构造并生成当前语言渲染值。
    pub fn new(summary_source: LocalizedSource, remediation_source: LocalizedSource) -> Self {
        let summary = summary_source.render();
        let remediation = remediation_source.render();
        Self {
            summary,
            remediation,
            summary_source,
            remediation_source,
        }
    }

    /// 由 UI 词典键构造。
    pub fn from_strs(summary: LocalizedStr, remediation: LocalizedStr) -> Self {
        Self::new(
            LocalizedSource::from_localized(summary),
            LocalizedSource::from_localized(remediation),
        )
    }

    /// 按当前语言就地重渲染。
    pub fn relocalize(&mut self) {
        self.summary = self.summary_source.render();
        self.remediation = self.remediation_source.render();
    }
}

const MAX_LOCALIZED_SOURCE_DEPTH: usize = 8;

/// 历史兼容入口：不再对任意文本做反向词典/模板猜测。
///
/// 外部/协议文本与用户数据不得经过值匹配翻译；UI 生成的组合文案必须用
/// [`LocalizedSource`] 与显式来源标记重新渲染。
pub fn capture_localized(_value: &str) -> Option<LocalizedSource> {
    None
}

/// 历史兼容入口：不再对任意文本做反向词典/模板猜测，原样返回。
pub fn relocalize_text(value: &str) -> String {
    value.to_owned()
}

/// 历史兼容入口：不再就地反向匹配文本。
pub fn relocalize_owned(_value: &mut String) {}

/// 动态本地化字符串值：`pub const NAME: LocalizedStr = LocalizedStr::new("key");`
/// 每次解析都读取当前界面语言，因此切换语言后无需重建常量。
#[derive(Clone, Copy)]
pub struct LocalizedStr(&'static str);

impl LocalizedStr {
    /// 绑定一个三语词典键。
    pub const fn new(key: &'static str) -> Self {
        Self(key)
    }

    /// 词典键。
    pub const fn key(self) -> &'static str {
        self.0
    }

    /// 按当前语言解析为文本。
    pub fn text(self) -> &'static str {
        tr(self.0)
    }

    /// 按当前语言解析并复制为 `String`（覆盖 `Clone` 的 blanket `ToOwned`）。
    pub fn to_owned(self) -> String {
        self.text().to_owned()
    }

    /// 规范简体中文文案（用于稳定的控件标识与无障碍回退）。
    pub fn zh(self) -> &'static str {
        generated::lookup_str(LOCALE_DEFAULT, self.0).unwrap_or(self.0)
    }
}

/// 把本地化常量或静态字符串转成稳定的 UI 标识文本。
pub trait UiTextId {
    /// 稳定标识文本（本地化常量取 zh-CN 原文，确保标识不随语言切换漂移）。
    fn ui_id(self) -> &'static str;
}

impl UiTextId for &'static str {
    fn ui_id(self) -> &'static str {
        self
    }
}

impl UiTextId for LocalizedStr {
    fn ui_id(self) -> &'static str {
        self.zh()
    }
}

impl Deref for LocalizedStr {
    type Target = str;
    fn deref(&self) -> &str {
        self.text()
    }
}

impl AsRef<str> for LocalizedStr {
    fn as_ref(&self) -> &str {
        self.text()
    }
}

impl fmt::Display for LocalizedStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.text())
    }
}

impl fmt::Debug for LocalizedStr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.text(), f)
    }
}

impl PartialEq for LocalizedStr {
    fn eq(&self, other: &Self) -> bool {
        self.text() == other.text()
    }
}

impl Eq for LocalizedStr {}

impl PartialEq<str> for LocalizedStr {
    fn eq(&self, other: &str) -> bool {
        self.text() == other
    }
}

impl PartialEq<&str> for LocalizedStr {
    fn eq(&self, other: &&str) -> bool {
        self.text() == *other
    }
}

impl PartialEq<String> for LocalizedStr {
    fn eq(&self, other: &String) -> bool {
        self.text() == other.as_str()
    }
}

impl PartialEq<LocalizedStr> for str {
    fn eq(&self, other: &LocalizedStr) -> bool {
        self == other.text()
    }
}

impl PartialEq<LocalizedStr> for &str {
    fn eq(&self, other: &LocalizedStr) -> bool {
        *self == other.text()
    }
}

impl PartialEq<LocalizedStr> for String {
    fn eq(&self, other: &LocalizedStr) -> bool {
        self.as_str() == other.text()
    }
}

impl From<LocalizedStr> for String {
    fn from(value: LocalizedStr) -> Self {
        value.text().to_owned()
    }
}

impl From<LocalizedStr> for SharedString {
    fn from(value: LocalizedStr) -> Self {
        SharedString::from(value.text())
    }
}

impl IntoElement for LocalizedStr {
    type Element = SharedString;

    fn into_element(self) -> Self::Element {
        SharedString::from(self.text())
    }
}

impl From<LocalizedStr> for ElementId {
    fn from(value: LocalizedStr) -> Self {
        ElementId::from(value.zh())
    }
}

use std::collections::HashMap;

use gpui::SharedString;

/// 默认语言（中文）。
pub const LOCALE_DEFAULT: &str = "zh-CN";

/// 尚未进入 i18n 真相源的壳层短语（Wave B 临时收口）。
///
/// 全部用户可见文案集中在本文件；渲染文件只引用常量，不写裸字符串，
/// 等到 i18n 表解冻后这些常量可直接迁入 `design-system/soxu/i18n/*.json`。
pub mod text {
    /// 归档状态更新被离线阻断。
    pub const ARCHIVE_OFFLINE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.archive_offline");
    /// 移除工作区被离线阻断。
    pub const FORGET_OFFLINE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.forget_offline");
    /// 子代理独立被离线阻断。
    pub const DETACH_OFFLINE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.detach_offline");
    /// 离线统一修复建议。
    pub const OFFLINE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.offline_hint");
    /// 会话已不在快照。
    pub const SESSION_MISSING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.session_missing");
    /// 会话缺失时的修复建议。
    pub const SESSION_MISSING_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.session_missing_hint");
    /// 子代理轨道标题。
    pub const SUBAGENT_RAIL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.subagents.title");
    /// 子代理独立成页签。
    pub const DETACH_LABEL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.detach_label");
    /// 新建快速对话（页签条固定 `+` 按钮）。
    pub const NEW_QUICK_CHAT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.new_quick_chat");
    /// 本地历史导入空态（Wave E 接入真实数据前的显式空列表）。
    pub const IMPORT_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.import_empty");
    /// 偏好已保存。
    pub const PREF_SAVED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.pref_saved");
    /// 归档状态已更新。
    pub const ARCHIVE_UPDATED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.archive_updated");
    /// 工作区已移除。
    pub const FORGET_DONE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.forget_done");
    /// 子代理已独立成页签。
    pub const DETACH_DONE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.detach_done");
    /// 保存偏好失败。
    pub const PREF_SAVE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.pref_save_failed");
    /// 更新归档状态失败。
    pub const ARCHIVE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.archive_failed");
    /// 移除工作区失败。
    pub const FORGET_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.forget_failed");
    /// 独立子代理失败。
    pub const DETACH_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.text.detach_failed");

    /// 工作台提示与错误文案。
    pub(crate) mod shell {
        #![allow(dead_code)]
        pub(crate) const INBOX_LABEL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.sidebar.inbox");
        pub(crate) const SCHEDULES_UNAVAILABLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.schedules_unavailable");
        pub(crate) const SCHEDULES_LOADED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.schedules_loaded");
        pub(crate) const SCHEDULES_LOAD_FAILED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.schedules_load_failed");
        pub(crate) fn first_message_expired() -> String {
            crate::i18n::tr("legacy.shell.f.first_message_expired").to_owned()
        }

        pub(crate) const FIRST_MESSAGE_EXPIRED_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.first_message_expired_hint");

        pub(crate) const DISMISS_TOAST: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.dismiss_toast");
        pub(crate) const PREF_PERSIST_FAILED_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pref_persist_failed_hint");
        /// 偏好保存失败详情（`{kind}` 为底层错误类别）。
        pub(crate) fn pref_persist_failed_detail(kind: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.shell.f.pref_persist_failed_detail",
                &[("kind", kind.to_string())],
            )
        }
        /// 可执行错误摘要 + 修复建议（单一模板，供 Toast/浮层/内联状态复用）。
        pub(crate) fn error_detail(
            summary: impl std::fmt::Display,
            remediation: impl std::fmt::Display,
        ) -> String {
            crate::i18n::tf(
                "legacy.shell.f.error_detail",
                &[
                    ("summary", summary.to_string()),
                    ("remediation", remediation.to_string()),
                ],
            )
        }
        /// 错误 Toast 标题（单一模板：失败标题 + 错误摘要）。
        pub(crate) fn error_toast_title(
            title: impl std::fmt::Display,
            summary: impl std::fmt::Display,
        ) -> String {
            crate::i18n::tf(
                "legacy.shell.f.error_toast_title",
                &[
                    ("title", title.to_string()),
                    ("summary", summary.to_string()),
                ],
            )
        }
        pub(crate) const SIDEBAR_TITLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.panel.sidebar");
        pub(crate) const SIDEBAR_OPEN_WORKSPACE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.sidebar_open_workspace");
        pub(crate) const IMPORT_HISTORY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.import_history");
        pub(crate) const ARCHIVE_LABEL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.archive_label");
        pub(crate) const REFRESH: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.refresh");
        pub(crate) const RECONNECT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.reconnect");

        pub(crate) fn status_counts(counts: crate::daemon::SnapshotCounts) -> String {
            crate::i18n::tf(
                "legacy.shell.f.status_counts",
                &[
                    ("", (counts.projects).to_string()),
                    ("", (counts.workspaces).to_string()),
                    ("", (counts.sessions).to_string()),
                    ("", (counts.pending_approvals).to_string()),
                ],
            )
        }

        pub(crate) fn event_sequence(seq: u64) -> String {
            crate::i18n::tf("legacy.shell.f.event_sequence", &[("seq", seq.to_string())])
        }

        pub(crate) fn pending_requests(count: usize) -> String {
            crate::i18n::tf(
                "legacy.shell.f.pending_requests",
                &[("count", count.to_string())],
            )
        }

        pub(crate) const STOP_WAITING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.stop_waiting");
        pub(crate) const DIFF_DRAWER_ONLY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.diff_drawer_only");
        pub(crate) const DIFF_DRAWER_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.diff_drawer_hint");
        pub(crate) const APPROVAL_ALREADY_HANDLED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.approval_already_handled");
        pub(crate) const QUESTION_ALREADY_HANDLED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.question_already_handled");
        pub(crate) const QUESTION_ANSWER_REQUIRED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.question_answer_required");
        pub(crate) fn checkpoint_rewind(checkpoint_id: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.shell.f.checkpoint_rewind",
                &[("checkpoint_id", checkpoint_id.to_string())],
            )
        }
        pub(crate) const REWIND_PREVIEW_ONLY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.rewind_preview_only");
        pub(crate) const TOOL_CONTENT_COPIED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.tool_content_copied");
        pub(crate) fn session_error_detail(
            session_id: impl std::fmt::Display,
            detail_1: impl std::fmt::Display,
        ) -> String {
            crate::i18n::tf(
                "legacy.shell.f.session_error_detail",
                &[
                    ("session_id", session_id.to_string()),
                    ("", (detail_1).to_string()),
                ],
            )
        }
        pub(crate) const RECONNECT_REQUESTED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.reconnect_requested");
        pub(crate) const RECONNECT_PENDING_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.reconnect_pending_hint");
        pub(crate) const UNEXPECTED_RPC_RESULT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.unexpected_rpc_result");
        pub(crate) const UNEXPECTED_RPC_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.unexpected_rpc_hint");
        pub(crate) const APPROVAL_SESSION_BLOCKED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.approval_session_blocked");
        pub(crate) const APPROVAL_GUIDANCE_REQUIRED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.approval_guidance_required");
        pub(crate) const DIFF_UNAVAILABLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.diff_unavailable");
        pub(crate) const DIFF_UNAVAILABLE_LEGACY_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.diff_unavailable_legacy_hint");
        pub(crate) const NO_WORKSPACE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.no_workspace");
        pub(crate) const DIFF_WORKSPACE_REQUIRED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.diff_workspace_required");
        pub(crate) const CHECKPOINT_SESSION_REQUIRED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.checkpoint_session_required");
        pub(crate) const DIFF_CHECKPOINT_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.diff_checkpoint_hint");
        pub(crate) const DIFF_UNAVAILABLE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.diff_unavailable_hint");
        pub(crate) const SELECT_WORKSPACE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.select_workspace");
        pub(crate) const PATCH_CHECKPOINT_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.patch_checkpoint_hint");
        pub(crate) const FILE_TREE_UNAVAILABLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.file_tree_unavailable");
        pub(crate) const FILE_TREE_UNAVAILABLE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.file_tree_unavailable_hint");
        pub(crate) const FILE_TREE_WORKSPACE_REQUIRED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.file_tree_workspace_required");
        pub(crate) const PICK_WORKSPACE_DIRECTORY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pick_workspace_directory");
        pub(crate) fn workspace_picker_failed(error: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.shell.f.workspace_picker_failed",
                &[("error", error.to_string())],
            )
        }
        pub(crate) const WORKSPACE_PICKER_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.workspace_picker_hint");
        pub(crate) fn workspace_picker_lost(error: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.shell.f.workspace_picker_lost",
                &[("error", error.to_string())],
            )
        }
        pub(crate) const WORKSPACE_PICKER_RETRY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.workspace_picker_retry");
        pub(crate) const DAEMON_THREAD_MISSING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.daemon_thread_missing");
        pub(crate) const DAEMON_THREAD_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.daemon_thread_hint");
        pub(crate) const SCRIPT_ACTION_FAILED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.script_action_failed");
        pub(crate) const PTY_RESIZE_FAILED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pty_resize_failed");
        pub(crate) fn pty_resize_retry(detail_1: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.shell.f.pty_resize_retry",
                &[("", (detail_1).to_string())],
            )
        }
        pub(crate) const SCRIPTS_UNAVAILABLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.scripts_unavailable");
        pub(crate) const SCRIPTS_UNAVAILABLE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.scripts_unavailable_hint");
        pub(crate) const SCRIPTS_WORKSPACE_REQUIRED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.scripts_workspace_required");
        pub(crate) const SCRIPT_WORKSPACE_MISSING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.script_workspace_missing");
        pub(crate) const INVALID_SCRIPT_ID: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.invalid_script_id");
        pub(crate) const SEARCH_PLACEHOLDER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.titlebar.search_placeholder");
        pub(crate) const SETTINGS_SEARCH_PLACEHOLDER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.settings_search_placeholder");
        pub(crate) const PAIRING_PLACEHOLDER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pairing_placeholder");
        pub(crate) const DIFF_FILTER_PLACEHOLDER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.diff_filter_placeholder");
        pub(crate) const FILE_FILTER_PLACEHOLDER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.file_filter_placeholder");
        pub(crate) const SCRIPT_FILTER_PLACEHOLDER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.script_filter_placeholder");
        pub(crate) const LEFT_DRAWER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.left_drawer");
        pub(crate) const WORKBENCH_LABEL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.workbench_label");
        pub(crate) fn interrupt_prepare_failed(message: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.shell.f.interrupt_prepare_failed",
                &[("message", message.to_string())],
            )
        }
        pub(crate) const QUEUE_REFILL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.queue_refill");
        pub(crate) const QUEUE_CANCEL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("common.cancel");
        pub(crate) fn queue_action_failed(
            action: impl std::fmt::Display,
            message: impl std::fmt::Display,
        ) -> String {
            crate::i18n::tf(
                "legacy.shell.f.queue_action_failed",
                &[
                    ("action", action.to_string()),
                    ("message", message.to_string()),
                ],
            )
        }
        pub(crate) fn queue_promotion_failed(message: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.shell.f.queue_promotion_failed",
                &[("message", message.to_string())],
            )
        }
        pub(crate) const TURN_ACK_MISSING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.turn_ack_missing");
        pub(crate) const TURN_ACK_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.turn_ack_hint");
        pub(crate) const STOP_ACK_MISSING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.stop_ack_missing");
        pub(crate) const STOP_ACK_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.stop_ack_hint");
        pub(crate) const INTERRUPT_WAIT_IDLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.interrupt_wait_idle");
        pub(crate) const USER_INPUT_ACK: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.user_input_ack");
        pub(crate) fn workspace_opened(project: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.shell.f.workspace_opened",
                &[("project", project.to_string())],
            )
        }
        pub(crate) fn workspace_opened_detail(
            display: impl std::fmt::Display,
            branch: impl std::fmt::Display,
            path: impl std::fmt::Display,
        ) -> String {
            crate::i18n::tf(
                "legacy.shell.f.workspace_opened_detail",
                &[
                    ("display", display.to_string()),
                    ("branch", branch.to_string()),
                    ("path", path.to_string()),
                ],
            )
        }
        pub(crate) const RECONNECT_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.reconnect_hint");
        pub(crate) const INTERRUPT_DUPLICATE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.interrupt_duplicate_hint");
        pub(crate) const INTERRUPT_DUPLICATE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.interrupt_duplicate");
        pub(crate) const INTERRUPT_STOPPING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.interrupt_stopping");
        pub(crate) const INTERRUPT_SENDING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.interrupt_sending");
        pub(crate) fn interrupt_idle_timeout(detail_1: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.shell.f.interrupt_idle_timeout",
                &[("", (detail_1).to_string())],
            )
        }
        pub(crate) const INTERRUPT_FAILED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.interrupt_failed");
        pub(crate) const SELECTED_WORKSPACE_REMOVED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.selected_workspace_removed");
        pub(crate) const SELECTED_WORKSPACE_REMOVED_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.selected_workspace_removed_hint");
        pub(crate) const INTERRUPT_DISCONNECTED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.interrupt_disconnected");
        pub(crate) fn interrupt_cancelled(detail_1: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.shell.f.interrupt_cancelled",
                &[("", (detail_1).to_string())],
            )
        }
        pub(crate) const INVALID_PTY_SIZE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.invalid_pty_size");
        pub(crate) const PTY_RETRY_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pty_retry_hint");
        pub(crate) const PTY_CLOSE_MISSING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pty_close_missing");
        pub(crate) const PTY_OPEN_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pty_open_hint");
        pub(crate) const PTY_BUFFER_EMPTY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pty_buffer_empty");
        pub(crate) const PTY_BUFFER_COPIED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pty_buffer_copied");
        pub(crate) const CLIPBOARD_EMPTY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.clipboard_empty");
        pub(crate) const CLIPBOARD_PASTE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.clipboard_paste_hint");
        pub(crate) const PTY_INPUT_UNAVAILABLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pty_input_unavailable");
        pub(crate) const PTY_INPUT_UNAVAILABLE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pty_input_unavailable_hint");

        // ---- 显式结构化来源构造器（UI 模板 + Raw/Ui 实参） ----
        pub(crate) fn error_detail_source(
            summary: crate::i18n::LocalizedSource,
            remediation: crate::i18n::LocalizedSource,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.error_detail")
                .with_ui("summary", summary)
                .with_ui("remediation", remediation)
        }
        pub(crate) fn error_detail_args(
            summary: crate::i18n::LocalizedArg,
            remediation: crate::i18n::LocalizedArg,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.error_detail")
                .with_arg("summary", summary)
                .with_arg("remediation", remediation)
        }
        pub(crate) fn error_detail_raw(
            summary: impl Into<String>,
            remediation: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.error_detail")
                .with_raw("summary", summary)
                .with_raw("remediation", remediation)
        }
        pub(crate) fn error_toast_title_source(
            title: crate::i18n::LocalizedSource,
            summary: crate::i18n::LocalizedSource,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.error_toast_title")
                .with_ui("title", title)
                .with_ui("summary", summary)
        }
        pub(crate) fn pref_persist_failed_detail_source(
            kind: impl std::fmt::Display,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.pref_persist_failed_detail")
                .with_raw("kind", kind.to_string())
        }
        pub(crate) fn workspace_picker_failed_source(
            error: impl std::fmt::Display,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.workspace_picker_failed")
                .with_raw("error", error.to_string())
        }
        pub(crate) fn workspace_picker_lost_source(
            error: impl std::fmt::Display,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.workspace_picker_lost")
                .with_raw("error", error.to_string())
        }
        pub(crate) fn session_error_detail_source(
            session_id: impl Into<String>,
            remediation: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.session_error_detail")
                .with_raw("session_id", session_id)
                .with_raw("", remediation)
        }
        pub(crate) fn pty_resize_retry_source(
            summary: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.pty_resize_retry")
                .with_raw("", summary)
        }
        pub(crate) fn pty_resize_retry_ui_source(
            summary: crate::i18n::LocalizedSource,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.pty_resize_retry")
                .with_ui("", summary)
        }
        pub(crate) fn interrupt_prepare_failed_source(
            message: crate::i18n::LocalizedSource,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.interrupt_prepare_failed")
                .with_ui("message", message)
        }
        pub(crate) fn queue_action_failed_source(
            action: crate::i18n::LocalizedStr,
            message: crate::i18n::LocalizedSource,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.queue_action_failed")
                .with_ui_str("action", action)
                .with_ui("message", message)
        }
        pub(crate) fn queue_promotion_failed_source(
            message: crate::i18n::LocalizedSource,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.queue_promotion_failed")
                .with_ui("message", message)
        }
        pub(crate) fn workspace_opened_source(
            project: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.workspace_opened")
                .with_raw("project", project)
        }
        pub(crate) fn workspace_opened_detail_source(
            display: impl Into<String>,
            branch: impl Into<String>,
            path: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.workspace_opened_detail")
                .with_raw("display", display)
                .with_raw("branch", branch)
                .with_raw("path", path)
        }
        pub(crate) fn checkpoint_rewind_source(
            checkpoint_id: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.checkpoint_rewind")
                .with_raw("checkpoint_id", checkpoint_id)
        }
        pub(crate) fn interrupt_cancelled_source(
            session_id: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.interrupt_cancelled")
                .with_raw("", session_id)
        }
        pub(crate) fn interrupt_idle_timeout_source(
            session_id: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.shell.f.interrupt_idle_timeout")
                .with_raw("", session_id)
        }
    }

    /// 工作台动作和状态反馈。
    pub(crate) mod state {
        #![allow(dead_code)]
        pub(crate) const OFFLINE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.offline");
        pub(crate) const CONNECT_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.connect_hint");
        pub(crate) const THEME_DARK: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("appearance.themeDarkTitle");
        pub(crate) const THEME_LIGHT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("appearance.themeLightTitle");
        pub(crate) const THEME_SYSTEM: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("appearance.themeSystemTitle");
        pub(crate) const SCRIPT_ALREADY_RUNNING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.script_already_running");
        pub(crate) const SCRIPT_ALREADY_RUNNING_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.script_already_running_hint");
        pub(crate) const SCRIPT_MISSING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.script_missing");
        pub(crate) const SCRIPT_MISSING_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.script_missing_hint");
        pub(crate) const NO_SCRIPT_FORCE_STOP: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.no_script_force_stop");
        pub(crate) const NO_SCRIPT_RUNNING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.no_script_running");
        pub(crate) const NO_SCRIPT_STOP: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.no_script_stop");
        pub(crate) const SCRIPT_WAIT_FOR_START: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.script_wait_for_start");
        pub(crate) const FILE_NOT_IN_DIFF: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.file_not_in_diff");
        pub(crate) const FILE_NOT_IN_DIFF_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.file_not_in_diff_hint");
        pub(crate) const DIFF_FILTER_CLEARED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.diff_filter_cleared");
        pub(crate) const CHECKPOINT_BASE_SELECTED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.checkpoint_base_selected");
        pub(crate) const CHECKPOINT_BASE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.checkpoint_base_hint");
        pub(crate) const PTY_INPUT_UNAVAILABLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pty_input_unavailable");
        pub(crate) const PTY_INPUT_UNAVAILABLE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.pty_input_unavailable_hint");
        pub(crate) fn file_has_no_changes(path: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.state.f.file_has_no_changes",
                &[("path", path.to_string())],
            )
        }
        pub(crate) const FILE_HAS_NO_CHANGES_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.file_has_no_changes_hint");
        pub(crate) fn file_open_failed(path: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.state.f.file_open_failed",
                &[("path", path.to_string())],
            )
        }
        pub(crate) const RIGHT_DRAWER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.right_drawer");
        pub(crate) const LEFT_DRAWER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.left_drawer");
        pub(crate) const SEARCH_PANEL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.search_panel");
        pub(crate) const SEARCH_NO_ACTION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.search_no_action");
        pub(crate) const SEARCH_NO_ACTION_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.search_no_action_hint");
        pub(crate) const SETTINGS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("mobile.navSettings");
        pub(crate) const PAIRING_OFFLINE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.pairing_offline");
        pub(crate) const PAIRING_OFFLINE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.pairing_offline_hint");
        pub(crate) const PAIRING_REQUEST_SENT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.pairing_request_sent");
        pub(crate) fn pairing_wait(transport: impl std::fmt::Debug) -> String {
            crate::i18n::tf(
                "legacy.state.f.pairing_wait",
                &[("transport", (format!("{transport:?}")).to_string())],
            )
        }
        pub(crate) const PAIRING_INVALID: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.pairing_invalid");
        pub(crate) fn modal_unavailable(what: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.state.f.modal_unavailable",
                &[("what", what.to_string())],
            )
        }
        pub(crate) const MODAL_UNAVAILABLE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.modal_unavailable_hint");
        pub(crate) fn read_only_modal(detail_1: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.state.f.read_only_modal",
                &[("", (detail_1).to_string())],
            )
        }
        pub(crate) const READ_ONLY_MODAL_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.read_only_modal_hint");
        pub(crate) fn file_revealed(path: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.state.f.file_revealed",
                &[("path", path.to_string())],
            )
        }
        pub(crate) const FILE_REVEALED_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.file_revealed_hint");
        pub(crate) fn symbol_missing(name: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.state.f.symbol_missing",
                &[("name", name.to_string())],
            )
        }
        pub(crate) fn symbol_missing_hint(path: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.state.f.symbol_missing_hint",
                &[("path", path.to_string())],
            )
        }
        pub(crate) fn theme_changed(detail_1: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.state.f.theme_changed",
                &[("", (detail_1).to_string())],
            )
        }
        pub(crate) fn command_unavailable(other: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.state.f.command_unavailable",
                &[("other", other.to_string())],
            )
        }
        pub(crate) const COMMAND_UNAVAILABLE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.command_unavailable_hint");
        pub(crate) const DENSITY_COMPACT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.density_compact");
        pub(crate) const DENSITY_COMFORTABLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.density_comfortable");
        pub(crate) const THEME_CHANGED_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.theme_changed_hint");
        pub(crate) const TOAST_SUCCESS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.toast_success");
        pub(crate) const TOAST_WARNING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.toast_warning");
        pub(crate) const TOAST_ERROR: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.toast_error");
        pub(crate) const TOAST_INFO: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.toast_info");
        pub(crate) fn session_unopened(session_id: impl std::fmt::Display) -> String {
            crate::i18n::tf(
                "legacy.state.f.session_unopened",
                &[("session_id", session_id.to_string())],
            )
        }
        pub(crate) const SESSION_UNOPENED_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.session_unopened_hint");
        pub(crate) const QUICK_CHAT_OFFLINE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.quick_chat_offline");
        pub(crate) const WORKSPACE_OFFLINE_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.workspace_offline_hint");
        pub(crate) const OPEN_WORKSPACE_OFFLINE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.open_workspace_offline");
        pub(crate) const WORKSPACE_REGISTRY_DISABLED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.workspace_registry_disabled");
        pub(crate) const WORKSPACE_REGISTRY_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.state.workspace_registry_hint");

        pub(crate) fn file_has_no_changes_source(
            path: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.state.f.file_has_no_changes")
                .with_raw("path", path)
        }
        pub(crate) fn file_open_failed_source(
            path: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.state.f.file_open_failed")
                .with_raw("path", path)
        }
        pub(crate) fn pairing_wait_source(
            transport: impl std::fmt::Debug,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.state.f.pairing_wait")
                .with_raw("transport", format!("{transport:?}"))
        }
        pub(crate) fn modal_unavailable_source(
            what: crate::i18n::LocalizedStr,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.state.f.modal_unavailable")
                .with_ui_str("what", what)
        }
        pub(crate) fn file_revealed_source(
            path: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.state.f.file_revealed").with_raw("path", path)
        }
        pub(crate) fn symbol_missing_source(
            name: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.state.f.symbol_missing")
                .with_raw("name", name)
        }
        pub(crate) fn symbol_missing_hint_source(
            path: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.state.f.symbol_missing_hint")
                .with_raw("path", path)
        }
        pub(crate) fn theme_changed_source(
            theme_label: crate::i18n::LocalizedStr,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.state.f.theme_changed")
                .with_ui_str("", theme_label)
        }
        pub(crate) fn command_unavailable_source(
            other: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.state.f.command_unavailable")
                .with_raw("other", other)
        }
        pub(crate) fn session_unopened_source(
            session_id: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.state.f.session_unopened")
                .with_raw("session_id", session_id)
        }
    }
}

/// 单语言文案表：key → 文案。
pub type Messages = HashMap<&'static str, &'static str>;

/// 由同源生成模块装配内置三语表（zh-CN / zh-TW / en-US）。
fn builtin_locales() -> HashMap<String, Messages> {
    let mut locales = HashMap::new();
    for code in generated::LOCALES {
        if let Some(table) = generated::messages(code) {
            let messages: Messages = table.iter().copied().collect();
            locales.insert(code.to_string(), messages);
        }
    }
    locales
}

/// 语言注册表：locale code → 文案表。
///
/// zh-CN 恒在且不可被覆盖注册（默认语言稳定性红线）。
#[derive(Clone, Debug)]
pub struct I18n {
    locales: HashMap<String, Messages>,
    active: String,
}

impl I18n {
    /// 以三语内置表（zh-CN 为默认）初始化，激活 zh-CN。
    pub fn new() -> Self {
        set_runtime_locale(LOCALE_DEFAULT);
        Self {
            locales: builtin_locales(),
            active: LOCALE_DEFAULT.to_string(),
        }
    }

    /// 当前激活语言。
    pub fn active_locale(&self) -> &str {
        &self.active
    }

    /// 已注册语言列表（排序后返回，供设置页语言切换入口）。
    pub fn available_locales(&self) -> Vec<&str> {
        let mut codes: Vec<&str> = self.locales.keys().map(String::as_str).collect();
        codes.sort_unstable();
        codes
    }

    /// 热注册一个语言包；返回是否注册成功。
    ///
    /// 拒绝覆盖 zh-CN（默认语言不可被运行时注册篡改）。
    pub fn register_locale(&mut self, code: &str, messages: Messages) -> bool {
        if code == LOCALE_DEFAULT {
            return false;
        }
        self.locales.insert(code.to_string(), messages);
        true
    }

    /// 切换激活语言；未注册的语言返回 `false` 且不改变当前语言。
    pub fn set_locale(&mut self, code: &str) -> bool {
        if self.locales.contains_key(code) {
            self.active = code.to_string();
            set_runtime_locale(&self.active);
            true
        } else {
            false
        }
    }

    /// 翻译：激活语言 → （缺失时回落 zh-CN）→（仍缺失时返回 key 本身，保证 UI 不出现空文案）。
    ///
    /// 字符串 key 入口保留给插件与历史调用方；新代码优先使用强类型 [`I18n::msg`]。
    pub fn t(&self, key: &str) -> SharedString {
        self.locales
            .get(&self.active)
            .and_then(|m| m.get(key))
            .or_else(|| self.locales.get(LOCALE_DEFAULT).and_then(|m| m.get(key)))
            .map_or_else(
                || SharedString::from(key.to_string()),
                |s| SharedString::from(*s),
            )
    }

    /// 强类型翻译：编译期保证 key 来自三语真相源。
    pub fn msg(&self, key: MsgKey) -> SharedString {
        self.t(key.as_str())
    }

    /// 强类型插值：安全替换 `{name}` 占位符，未知占位符原样保留，**绝不 panic**。
    pub fn tf(&self, key: MsgKey, args: &[(&str, &str)]) -> SharedString {
        let template = self.msg(key);
        if args.is_empty() {
            return template;
        }
        let source = template.as_ref();
        let mut rendered = String::with_capacity(source.len());
        let mut rest = source;
        while let Some(open) = rest.find('{') {
            rendered.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            match after.find('}') {
                Some(close) => {
                    let token = &after[..close];
                    if let Some(entry) = args.iter().find(|entry| entry.0 == token) {
                        rendered.push_str(entry.1);
                    } else {
                        rendered.push('{');
                        rendered.push_str(token);
                        rendered.push('}');
                    }
                    rest = &after[close + 1..];
                }
                None => {
                    rendered.push('{');
                    rest = after;
                }
            }
        }
        rendered.push_str(rest);
        SharedString::from(rendered)
    }
}

impl Drop for I18n {
    fn drop(&mut self) {
        set_runtime_locale(LOCALE_DEFAULT);
    }
}

impl Default for I18n {
    fn default() -> Self {
        Self::new()
    }
}

/// 组装组件库的可访问文案。组件标签不参与窗口几何和内容字号计算。
pub(crate) fn ui_labels(i18n: &I18n) -> soxu_ui::UiLabels {
    let labels = match i18n.active_locale() {
        "en-US" => [
            "Cut",
            "Copy",
            "Paste",
            "Select all",
            "Undo",
            "Redo",
            "Enter a prompt",
            "Dialog",
            "Segmented control",
            "Recording a shortcut",
            "Press a new shortcut…",
            "Close",
            "Key {}",
        ],
        "zh-TW" => [
            "剪下",
            "複製",
            "貼上",
            "全選",
            "復原",
            "重做",
            "輸入指令",
            "對話框",
            "分段選擇",
            "正在錄製快速鍵",
            "按下新組合…",
            "關閉",
            "按鍵 {}",
        ],
        _ => return soxu_ui::UiLabels::zh_cn(),
    };
    let [
        cut,
        copy,
        paste,
        select_all,
        undo,
        redo,
        editor,
        dialog,
        segmented,
        recording,
        press_new,
        close,
        keycap,
    ] = labels;
    soxu_ui::UiLabels {
        cut: cut.into(),
        copy: copy.into(),
        paste: paste.into(),
        select_all: select_all.into(),
        undo: undo.into(),
        redo: redo.into(),
        editor_aria_label: editor.into(),
        dialog_aria_label: dialog.into(),
        segmented_aria_label: segmented.into(),
        shortcut_recording: recording.into(),
        shortcut_press_new: press_new.into(),
        close: close.into(),
        keycap_label: keycap.into(),
    }
}

/// 只读查词（不经过 [`I18n`] 实例）：强类型 key 在指定 locale 命中时返回静态文案。
pub fn lookup(locale: &str, key: MsgKey) -> Option<&'static str> {
    generated::lookup(locale, key)
}

/// 只读查词（动态 key）：供插件注册表与历史调用方使用。
pub fn lookup_str(locale: &str, key: &str) -> Option<&'static str> {
    generated::lookup_str(locale, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_locale_is_zh_cn() {
        let i18n = I18n::new();
        assert_eq!(i18n.active_locale(), "zh-CN");
        assert_eq!(i18n.t("app.name"), "Soxu");
        assert_eq!(i18n.t("shell.panel.canvas_empty"), "要做点什么？");
    }

    #[test]
    fn locale_switch_changes_text() {
        let mut i18n = I18n::new();
        assert!(i18n.set_locale("en-US"));
        assert_eq!(i18n.active_locale(), "en-US");
        assert_eq!(
            i18n.t("shell.panel.canvas_empty"),
            "What do you want to do?"
        );
    }

    #[test]
    fn unknown_key_falls_back_to_key_itself() {
        let i18n = I18n::new();
        assert_eq!(i18n.t("nonexistent.key"), "nonexistent.key");
    }

    #[test]
    fn missing_key_in_active_falls_back_to_zh_cn() {
        let mut i18n = I18n::new();
        // 注册一个只含部分 key 的语言并激活。
        let partial = Messages::from([("custom.only", "仅此一条")]);
        assert!(i18n.register_locale("xx-XX", partial));
        assert!(i18n.set_locale("xx-XX"));

        // 激活语言缺失的 key 回落 zh-CN。
        assert_eq!(i18n.t("app.name"), "Soxu");
        assert_eq!(i18n.t("custom.only"), "仅此一条");
    }

    #[test]
    fn switch_to_unknown_locale_is_rejected() {
        let mut i18n = I18n::new();
        assert!(!i18n.set_locale("fr-FR"));
        assert_eq!(i18n.active_locale(), "zh-CN");
    }

    #[test]
    fn zh_cn_cannot_be_overridden() {
        let mut i18n = I18n::new();
        let hostile = Messages::from([("app.name", "篡改")]);
        assert!(!i18n.register_locale("zh-CN", hostile));
        assert_eq!(i18n.t("app.name"), "Soxu");
    }

    #[test]
    fn hot_registration_is_listed_and_switchable() {
        let mut i18n = I18n::new();
        let ja = Messages::from([
            ("app.name", "Soxu"),
            ("shell.panel.canvas_empty", "何をする？"),
        ]);
        assert!(i18n.register_locale("ja-JP", ja));

        let codes = i18n.available_locales();
        assert!(codes.contains(&"ja-JP"));
        // 排序确定性。
        assert_eq!(codes.first(), Some(&"en-US"));

        assert!(i18n.set_locale("ja-JP"));
        assert_eq!(i18n.t("shell.panel.canvas_empty"), "何をする？");
    }

    /// 主题模式标签 key 与 `ThemeMode::label_key()` 零漂移守卫。
    #[test]
    fn theme_mode_label_keys_exist() {
        let i18n = I18n::new();
        for mode in crate::theme::theme_state::ThemeMode::ALL {
            let key = mode.label_key();
            // 翻译结果不得等于 key 本身（即 key 必须存在于文案表）。
            assert_ne!(i18n.t(key), key, "key {key} 缺少 zh-CN 文案");
        }
    }

    /// zh-TW 必须作为内置语言随 `new()` 装配，且强类型入口可直读繁体文案。
    #[test]
    fn zh_tw_is_builtin_and_translates() {
        let mut i18n = I18n::new();
        assert!(i18n.available_locales().contains(&"zh-TW"));
        assert!(i18n.set_locale("zh-TW"));
        assert_eq!(i18n.msg(MsgKey::ShellPanelCanvasEmpty), "要做點什麼？");
        assert_eq!(i18n.msg(MsgKey::SettingsThemeDark), "純黑深色");
    }

    /// 强类型插值：已知占位符替换，未知占位符原样保留且不 panic。
    #[test]
    fn tf_interpolates_known_tokens_and_keeps_unknown() {
        let i18n = I18n::new();
        assert_eq!(
            i18n.tf(MsgKey::ShellComposerQueueCount, &[("count", "3")]),
            "3 条待发"
        );
        assert_eq!(
            i18n.tf(MsgKey::ShellComposerPermission, &[("label", "允许一次")]),
            "权限：允许一次"
        );
        // 未知占位符不替换、不 panic。
        assert_eq!(
            i18n.tf(MsgKey::ShellComposerPermission, &[("other", "x")]),
            "权限：{label}"
        );
        // 无需插值时原样返回文案。
        assert_eq!(
            i18n.tf(MsgKey::AppName, &[("unused", "x")]),
            i18n.msg(MsgKey::AppName)
        );
    }

    /// 三语完备性：每个强类型 key 在三语表中都存在，且动态 key 入口与强类型入口一致。
    #[test]
    fn every_generated_key_exists_in_all_locales() {
        for key in MsgKey::ALL {
            for locale in generated::LOCALES {
                assert!(
                    generated::lookup(locale, key).is_some(),
                    "{locale} 缺少文案 key: {}",
                    key.as_str()
                );
            }
            assert_eq!(
                generated::lookup_str(LOCALE_DEFAULT, key.as_str()),
                generated::lookup(LOCALE_DEFAULT, key)
            );
            assert_eq!(MsgKey::from_key(key.as_str()), Some(key));
        }
        assert_eq!(MsgKey::from_key("nonexistent.key"), None);
    }

    /// 模块级只读入口：未知 locale 返回 `None`，三语命中与实例翻译一致。
    #[test]
    fn module_level_lookup_matches_generated_tables() {
        assert_eq!(lookup("zh-CN", MsgKey::AppName), Some("Soxu"));
        assert_eq!(lookup("zh-TW", MsgKey::SettingsThemeDark), Some("純黑深色"));
        assert_eq!(
            lookup_str("en-US", "settings.theme.dark"),
            Some("Pure Black Dark")
        );
        assert_eq!(lookup_str("fr-FR", "app.name"), None);
        assert_eq!(lookup("fr-FR", MsgKey::AppName), None);
    }

    #[test]
    fn handwritten_timeline_action_labels_have_no_structural_icons() {
        // 与 scripts/verify-gui-hygiene.ps1 的 ForbiddenGlyphs 保持一致。
        const FORBIDDEN_GLYPHS: &str = "\u{25B8}\u{25BE}\u{25CF}\u{25CB}\u{23F3}\u{26A1}\
            \u{1F6E1}\u{1F50D}\u{270F}\u{276F}\u{1F50C}\u{1F916}\u{22B6}\u{21BA}\u{2715}\
            \u{25A1}\u{2014}\u{25E7}\u{25E8}\u{229E}\u{25D0}\u{2699}\u{21B3}\u{21B5}\u{2191}\
            \u{25A0}\u{23F9}\u{22EF}";
        for label in [
            timeline_text::APPROVAL_REJECT,
            timeline_text::APPROVAL_ALLOW_SESSION,
            timeline_text::APPROVAL_ALLOW_ONCE,
            timeline_text::CHECKPOINT_VIEW_DIFF,
            timeline_text::CHECKPOINT_REWIND,
        ] {
            assert!(
                !label.contains(|ch: char| FORBIDDEN_GLYPHS.contains(ch)),
                "手写时间线文案含禁用结构图标：{label}"
            );
        }
    }

    /// 生成的排序表必须与 `binary_search_by` 使用的字节序一致（漂移即查找失效）。
    #[test]
    fn generated_locale_tables_are_byte_sorted() {
        for locale in generated::LOCALES {
            let table = generated::messages(locale).expect("内置 locale 必须有文案表");
            let mut sorted = table.to_vec();
            sorted.sort_by(|a, b| a.0.cmp(b.0));
            assert_eq!(
                table,
                sorted.as_slice(),
                "{locale} 文案表必须按 key 字节序排序"
            );
        }
    }

    /// en-US 不得残留任何汉字；zh-TW 不得残留简体专用字（专名/品牌不在此列时仍会命中）。
    #[test]
    fn translations_have_no_residual_simplified_chinese() {
        fn is_han(ch: char) -> bool {
            matches!(ch, '\u{4e00}'..='\u{9fff}')
        }
        const SIMPLIFIED_ONLY: &str = "这们为与发时开关设语应确认选择项编辑删档数剧据网络连状态运进过还没无错误显异单双侧栏页签视图标题检测试执录动频镜缩贴复载启闭创规则务记历问请输处环诊断员权许绝钮键盘体验费额余锁库码译径夹层级导变并对帮线账号证凭借户备称败钟质长宽边响该让给带师传统议讲话读写审阅书软属达远递邮隐随险难预览顾类计续暂丢弃识约离会从价优伤债倾偿储儿党兰兴养兽冈击刘刚剂剑剧劝办勋势卖厂厅厉压厌厕厢厦厨县参叙叠叶叹吓吕吗吨听吴呐呕呛呜咏咙哑哗唤啧啬啮啰啸喷喽嗫嘘嘱噜嚣团园围国圆圣场坏块坚坛坝坞坠垄垒垦垫堕墙壮壳壶够头夸夹夺奖妆妇妈娄娅娇娱婴孙学宁宝实宠审宪宫宽宾寝寻寿将尔尘尝尧尴层屉届屡屿岁岂岖岗岘岚岛岭峡崭嵘巅巩币帅帏帐帘帜帧广庄庆庐库应庙庞废张弥弯弹强归当录彻径徕忏忧怀态怂怅怆怜总怼怿恋恳恸恺恻恼恽悦悬悭悯惊惧惨惩惫惬惭惮惯愠愤愿慑懑懒戆戏戗战户扑扩扪扫扬扰抚抛抟抠抡抢护报担拟拢拣拥拦拧拨择挂挚挛挞挟挠挡挣挤挥捡换据掳掴掷掸掺揽揿搀搁搂搅携摄摆摈摊撑撵撷撸撺擞攒敌敛斋斓斗斩断旧旷昙昼显晋晒晓晔晕晖暂暧术机杂条来杨枥枨枪枫枭柜柠檬栅栈栉栊栋栌栎栏树样栾桠桡桢档桧桨桩梦检棂椁椟椠椤楼榄榇榈榉槟槠横樯樱橱橹橼檩欢欧歼殇残殒殓殚殡殴毁毕毙毡气氢氩氲汉汤汹沟没沣沤沥沦沧沪泞泪泷泸泺泻泼泽泾洁洒洼浃浅浆浇浈浊测济浏浐浑浒浓浔涂涌涛涝涟涞涡涣涤润涧涨涩淀渊渍渎渐渑渔渗温湾湿溃溅滚滞滟滠满滤滥滦滨滩漓潇潋潍潜澜濑濒灏灭灯灵灾灿炀炉炖炜炝点炼炽烁烂烛烟烦烧烨烩烫烬热焕焖营荧爱爷牍牵牺犊犷犸犹狈狞独狭狮狯狰狱狲猃猎猪猫献獭玑玮环现玺珐珑琏琐琼瑶璎瓒瓯电画畅疖疗疟疠疡疮蛎蛏蚕蛊蜗蜡蝇蝈蝉蝼蝾螨蛮蛰蛱蛲蛴蛊衔补衬袄袅袜袭装裤褛褴见观规觅视览觉觊觋觌觎觏觐觑触计订认讥讨让讪训议讯记讲讳讴讵讶讷许讹论讼讽设访诀证评诅识诈诉诊诋诌词诏译诒诓诔试诖诗诘诙诚诛诜话诞诟诠诡询诣诤该详诧诨诩诫诬语诮误诰诱诲诳诶谁调谄谅谆谇谈谊谋谌谍谎谏谐谑谒谓谔谕谖谗谙谚谛谜谝谟谠谡谢谣谤谥谦谧谨谩谪谫谬谭谮谯谰谱谲谴谵谶谷贝贞负贡财责贤败账货质贩贪贫贬购贮贯贰贱贲贴贵贶贷贸费贺贻贼贽贾贿赀赁赂赃资赅赆赇赈赉赊赋赌赍赎赏赐赑赒赓赔赕赖赗赘赙赚赛赜赝赞赟赠赡赢赣赵赶趋趱跃跄践跶跷跸跹跻踊踌踪踬踯蹑蹒蹰蹿躏躜车轧轨轩轫转轭轮软轰轱轲轳轴轻轼载轿辁辂较辄辅辆辇辈辉辋辍辎辏辐辑输辔辕辖辗辘辙辚辞辩辫边辽达迁过迈运还这进远违连迟迳迹适选逊递逦逻遗遥邓邝邬邮邹邺邻郁郧郸酝酱酽酾酿隶隽难雏雠雳雾霁霉静靥鞑鞒鞯韦韧韩韪韫韬韵页顶顷项顺须顽顾顿颀颁颂颃预颅领颇颈颉颊颌颍颎颏颐频颓颔颖颗题颚颛颜额颞颟颠颡颢颤颥颦颧风飏飒飓飕飖飘飙飞饥饦饧饨饩饪饫饬饭饮饯饰饱饲饴饵饶蚀饺饼饿馁馃馄馅馆馇馈馊馋馍馏馐馑馒馓馔馕马驭驮驯驰驱驲驳驴驵驶驷驸驹驺驻驼驽驾驿骀骁骂骃骄骅骆骇骈骉骊骋验骎骏骐骑骒骓骖骗骘骙骚骡骞骟骠骢骣骤骥骧髅髋髌鬓魇魉鱼鱽鱾鲀鲁鲂鲃鲄鲅鲆鲈鲉鲊鲋鲌鲍鲎鲏鲐鲑鲒鲓鲔鲕鲖鲗鲘鲙鲚鲛鲜鲝鲞鲟鲠鲡鲢鲣鲤鲥鲦鲧鲨鲩鲪鲫鲬鲭鲮鲯鲰鲱鲲鲳鲴鲵鲶鲷鲸鲹鲺鲻鳍鲼鲽鲾鲿鳀鳁鳂鳃鳄鳅鳆鳇鳈鳉鳊鳋鳌鳎鳏鳐鳓鳔鳕鳗鳘鳙鳚鳛鳜鳝鳞鳟鳠鳡鳢鸟鸠鸡鸢鸣鸤鸥鸦鸧鸨鸩鸪鸫鸬鸭鸮鸯鸰鸱鸲鸳鸵鸶鸷鸸鸹鸺鸻鸼鸽鸾鸿鹀鹁鹂鹄鹅鹆鹇鹈鹉鹊鹋鹌鹍鹎鹏鹐鹑鹒鹓鹔鹕鹖鹗鹘鹙鹚鹛鹜鹝鹞鹟鹠鹡鹢鹣鹤莺鹧鹨鹩鹪鹫鹬鹭鹰鹱鹳鹾麦麸黄黉黡黩黪黾鼋鼍鼹齐齑齿龀龁龃龄龅龆龇龈龉龊龋龌龙龚龛龟";
        for locale in ["en-US", "zh-TW"] {
            let table = generated::messages(locale).expect("内置 locale 必须有文案表");
            for (key, value) in table {
                if locale == "en-US" {
                    assert!(
                        !value.chars().any(is_han),
                        "en-US 残留中文文案：{key} => {value}"
                    );
                } else {
                    assert!(
                        !value.chars().any(|ch| SIMPLIFIED_ONLY.contains(ch)),
                        "zh-TW 残留简体字：{key} => {value}"
                    );
                }
            }
        }
    }

    #[test]
    fn structured_sources_render_ui_templates_with_explicit_raw_args() {
        set_runtime_locale("zh-CN");
        let detail = LocalizedSource::new("legacy.shell.f.pref_persist_failed_detail")
            .with_raw("kind", "AlreadyExists");
        assert_eq!(detail.render(), "偏好未保存到本机 (AlreadyExists)");
        let standalone = LocalizedSource::new("legacy.shell.f.error_detail")
            .with_raw("summary", "外部摘要：保留")
            .with_raw("remediation", "保留；原始");
        assert_eq!(standalone.render(), "外部摘要：保留；保留；原始");
        assert_eq!(relocalize_text("外部：原样；保留"), "外部：原样；保留");
        set_runtime_locale("en-US");
        assert_eq!(
            detail.render(),
            "Preferences were not saved locally (AlreadyExists)"
        );
        assert_eq!(
            standalone.render(),
            "外部摘要：保留; 保留；原始",
            "只翻译 UI 模板分隔符，外部实参逐字保留"
        );
        assert_eq!(relocalize_text("外部：原样；保留"), "外部：原样；保留");
        set_runtime_locale("zh-CN");
    }

    /// 生产用户可见路径不得再出现旧硬编码中文串（P1-3 回归守卫）。
    #[test]
    fn production_paths_have_no_legacy_hardcoded_chinese() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let probes: &[(&str, &[&str])] = &[
            (
                "src/daemon/runtime.rs",
                &[
                    "\"命令通道已满，请稍后重试\"",
                    "\"无法创建守护进程连接线程：{error}\"",
                ],
            ),
            (
                "src/daemon/worker/mod.rs",
                &[
                    "\"无法创建守护进程连接运行时：{error}\"",
                    "\"应用已关闭守护进程连接\"",
                    "\"已按用户请求重新连接\"",
                ],
            ),
            (
                "src/settings/state.rs",
                &[
                    "\"主题模式\"",
                    "\"界面语言\"",
                    "\"主题强调色\"",
                    "\"界面密度\"",
                    "\"正文行距\"",
                    "\"时间戳显示风格\"",
                    "\"工作树位置\"",
                ],
            ),
        ];
        for (path, banned) in probes {
            let text = std::fs::read_to_string(root.join(path)).expect("读取生产源文件");
            for needle in *banned {
                assert!(
                    !text.contains(needle),
                    "{path} 生产路径仍含硬编码中文串：{needle}"
                );
            }
        }
    }

    /// 显式结构化来源：UI 模板与嵌套 UI 实参按当前语言重渲染，原始实参逐字保留。
    #[test]
    fn structured_localized_sources_render_across_locales() {
        set_runtime_locale("zh-CN");
        let direct = LocalizedStr::new("legacy.ui_f1.system_author");
        let templated = LocalizedSource::new("legacy.e2.f.schedule_every_seconds")
            .with_raw("every_seconds", "15");
        assert_eq!(direct.text(), "系统");
        assert_eq!(templated.render(), "每 15 秒");
        let nested = LocalizedSource::new("legacy.shell.f.error_toast_title")
            .with_ui_str("title", crate::i18n::text::PREF_SAVE_FAILED)
            .with_ui(
                "summary",
                LocalizedSource::new("legacy.shell.f.error_detail")
                    .with_ui(
                        "summary",
                        LocalizedSource::new("legacy.shell.unexpected_rpc_result"),
                    )
                    .with_ui(
                        "remediation",
                        LocalizedSource::new("legacy.shell.unexpected_rpc_hint"),
                    ),
            );
        assert_eq!(
            nested.render(),
            "保存偏好失败：守护进程返回了与请求不匹配的结果；重试一次；若持续失败请查看守护进程日志中的 request_id"
        );
        set_runtime_locale("en-US");
        assert_eq!(direct.text(), "System");
        assert_eq!(templated.render(), "Every 15 seconds");
        let rendered = nested.render();
        assert!(rendered.contains("Failed to save preferences"));
        assert!(rendered.contains("The daemon returned a result"));
        assert!(rendered.contains("; "));
        assert!(
            !rendered
                .chars()
                .any(|ch| matches!(ch, '\u{4e00}'..='\u{9fff}')),
            "en-US 组合标题不得残留中文：{rendered}"
        );
        set_runtime_locale("zh-TW");
        assert_eq!(direct.text(), "系統");
        assert_eq!(templated.render(), "每 15 秒");
        set_runtime_locale("zh-CN");
    }
}

// ---------------------------------------------------------------------------
// Wave C（#356）时间线文案集中词典。
//
// 按 `WAVE-C-STEER-1` 纠偏：时间线全部中文文案收敛到本模块（`i18n.rs` 位于
// `verify-gui-hygiene.ps1` 的 `$skipFilePaths` 白名单），`timeline/text.rs` 只做
// `pub use` 转发，`timeline/cards|gate|view/*` 零裸中文。
// ---------------------------------------------------------------------------
pub mod timeline_text {
    //! 时间线模块专属文案（Wave C 迁入 `i18n.rs` 的集中词典）。
    //!
    //! 按 `WAVE-C-STEER-1` 纠偏：`timeline/text.rs` 的全部中文常量与格式化函数迁入
    //! `crate::i18n::timeline_text`（门禁 `$skipFilePaths` 白名单内的集中词典），
    //! 使 `timeline/text.rs` 仅保留 `pub use` 转发、渲染文件零裸中文。
    //! 语义唯一来源仍是 `design-system/soxu/pages/03-timeline-tools-and-checkpoints.md`。
    //!
    //! 本模块只做字符串拼装（纯函数），不持有任何状态。

    /// 折叠态行数读数：`6 行`（Oryn 工具卡右侧精简指标）。
    pub fn preview_line_count(lines: usize) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.preview_line_count",
            &[("lines", lines.to_string())],
        )
    }

    /// 折叠摘要行文案：`已折叠 9500 轮（#0–#9499）`。
    pub fn retention_summary_label(dropped: usize, first: usize, last: usize) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.retention_summary_label",
            &[
                ("dropped", dropped.to_string()),
                ("first", first.to_string()),
                ("last", last.to_string()),
            ],
        )
    }

    /// Oryn 工具卡类别标题（紧凑类型标题，避免「输入/输出」冗余文本）。
    pub fn tool_kind_title(kind: crate::timeline::model::ToolKind) -> String {
        use crate::timeline::model::ToolKind;
        let title = match kind {
            ToolKind::ReadGroup => crate::i18n::tr("legacy.timeline.f.tool_kind_title"),
            ToolKind::FileEdit => crate::i18n::tr("legacy.timeline.f.tool_kind_title_2"),
            ToolKind::Terminal => crate::i18n::tr("legacy.timeline.f.tool_kind_title_3"),
            ToolKind::Mcp => crate::i18n::tr("legacy.timeline.f.tool_kind_title_4"),
            ToolKind::Subagent => crate::i18n::tr("legacy.timeline.f.tool_kind_title_5"),
        };
        title.to_owned()
    }

    /// 工具调用状态标签（语义色必须配文字）。
    pub fn tool_status_label(status: soxu_protocol::ToolCallStatus) -> String {
        use soxu_protocol::ToolCallStatus;
        let label = match status {
            ToolCallStatus::Running => crate::i18n::tr("inbox.filterRunning"),
            ToolCallStatus::Succeeded => crate::i18n::tr("legacy.state.toast_success"),
            ToolCallStatus::Failed => crate::i18n::tr("status.failed"),
            ToolCallStatus::PendingApproval => crate::i18n::tr("legacy.e2.inbox_approval_pending"),
            ToolCallStatus::Cancelled => crate::i18n::tr("legacy.panel.script_cancelled"),
        };
        label.to_owned()
    }

    /// 终端退出码读数：`退出码 0`。
    pub fn tool_exit_code(code: i32) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.tool_exit_code",
            &[("code", code.to_string())],
        )
    }

    /// 时长格式：毫秒 → 一位小数秒（`400` → `0.4s`）。
    pub fn duration(ms: u64) -> String {
        format!("{:.1}s", ms as f64 / 1000.0)
    }

    /// 只读探索聚合组折叠态摘要。
    ///
    /// 设计基准：`已检索并读取 6 个文件 (aoci.code.txt, lib.rs...) · 0.4s`（03 §2 第 1 行）。
    pub fn read_group_summary(file_count: usize, preview: &[String], duration_ms: u64) -> String {
        let head = crate::i18n::tf(
            "legacy.timeline.f.read_group_summary",
            &[("file_count", file_count.to_string())],
        );
        if preview.is_empty() {
            format!("{head} · {}", duration(duration_ms))
        } else {
            format!(
                "{head} ({}) · {}",
                preview.join(", "),
                duration(duration_ms)
            )
        }
    }

    /// 文件编辑卡折叠态摘要：`修改 crates/soxu-magpie/src/lib.rs (+24 -5)`。
    pub fn file_edit_summary(path: &str, additions: u32, deletions: u32) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.file_edit_summary",
            &[
                ("path", path.to_string()),
                ("additions", additions.to_string()),
                ("deletions", deletions.to_string()),
            ],
        )
    }

    /// 终端命令卡折叠态摘要：`cargo test --workspace · ✓ 退出码 0 · 2.1s`。
    ///
    /// 退出码缺失（仍在运行）时用 `⟳ 运行中` 代替退出码段。
    pub fn terminal_summary(command: &str, exit_code: Option<i32>, duration_ms: u64) -> String {
        match exit_code {
            Some(code) => crate::i18n::tf(
                "legacy.timeline.f.terminal_summary",
                &[
                    ("command", command.to_string()),
                    ("", (if code == 0 { "✓" } else { "✗" }).to_string()),
                    ("code", code.to_string()),
                    ("", (duration(duration_ms)).to_string()),
                ],
            ),
            None => crate::i18n::tf(
                "legacy.timeline.f.terminal_summary_2",
                &[
                    ("command", command.to_string()),
                    ("", (duration(duration_ms)).to_string()),
                ],
            ),
        }
    }

    /// MCP 工具卡折叠态摘要：`aoci · aoci_maintain [Direct 工作区] · ✓ 0.3s`。
    pub fn mcp_summary(server: &str, tool: &str, route: &str, duration_ms: u64) -> String {
        format!("{server} · {tool} [{route}] · ✓ {}", duration(duration_ms))
    }

    /// 子代理委派卡折叠态摘要：`委派 pi (deepseek-v4.1-flash) · 巡检文档链接 · ⟳ 运行中`。
    pub fn subagent_summary(agent: &str, model: &str, intent: &str, running: bool) -> String {
        let tail = if running {
            crate::i18n::tr("legacy.timeline.f.subagent_summary")
        } else {
            crate::i18n::tr("legacy.timeline.f.subagent_summary_2")
        };
        crate::i18n::tf(
            "legacy.timeline.f.subagent_summary_3",
            &[
                ("agent", agent.to_string()),
                ("model", model.to_string()),
                ("intent", intent.to_string()),
                ("tail", tail.to_string()),
            ],
        )
    }

    /// Diff 截断提示：`展开剩余 128 行隐藏差异`（03 §6 第 3 行）。
    pub fn diff_expand_label(hidden_lines: usize) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.diff_expand_label",
            &[("hidden_lines", hidden_lines.to_string())],
        )
    }

    /// Diff 收起提示：`隐藏剩余 128 行`（03 §6 第 3 行降级交互）。
    pub fn diff_collapse_label(hidden_lines: usize) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.diff_collapse_label",
            &[("hidden_lines", hidden_lines.to_string())],
        )
    }

    /// 只读活动组超限提示：`展开其余 N 条探索动作`。
    pub fn activity_more_label(hidden_count: usize) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.activity_more_label",
            &[("hidden_count", hidden_count.to_string())],
        )
    }

    /// 本轮变更文件列表超限提示：`在右侧 Diff 栏查看全部 N 个文件`。
    pub fn changed_files_more_label(total: usize) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.changed_files_more_label",
            &[("total", total.to_string())],
        )
    }

    /// 终端运行中快捷操作：`终止命令`。
    pub const TERMINAL_STOP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.terminal_stop");

    /// 审批卡标题：`需要人工授权 · Bash 命令执行`。
    pub fn approval_title(tool_label: &str) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.approval_title",
            &[("tool_label", tool_label.to_string())],
        )
    }

    /// 审批卡工作区徽标：`工作区: feat/m2-cli`。
    pub fn approval_workspace(branch: &str) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.approval_workspace",
            &[("branch", branch.to_string())],
        )
    }

    /// 高危红线审批卡风险横幅（绯红描边卡的必需文案，MASTER 铁律：语义色必须配文字）。
    pub const REDLINE_BANNER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.redline_banner");

    /// 审批卡三按钮文案（顺序即呈现顺序，03 §3）。
    pub const APPROVAL_REJECT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_reject");
    /// 常规「本会话允许」按钮文案。
    pub const APPROVAL_ALLOW_SESSION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_allow_session");
    /// 主 CTA「允许一次」按钮文案（带 Enter 提示）。
    pub const APPROVAL_ALLOW_ONCE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_allow_once");

    /// 拒绝并指导的输入条占位符。
    pub const APPROVAL_GUIDANCE_PLACEHOLDER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_guidance_placeholder");

    /// 跨设备幂等消解后的单行审计记录：`已批准执行 (由 iPhone 遥控端 确认 · 22:41:08)`。
    pub fn approval_audit(action_label: &str, device: &str, clock: &str) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.approval_audit",
            &[
                ("action_label", action_label.to_string()),
                ("device", device.to_string()),
                ("clock", clock.to_string()),
            ],
        )
    }

    /// 审计动作：允许一次。
    pub const APPROVAL_AUDIT_ALLOW_ONCE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_audit_allow_once");
    /// 审计动作：本会话允许同类操作。
    pub const APPROVAL_AUDIT_ALLOW_SESSION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_audit_allow_session");
    /// 审计动作：拒绝并提交修改指引。
    pub const APPROVAL_AUDIT_REJECT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_audit_reject");
    /// 本机决议来源的设备描述。
    pub const DEVICE_LOCAL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.device_local");

    /// MCP 路由来源：Magpie 全局共享 Router。
    pub const MCP_ROUTE_SHARED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.mcp_route_shared");
    /// MCP 路由来源：当前 Worktree 专属 `direct` MCP。
    pub const MCP_ROUTE_DIRECT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.mcp_route_direct");
    /// MCP 路由来源：原生直连 MCP。
    pub const MCP_ROUTE_NATIVE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.mcp_route_native");

    /// 提问卡进度头：`问题 1 / 2 · 需你确认架构选型`。
    pub fn ask_progress(index: usize, total: usize, title: &str) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.ask_progress",
            &[
                ("", (index + 1).to_string()),
                ("total", total.to_string()),
                ("title", title.to_string()),
            ],
        )
    }

    /// 提问卡推荐项徽标。
    pub const ASK_RECOMMENDED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.ask_recommended");
    /// 提问卡自由输入占位符。
    pub const ASK_OTHER_PLACEHOLDER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.ask_other_placeholder");
    /// 提问卡上一个按钮。
    pub const ASK_PREV: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.ask_prev");
    /// 提问卡下一个按钮。
    pub const ASK_NEXT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.ask_next");
    /// 提问卡最终提交按钮。
    pub const ASK_SUBMIT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.ask_submit");

    /// 检查点锚点横条：`检查点 #04 · commit 7c4e91a · 变更 4 个文件 (+86 -14)`。
    pub fn checkpoint_label(
        ordinal: u32,
        short_commit: &str,
        files: u32,
        additions: u32,
        deletions: u32,
    ) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.checkpoint_label",
            &[
                ("ordinal", (format!("{ordinal:02}")).to_string()),
                ("short_commit", short_commit.to_string()),
                ("files", files.to_string()),
                ("additions", additions.to_string()),
                ("deletions", deletions.to_string()),
            ],
        )
    }

    /// 检查点锚点操作按钮。
    pub const CHECKPOINT_VIEW_DIFF: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.checkpoint_view_diff");
    /// 检查点回退按钮。
    pub const CHECKPOINT_REWIND: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.checkpoint_rewind");

    /// 回退三选一确认框标题（绝不静默覆写工作树，03 §4）。
    pub const REWIND_CONFIRM_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.rewind_confirm_title");

    /// `LiveSteps` 默认折叠的单行焦点微条：`实时步骤焦点 · 2/4 · 等待人工确认安全门禁`。
    pub fn live_steps_label(done: usize, total: usize, current: &str) -> String {
        if total == 0 {
            return crate::i18n::tr("legacy.timeline.f.live_steps_label").to_string();
        }
        if current.is_empty() {
            crate::i18n::tf(
                "legacy.timeline.f.live_steps_label_2",
                &[("done", done.to_string()), ("total", total.to_string())],
            )
        } else {
            crate::i18n::tf(
                "legacy.timeline.f.live_steps_label_3",
                &[
                    ("done", done.to_string()),
                    ("total", total.to_string()),
                    ("current", current.to_string()),
                ],
            )
        }
    }

    /// 导航轨悬停气泡的轮次标题：`第 4 轮`。
    pub fn rail_turn_label(index: usize) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.rail_turn_label",
            &[("", (index + 1).to_string())],
        )
    }

    /// 中栏空态文案（与 `crate::i18n` 的 `shell.panel.canvas_empty` 同义）。
    ///
    /// 帧内不构造 [`crate::i18n::I18n`]（每次都会建两张 HashMap），因此在此以静态常量
    /// 提供同一文案；`i18n.rs` 解冻后改用 `I18n::t("shell.panel.canvas_empty")` 即可。
    pub const CANVAS_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.timeline.empty");

    /// 折叠态详情行数占位：`{n} 行详情`。
    pub fn detail_line_count(lines: usize) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.detail_line_count",
            &[("lines", lines.to_string())],
        )
    }

    /// 工具卡复制摘要按钮。
    pub const COPY_SUMMARY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.copy_summary");
    /// 工具卡复制输出按钮。
    pub const COPY_OUTPUT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.copy_output");

    /// 工具输出预览小标题（失败态强调为尾部错误）。
    pub fn tool_preview_heading(target: &crate::timeline::model::ToolTarget) -> String {
        if matches!(target.status, soxu_protocol::ToolCallStatus::Failed) {
            crate::i18n::tr("legacy.timeline.f.tool_preview_heading").to_owned()
        } else {
            crate::i18n::tr("legacy.timeline.f.tool_preview_heading_2").to_owned()
        }
    }

    /// 协议未下发行的说明：`另有 N 行未由协议下发；当前仅展示真实预览，不补造输出`。
    pub fn tool_hidden_lines(hidden: u32) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.tool_hidden_lines",
            &[("hidden", hidden.to_string())],
        )
    }

    /// 协议未提供任何工具载荷时的显式空态。
    pub fn tool_no_payload() -> String {
        crate::i18n::tr("legacy.timeline.f.tool_no_payload").to_owned()
    }

    /// `Artifact` 产出卡类型标签。
    pub const ARTIFACT_LABEL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.inspector.artifact");

    /// `Artifact` 审阅状态行。
    pub fn artifact_review_pending(artifact_id: &str) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.artifact_review_pending",
            &[("artifact_id", artifact_id.to_string())],
        )
    }

    /// 提问卡缺数据时的显式空态（绝不伪造选项）。
    pub const ASK_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.ask_empty");

    /// 选项的无障碍标签：`选项 3：xxx`。
    pub fn ask_option_label(index: usize, label: &str) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.ask_option_label",
            &[("", (index + 1).to_string()), ("label", label.to_string())],
        )
    }

    /// 提问卡提交中的按钮文案。
    pub const ASK_SUBMIT_PENDING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.ask_submit_pending");

    /// 提问卡未作答错误。
    pub const ASK_ANSWER_REQUIRED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.shell.question_answer_required");

    /// 提问卡已提交审计：`{title} · 已提交 {at}`。
    pub fn ask_submitted(title: &str, submitted_at: &str) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.ask_submitted",
            &[
                ("title", title.to_string()),
                ("submitted_at", submitted_at.to_string()),
            ],
        )
    }

    /// `LiveSteps` 展开后无步骤明细时的提示。
    pub fn live_steps_no_detail() -> String {
        crate::i18n::tr("legacy.timeline.f.live_steps_no_detail").to_owned()
    }

    /// 审批卡「拒绝并指导」提交中。
    pub const APPROVAL_REJECT_PENDING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_reject_pending");
    /// 审批卡「收起拒绝指引」。
    pub const APPROVAL_REJECT_FOLD: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_reject_fold");
    /// 审批卡「本会话」提交中。
    pub const APPROVAL_SESSION_PENDING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_session_pending");
    /// 审批卡「允许一次」提交中。
    pub const APPROVAL_ONCE_PENDING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_once_pending");
    /// 审批卡「确认拒绝」提交中。
    pub const APPROVAL_CONFIRM_REJECT_PENDING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_confirm_reject_pending");
    /// 审批卡「确认拒绝」。
    pub const APPROVAL_CONFIRM_REJECT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.approval_confirm_reject");
    /// 空指导意见错误。
    pub const APPROVAL_GUIDANCE_REQUIRED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.shell.approval_guidance_required");

    /// 审批卡来源行：`来源: xxx`。
    pub fn approval_source(source: &str) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.approval_source",
            &[("source", source.to_string())],
        )
    }

    /// 导航轨悬停气泡的待确认标记。
    pub const RAIL_NEEDS_INPUT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.rail_needs_input");

    /// 导航轨悬停气泡的检查点标记：`检查点 #04`。
    pub fn checkpoint_short(ordinal: u32) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.checkpoint_short",
            &[("ordinal", (format!("{ordinal:02}")).to_string())],
        )
    }

    /// 选区浮层「引用回复」。
    pub const QUOTE_ACTION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("quote.actionQuote");
    /// 选区浮层「复制回答」。
    pub const QUOTE_COPY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("quote.copyAnswer");
    /// 选区已写入输入舱的 Toast。
    pub const QUOTE_INSERTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.quote_inserted");

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn duration_formats_one_decimal_second() {
            assert_eq!(duration(0), "0.0s");
            assert_eq!(duration(400), "0.4s");
            assert_eq!(duration(2100), "2.1s");
        }

        #[test]
        fn read_group_summary_matches_design_wording() {
            let preview = vec!["aoci.code.txt".to_string(), "lib.rs".to_string()];
            assert_eq!(
                read_group_summary(6, &preview, 400),
                "已检索并读取 6 个文件 (aoci.code.txt, lib.rs) · 0.4s"
            );
            // 无预览路径时不渲染空括号。
            assert_eq!(
                read_group_summary(0, &[], 120),
                "已检索并读取 0 个文件 · 0.1s"
            );
        }

        #[test]
        fn terminal_summary_covers_three_states() {
            assert_eq!(
                terminal_summary("cargo test --workspace", Some(0), 2100),
                "cargo test --workspace · ✓ 退出码 0 · 2.1s"
            );
            assert_eq!(
                terminal_summary("cargo clippy", Some(101), 900),
                "cargo clippy · ✗ 退出码 101 · 0.9s"
            );
            assert_eq!(
                terminal_summary("pnpm build", None, 300),
                "pnpm build · ⟳ 运行中 · 0.3s"
            );
        }

        #[test]
        fn truncation_labels_use_design_wording() {
            assert_eq!(diff_expand_label(128), "展开剩余 128 行隐藏差异");
            assert_eq!(diff_collapse_label(128), "隐藏剩余 128 行");
            assert_eq!(activity_more_label(2), "展开其余 2 条探索动作");
            assert_eq!(
                changed_files_more_label(12),
                "在右侧 Diff 栏查看全部 12 个文件"
            );
        }

        #[test]
        fn checkpoint_label_zero_pads_ordinal() {
            assert_eq!(
                checkpoint_label(4, "7c4e91a", 4, 86, 14),
                "检查点 #04 · commit 7c4e91a · 变更 4 个文件 (+86 -14)"
            );
        }

        #[test]
        fn live_steps_label_handles_empty_and_blocked() {
            assert_eq!(live_steps_label(0, 0, ""), "实时步骤焦点 · 0/0 · 暂无步骤");
            assert_eq!(live_steps_label(2, 4, ""), "实时步骤焦点 · 2/4");
            assert_eq!(
                live_steps_label(2, 4, "等待人工确认安全门禁"),
                "实时步骤焦点 · 2/4 · 等待人工确认安全门禁"
            );
        }

        #[test]
        fn approval_and_ask_labels_are_stable() {
            assert_eq!(
                approval_title("Bash 命令执行"),
                "需要人工授权 · Bash 命令执行"
            );
            assert_eq!(approval_workspace("feat/m2-cli"), "工作区: feat/m2-cli");
            assert_eq!(
                approval_audit("已批准执行", "iPhone 遥控端", "22:41:08"),
                "已批准执行 (由 iPhone 遥控端 确认 · 22:41:08)"
            );
            assert_eq!(
                ask_progress(0, 2, "需你确认架构选型"),
                "问题 1 / 2 · 需你确认架构选型"
            );
            assert_eq!(rail_turn_label(3), "第 4 轮");
        }
    }
}

/// Wave D 输入舱文案（Issue #357）。
///
/// 这些短语尚未进入 `design-system/soxu/i18n/*.json` 三语真相源（该目录由设计系统
/// 独占维护），按本文件既有「集中词典」约定先集中在此：渲染文件只引用常量，
/// 不写裸字符串；待真相源解冻后整体迁入并删除本模块。
pub mod composer_text {
    #![allow(dead_code)]
    // ---- 待发队列（MultiQueueBar） ----
    /// 队列条标题前缀。
    pub const QUEUE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.queue_title");
    /// 尚未收到 `QueueUpdated` 事件时的显式空态。
    pub const QUEUE_WAITING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.queue_waiting");
    /// 队列能力说明（协议 v1 未提供重排与暂停时保持禁用）。
    pub const QUEUE_PROTOCOL_NOTE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.queue_protocol_note");
    /// 上移优先级。
    pub const QUEUE_MOVE_UP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("queue.moveUp");
    /// 下移优先级。
    pub const QUEUE_MOVE_DOWN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("queue.moveDown");
    /// 暂停队列。
    pub const QUEUE_PAUSE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.queue_pause");
    /// 回填到编辑器。
    pub const QUEUE_REFILL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.shell.queue_refill");
    /// 提级为热纠偏。
    pub const QUEUE_PROMOTE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.queue_promote");
    /// 撤回排队项。
    pub const QUEUE_WITHDRAW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.queue_withdraw");

    /// 页脚左侧快捷投递提示。
    pub const FOOTER_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.footer_hint");
    /// 回合投递方式分段组的无障碍标签。
    pub const FOOTER_MODE_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.footer_mode_aria");

    // ---- 连接与状态微条 ----
    /// 离线重连微条标题。
    pub const OFFLINE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.offline_title");
    /// 离线重连微条说明。
    pub const OFFLINE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.offline_hint");

    // ---- 一体化 Agent · 模型 · 思考选择器 ----
    /// 选择器代理区标题。
    pub const PICKER_AGENT_SECTION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.picker_agent_section");
    /// 选择器模型区标题。
    pub const PICKER_MODEL_SECTION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.composer.model");
    /// 选择器思考区标题。
    pub const PICKER_THINKING_SECTION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.composer.thinking");
    /// 不支持独立思考档位时的默认项。
    pub const PICKER_DEFAULT_THINKING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.picker_default_thinking");
    /// 触发器无障碍标签。
    pub const PICKER_TRIGGER_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.picker_trigger_aria");
    /// 代理未声明可用模型。
    pub const PICKER_NO_MODELS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.picker_no_models");
    /// 没有已安装的原生代理。
    pub const PICKER_NO_AGENTS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.picker_no_agents");

    /// 思考档位：低。
    pub const THINKING_LOW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.thinking_low");
    /// 思考档位：中。
    pub const THINKING_MEDIUM: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.thinking_medium");
    /// 思考档位：高。
    pub const THINKING_HIGH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.thinking_high");
    /// 思考档位：极高。
    pub const THINKING_XHIGH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.thinking_xhigh");
    /// 思考档位：最高。
    pub const THINKING_MAX: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.thinking_max");

    // ---- 常驻权限与移交面板 ----
    /// 权限面板标题。
    pub const PERMISSION_MENU_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.permission_menu_title");
    /// 移交面板标题。
    pub const HANDOFF_MENU_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.handoff_menu_title");
    /// 无可用移交目标。
    pub const HANDOFF_NO_AGENT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.handoff_no_agent");
    /// 移交目标未声明模型。
    pub const HANDOFF_NO_MODEL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.handoff_no_model");
    /// 移交范围默认思考档位。
    pub const HANDOFF_DEFAULT_THINKING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.picker_default_thinking");

    // ---- `+` 菜单 ----
    /// `+` 菜单标题。
    pub const PLUS_MENU_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.composer.attach");
    /// 协议未提供该动作。
    pub const PLUS_PROTOCOL_MISSING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.plus_protocol_missing");

    // ---- 补全弹层 ----
    /// `#` 补全空态标题。
    pub const AUTOCOMPLETE_HASH_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.autocomplete_hash_unavailable");
    /// `#` 补全空态说明。
    pub const AUTOCOMPLETE_HASH_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.autocomplete_hash_hint");
    /// 补全行的无障碍标签前缀。
    pub const AUTOCOMPLETE_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.autocomplete_aria");
    /// `/` 补全浮层标题。
    pub const AUTOCOMPLETE_SLASH_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.autocomplete_slash_title");
    /// `@` 补全浮层标题。
    pub const AUTOCOMPLETE_AGENT_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.autocomplete_agent_title");

    // ---- 底部遥测与会话统计浮层 ----
    /// 统计浮层标题。
    pub const STATS_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.stats_title");
    /// 遥测空态读数。
    pub const STATS_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.stats_empty");
    /// 遥测空态说明。
    pub const STATS_EMPTY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.stats_empty_hint");
    /// 展开「更多统计」。
    pub const STATS_MORE: crate::i18n::LocalizedStr = crate::i18n::LocalizedStr::new("stats.more");
    /// 收起「更多统计」。
    pub const STATS_LESS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.stats_less");
    /// 统计浮层触发器无障碍标签。
    pub const STATS_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.stats_aria");
    /// 遥测行：轮次 / 步数。
    pub const ROW_TURNS_STEPS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("stats.turnsSteps");
    /// 遥测行：累计 Token。
    pub const ROW_TOTAL_TOKENS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("stats.totalTokens");
    /// 遥测行：API 参考费用。
    pub const ROW_API_COST: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("stats.apiCost");
    /// 遥测行：平均速度。
    pub const ROW_AVG_SPEED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("stats.avgSpeed");
    /// 遥测行：峰值速度。
    pub const ROW_PEAK_SPEED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("stats.peakSpeed");
    /// 遥测行：最近速度。
    pub const ROW_RECENT_SPEED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("stats.recentSpeed");
    /// 遥测行：缓存命中。
    pub const ROW_CACHE_HIT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("stats.cacheHit");
    /// 遥测行：缓存观察。
    pub const ROW_CACHE_NOTE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("stats.cacheNote");
    /// 遥测行：模型用时。
    pub const ROW_MODEL_TIME: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("stats.modelTime");
    /// 遥测行：工具用时。
    pub const ROW_TOOL_TIME: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("stats.toolTime");
    /// 遥测行：首 Token 延迟。
    pub const ROW_TTFT: crate::i18n::LocalizedStr = crate::i18n::LocalizedStr::new("stats.ttft");

    // ---- 内联状态与提示 ----
    /// 已发送。
    pub const STATUS_SENT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_sent");
    /// 等待守护进程确认。
    pub const STATUS_WAITING_ACK: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_waiting_ack");
    /// 空草稿不发送。
    pub const STATUS_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_empty");
    /// 无会话时不能发送。
    pub const STATUS_NO_SESSION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_no_session");
    /// 无会话时不能发送或停止。
    pub const STATUS_NO_SESSION_STOP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_no_session_stop");
    /// 无会话时不能切换权限。
    pub const STATUS_NO_SESSION_PERMISSION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_no_session_permission");
    /// 准备期禁止重复提交。
    pub const STATUS_PREPARING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_preparing");
    /// 离线下发送被阻断。
    pub const STATUS_OFFLINE_SEND: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_offline_send");
    /// 离线下停止被阻断。
    pub const STATUS_OFFLINE_STOP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_offline_stop");
    /// 离线下权限切换被阻断。
    pub const STATUS_OFFLINE_PERMISSION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_offline_permission");
    /// 队列项回填完成。
    pub const STATUS_QUEUE_REFILLED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_queue_refilled");
    /// 队列项撤回请求已提交。
    pub const STATUS_WITHDRAW_REQUESTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_withdraw_requested");
    /// 无可用 Git Diff 引用。
    pub const STATUS_NO_DIFF: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_no_diff");
    /// 已引用当前 Git Diff。
    pub const STATUS_DIFF_REFERENCED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_diff_referenced");
    /// 打开文件选择器失败前缀。
    pub const STATUS_PATH_PROMPT_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_path_prompt_failed");
    /// 文件选择结果丢失前缀。
    pub const STATUS_PATH_RESULT_LOST: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_path_result_lost");
    /// 权限切换成功前缀。
    pub const STATUS_PERMISSION_CHANGED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_permission_changed");
    /// 权限切换失败前缀。
    pub const STATUS_PERMISSION_ROLLED_BACK: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_permission_rolled_back");
    /// 原档位缺失时的回滚文案。
    pub const STATUS_PERMISSION_PREVIOUS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_permission_previous");
    /// 移交目标缺少可用模型前缀。
    pub const STATUS_HANDOFF_NO_MODEL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_handoff_no_model");
    /// 移交目标缺少可接线动作前缀。
    pub const STATUS_PLUS_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.status_plus_unavailable");

    /// 文件选择器打开失败（`{error}` 为底层原因）。
    pub fn status_path_prompt_failed(error: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.composer.status_path_prompt_failed",
            &[("error", error.to_string())],
        )
    }
    /// 文件选择结果丢失（`{error}` 为底层原因）。
    pub fn status_path_result_lost(error: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.composer.status_path_result_lost",
            &[("error", error.to_string())],
        )
    }
    /// 权限切换成功（`{level}` 为当前档位标签）。
    pub fn status_permission_changed(level: &str) -> String {
        crate::i18n::tf(
            "legacy.composer.status_permission_changed",
            &[("level", level.to_owned())],
        )
    }
    /// 权限切换失败回滚（`{level}` 为回滚后的档位标签）。
    pub fn status_permission_rolled_back(level: &str) -> String {
        crate::i18n::tf(
            "legacy.composer.status_permission_rolled_back",
            &[("level", level.to_owned())],
        )
    }
    /// 移交目标缺少可用模型（`{model}` 为目标代理标识）。
    pub fn status_handoff_no_model(model: &str) -> String {
        crate::i18n::tf(
            "legacy.composer.status_handoff_no_model",
            &[("model", model.to_owned())],
        )
    }

    /// 文件选择器打开失败的结构化来源（错误原样保留）。
    pub fn status_path_prompt_failed_source(
        error: impl std::fmt::Display,
    ) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.composer.status_path_prompt_failed")
            .with_raw("error", error.to_string())
    }
    /// 文件选择结果丢失的结构化来源（错误原样保留）。
    pub fn status_path_result_lost_source(
        error: impl std::fmt::Display,
    ) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.composer.status_path_result_lost")
            .with_raw("error", error.to_string())
    }
    /// 权限切换成功的结构化来源（档位标签按当前语言渲染）。
    pub fn status_permission_changed_source(
        level: crate::i18n::LocalizedStr,
    ) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.composer.status_permission_changed")
            .with_ui_str("level", level)
    }
    /// 权限切换失败回滚的结构化来源（档位标签按当前语言渲染）。
    pub fn status_permission_rolled_back_source(
        level: crate::i18n::LocalizedStr,
    ) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.composer.status_permission_rolled_back")
            .with_ui_str("level", level)
    }
    /// 移交目标缺少可用模型的结构化来源（模型标识原样保留）。
    pub fn status_handoff_no_model_source(
        model: impl Into<String>,
    ) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.composer.status_handoff_no_model")
            .with_raw("model", model)
    }
    /// 已加入上下文标签数量的结构化来源。
    pub fn chips_added_source(count: usize) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.composer.f.chips_added")
            .with_raw("count", count.to_string())
    }
    /// `lost-controls` 回退提示的结构化来源（原始原因逐字保留）。
    pub fn lost_controls_source(notice: impl Into<String>) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.composer.f.lost_controls")
            .with_raw("notice", notice)
    }

    /// 无工作区绑定时的会话标签。
    pub const QUICK_CHAT_LABEL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.sidebar.quick_chats");
    /// 文件选择器标题（文件）。
    pub const PICKER_PROMPT_FILES: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.picker_prompt_files");
    /// 文件选择器标题（目录）。
    pub const PICKER_PROMPT_DIRS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.shell.pick_workspace_directory");
    /// 上下文标签移除的无障碍前缀。
    pub const CHIP_REMOVE_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.chip_remove_aria");
    /// 移交胶囊的无障碍标签。
    pub const CHIP_HANDOFF_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("composer.handoffClear");
    /// 添加上下文按钮的无障碍标签。
    pub const PLUS_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.composer.attach");
    /// 选择移交代理的无障碍标签。
    pub const HANDOFF_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.handoff_aria");

    /// 已加入 `count` 个上下文标签。
    pub fn chips_added(count: usize) -> String {
        crate::i18n::tf(
            "legacy.composer.f.chips_added",
            &[("count", count.to_string())],
        )
    }

    /// 队列条标题（携带条数）。
    pub fn queue_title(count: usize) -> String {
        format!("{QUEUE_TITLE} ({count})")
    }

    /// 移交范围微开关的无障碍标签。
    pub fn handoff_scope_aria(label: &str, enabled: bool) -> String {
        crate::i18n::tf(
            "legacy.composer.f.handoff_scope_aria",
            &[
                ("label", label.to_string()),
                (
                    "",
                    (if enabled {
                        crate::i18n::tr("legacy.composer_f1.toggle_on")
                    } else {
                        crate::i18n::tr("legacy.composer.f.handoff_scope_aria_3")
                    })
                    .to_string(),
                ),
            ],
        )
    }

    /// 时长格式：`1分34秒`。
    pub fn duration_minutes_seconds(minutes: u64, seconds: u64) -> String {
        crate::i18n::tf(
            "legacy.composer.f.duration_minutes_seconds",
            &[
                ("minutes", minutes.to_string()),
                ("seconds", seconds.to_string()),
            ],
        )
    }

    /// 时长格式：`34秒`。
    pub fn duration_seconds(seconds: u64) -> String {
        crate::i18n::tf(
            "legacy.composer.f.duration_seconds",
            &[("seconds", seconds.to_string())],
        )
    }

    /// `lost-controls` 回退微提示（因切换代理或模型自动降级）。
    pub fn lost_controls(notice: &str) -> String {
        crate::i18n::tf(
            "legacy.composer.f.lost_controls",
            &[("notice", notice.to_string())],
        )
    }
}

/// Wave E2 设置、弹窗与自动化文案。
pub mod wave_e2_text {
    pub(crate) const COMMIT_SUMMARY_PLACEHOLDER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_summary_placeholder");
    pub(crate) const COMMIT_SCOPE_PLACEHOLDER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_scope_placeholder");
    pub(crate) const SCHEDULE_NAME_PLACEHOLDER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_name_placeholder");
    pub(crate) const SCHEDULE_VALUE_PLACEHOLDER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_value_placeholder");
    pub(crate) const SCHEDULE_AGENT_PLACEHOLDER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_agent_placeholder");
    pub(crate) const SCHEDULE_PROMPT_PLACEHOLDER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_prompt_placeholder");
    pub(crate) const GIT_WRITE_PROTOCOL_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.git_write_protocol_unavailable");

    pub(crate) const COMMIT_SCOPE_NONE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_scope_none");
    pub(crate) const SCHEDULE_INTERVAL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_interval");
    pub(crate) const SCHEDULE_HEARTBEAT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_heartbeat");
    pub(crate) const SCHEDULE_INTERVAL_SECONDS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_interval_seconds");
    pub(crate) const SCHEDULE_CRON_EXAMPLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_cron_example");
    pub(crate) const SCHEDULE_HEARTBEAT_SECONDS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_heartbeat_seconds");
    pub(crate) const SCHEDULE_CADENCE_REQUIRED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_cadence_required");
    pub(crate) const SCHEDULE_INTEGER_REQUIRED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_integer_required");
    #[allow(dead_code)]
    pub(crate) fn schedule_interval_invalid(error: impl std::fmt::Display) -> String {
        schedule_interval_invalid_source(error.to_string()).render()
    }
    pub(crate) fn schedule_interval_invalid_source(
        error: impl Into<String>,
    ) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.e2.f.schedule_interval_invalid")
            .with_raw("error", error)
    }
    #[allow(dead_code)]
    pub(crate) fn schedule_cron_invalid(error: impl std::fmt::Display) -> String {
        schedule_cron_invalid_source(error.to_string()).render()
    }
    pub(crate) fn schedule_cron_invalid_source(
        error: impl Into<String>,
    ) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.e2.f.schedule_cron_invalid")
            .with_raw("error", error)
    }
    #[allow(dead_code)]
    pub(crate) fn schedule_name_invalid(error: impl std::fmt::Display) -> String {
        schedule_name_invalid_source(error.to_string()).render()
    }
    pub(crate) fn schedule_name_invalid_source(
        error: impl Into<String>,
    ) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.e2.f.schedule_name_invalid")
            .with_raw("error", error)
    }
    pub(crate) fn schedule_total(first: impl std::fmt::Display) -> String {
        crate::i18n::tf("legacy.e2.f.schedule_total", &[("", (first).to_string())])
    }
    pub(crate) const SCHEDULE_CREATE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_create");
    pub(crate) const SCHEDULE_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_empty");
    pub(crate) const SCHEDULE_ACTIVE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("inbox.filterRunning");
    pub(crate) const SCHEDULE_DISABLED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_disabled");
    pub(crate) const SCHEDULE_EXPIRED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_expired");
    pub(crate) fn schedule_timing(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
        third: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.schedule_timing",
            &[
                ("", (first).to_string()),
                ("", (second).to_string()),
                ("", (third).to_string()),
            ],
        )
    }
    pub(crate) const SCHEDULE_UNPLANNED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_unplanned");
    pub(crate) fn schedule_last_run(first: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.schedule_last_run",
            &[("", (first).to_string())],
        )
    }
    pub(crate) const SCHEDULE_DISABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_disable");
    pub(crate) const SCHEDULE_RESUME: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("sidebar.restore");
    pub(crate) const SCHEDULE_RUN_NOW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_run_now");
    pub(crate) const SCHEDULE_DELETE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("common.delete");
    pub(crate) const SCHEDULE_CRON_TIMING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_cron_timing");
    pub(crate) fn schedule_expected_run(at: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.schedule_expected_run",
            &[("at", at.to_string())],
        )
    }
    pub(crate) const SCHEDULE_SUBMIT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_submit");
    pub(crate) fn schedule_every_seconds(every_seconds: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.schedule_every_seconds",
            &[("every_seconds", every_seconds.to_string())],
        )
    }
    pub(crate) fn schedule_heartbeat_seconds(every_seconds: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.schedule_heartbeat_seconds",
            &[("every_seconds", every_seconds.to_string())],
        )
    }
    pub(crate) const SECTION_APPEARANCE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.section_appearance");
    pub(crate) const SECTION_FONTS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.section_fonts");
    pub(crate) const SECTION_AGENTS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("settings.section.magpie");
    pub(crate) const SECTION_WORKSPACE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.section_workspace");
    pub(crate) const SECTION_SECURITY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("settings.section.security");
    pub(crate) const SECTION_REMOTE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("settings.section.mobile");
    pub(crate) const SECTION_SHORTCUTS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("settings.section.about");
    pub(crate) const SETTING_THEME: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_theme");
    pub(crate) const SETTING_MATERIAL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("settings.material.title");
    pub(crate) const MATERIAL_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("settings.material.hint");
    pub(crate) const SETTING_LOCALE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("appearance.languageLabel");
    pub(crate) const SETTING_ACCENT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("appearance.accentHeading");
    pub(crate) const SETTING_DENSITY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_density");
    pub(crate) const SETTING_LINE_HEIGHT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_line_height");
    pub(crate) const SETTING_TIMESTAMPS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_timestamps");
    pub(crate) const SETTING_PANEL_WIDTH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_panel_width");
    pub(crate) const SETTING_REDUCE_MOTION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_reduce_motion");
    pub(crate) const SETTING_UI_FONT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("settings.font.ui_family");
    pub(crate) const SETTING_UI_FONT_SIZE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_ui_font_size");
    pub(crate) const SETTING_CODE_FOLLOW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("settings.font.follow_ui");
    pub(crate) const SETTING_CODE_FONT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("settings.font.code_family");
    pub(crate) const SETTING_CODE_FONT_SIZE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("settings.font.code_size");
    pub(crate) const SETTING_TAB_SIZE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_tab_size");
    pub(crate) const SETTING_LINE_NUMBERS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_line_numbers");
    pub(crate) const SETTING_WRAP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_wrap");
    pub(crate) const SETTING_LIGATURES: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_ligatures");
    pub(crate) const SETTING_ENVIRONMENT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_environment");
    pub(crate) const SETTING_PROBE_INTERVAL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_probe_interval");
    pub(crate) const SETTING_COMPRESSION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_compression");
    pub(crate) const SETTING_CLI_HEALTH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_cli_health");
    pub(crate) const SETTING_DEFAULT_BRANCH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_default_branch");
    pub(crate) const SETTING_WORKTREE_LOCATION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_worktree_location");
    pub(crate) const SETTING_SHARED_CARGO: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_shared_cargo");
    pub(crate) const SETTING_CLOSE_WARNING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_close_warning");
    pub(crate) const SETTING_AUTO_CHECKPOINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_auto_checkpoint");
    pub(crate) const SETTING_COMMIT_EMOJI: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_commit_emoji");
    pub(crate) const SETTING_PERMISSION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_permission");
    pub(crate) const SETTING_COMMAND_TIMEOUT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_command_timeout");
    pub(crate) const SETTING_REDACT_HOME: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_redact_home");
    pub(crate) const SETTING_REDLINE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_redline");
    pub(crate) const SETTING_LAN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_lan");
    pub(crate) const SETTING_IDLE_LOCK: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_idle_lock");
    pub(crate) const SETTING_PAIRING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_pairing");
    pub(crate) const SETTING_DEVICES: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_devices");
    pub(crate) const SETTING_SHORTCUTS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_shortcuts");
    pub(crate) const SETTING_VERSIONS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_versions");
    pub(crate) const SETTING_ONBOARDING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_onboarding");
    pub(crate) const SETTING_PALETTE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_palette");
    pub(crate) const SETTING_RESET_ALL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.setting_reset_all");
    pub(crate) const THEME_DARK: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("appearance.themeDarkTitle");
    pub(crate) const THEME_LIGHT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("appearance.themeLightTitle");
    pub(crate) const THEME_SYSTEM: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("appearance.themeSystemTitle");
    pub(crate) const ACCENT_JADE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_jade");
    pub(crate) const ACCENT_OCEAN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_ocean");
    pub(crate) const ACCENT_VIOLET: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_violet");
    pub(crate) const ACCENT_AMBER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_amber");
    pub(crate) const ACCENT_ROSE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_rose");
    pub(crate) const ACCENT_CYAN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_cyan");
    pub(crate) const ACCENT_CUSTOM: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("appearance.accentCustom");
    pub(crate) const DENSITY_COMPACT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.state.density_compact");
    pub(crate) const DENSITY_COMFORTABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.state.density_comfortable");
    pub(crate) const DENSITY_STANDARD: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.density_standard");
    pub(crate) const DENSITY_RELAXED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.density_relaxed");
    pub(crate) const TIME_RELATIVE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.time_relative");
    pub(crate) const TIME_ABSOLUTE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.time_absolute");
    pub(crate) const WORKTREE_SIBLING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.worktree_sibling");
    pub(crate) const WORKTREE_CENTRAL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.worktree_central");
    pub(crate) const PERMISSION_PLAN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.permission_plan");
    pub(crate) const PERMISSION_READ: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.permission_read");
    pub(crate) const PERMISSION_ASK: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.permission_ask");
    pub(crate) const PERMISSION_EDIT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.permission_edit");
    pub(crate) const PERMISSION_FULL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.permission_full");
    pub(crate) const SECONDS_15: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.seconds_15");
    pub(crate) const SECONDS_30: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.seconds_30");
    pub(crate) const SECONDS_60: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.seconds_60");
    pub(crate) const ENVIRONMENT_MAGPIE_SHARED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.environment_magpie_shared");
    pub(crate) const ENVIRONMENT_STANDALONE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.environment_standalone");
    pub(crate) const ENVIRONMENT_UNKNOWN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.environment_unknown");
    pub(crate) const DIAGNOSTICS_UNPROBED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_unprobed");
    pub(crate) const ENVIRONMENT_MODE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.environment_mode_hint");
    pub(crate) const DIAGNOSTICS_RESCAN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_rescan");
    pub(crate) const PERSISTENCE_ONLY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.persistence_only");
    pub(crate) const COMPRESSION_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.compression_hint");
    pub(crate) const COMPRESSION_READ_ONLY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.compression_read_only");
    pub(crate) const DIAGNOSTICS_RESCAN_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_rescan_hint");
    pub(crate) const DIAGNOSTICS_CLI_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_cli_empty");
    pub(crate) const VERSION_UNKNOWN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.version_unknown");
    pub(crate) const CLI_INSTALLED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.cli_installed");
    pub(crate) const CLI_NOT_INSTALLED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.cli_not_installed");
    pub(crate) const THEME_MODE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.theme_mode_hint");
    pub(crate) const LOCALE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.locale_hint");
    pub(crate) const ACCENT_CUSTOM_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_custom_hint");
    pub(crate) const ACCENT_HEX_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_hex_hint");
    pub(crate) const ACCENT_HEX_FORMAT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_hex_format");
    pub(crate) const ACCENT_HEX_INVALID: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_hex_invalid");
    pub(crate) const ACCENT_HEX_APPLY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_hex_apply");
    pub(crate) const ACCENT_PRESET_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.accent_preset_hint");
    pub(crate) const DENSITY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.density_hint");
    pub(crate) const PANEL_WIDTH_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.panel_width_hint");
    pub(crate) const RESET: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.reset");
    pub(crate) const REDUCE_MOTION_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.reduce_motion_hint");
    pub(crate) const FONT_LXGW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.font_lxgw");
    pub(crate) const FONT_SYSTEM_SANS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.font_system_sans");
    pub(crate) const TAB_TWO_SPACES: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.tab_two_spaces");
    pub(crate) const TAB_FOUR_SPACES: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.tab_four_spaces");
    pub(crate) const UI_FONT_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.ui_font_hint");
    pub(crate) const UI_FONT_SIZE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.ui_font_size_hint");
    pub(crate) const CODE_FOLLOWS_UI: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.code_follows_ui");
    pub(crate) const CODE_INDEPENDENT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.code_independent");
    pub(crate) const FOLLOW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.follow");
    pub(crate) const CODE_FOLLOW_DISABLED_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.code_follow_disabled_hint");
    pub(crate) const LINE_HEIGHT_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.line_height_hint");
    pub(crate) const CODE_SIZE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.code_size_hint");
    pub(crate) const TAB_SIZE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.tab_size_hint");
    pub(crate) const LINE_NUMBERS_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.line_numbers_hint");
    pub(crate) const WRAP_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.wrap_hint");
    pub(crate) const FONT_PREVIEW_UI: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.font_preview_ui");
    pub(crate) const FONT_PREVIEW_CODE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.font_preview_code");
    pub(crate) const MINUTES_5: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.minutes_5");
    pub(crate) const MINUTES_15: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.minutes_15");
    pub(crate) const MINUTES_30: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.minutes_30");
    pub(crate) const IDLE_LOCK_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.idle_lock_hint");
    pub(crate) const PAIRING_SETTING_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_setting_hint");
    pub(crate) const OPEN_PAIRING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.open_pairing");
    pub(crate) const DEVICES_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.devices_empty");
    pub(crate) const DEVICE_REVOKED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.device_revoked");
    pub(crate) const ONLINE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.online");
    pub(crate) const OFFLINE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.offline");
    pub(crate) fn authorized_phone_list(
        online: impl std::fmt::Display,
        first: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.authorized_phone_list",
            &[("online", online.to_string()), ("", (first).to_string())],
        )
    }
    pub(crate) const SECONDS_120: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.seconds_120");
    pub(crate) const SECONDS_300: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.seconds_300");
    pub(crate) const TIME_UNLIMITED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.time_unlimited");
    pub(crate) const REDLINE_LOCKED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.redline_locked");
    pub(crate) const REDLINE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.redline_hint");
    pub(crate) const RESET_DEFAULTS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.reset_defaults");
    pub(crate) const SHORTCUT_RECORD_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_record_hint");
    pub(crate) const SURFACE_INSET: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.surface_inset");
    pub(crate) const SURFACE_CANVAS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.surface_canvas");
    pub(crate) const SURFACE_SIDEBAR: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.surface_sidebar");
    pub(crate) const SURFACE_CARD: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.surface_card");
    pub(crate) const SURFACE_RAISED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.surface_raised");
    pub(crate) const SURFACE_FLOATING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.surface_floating");
    pub(crate) const SURFACE_TERMINAL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.surface_terminal");
    pub(crate) const SHORTCUT_GROUP_SEARCH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_group_search");
    pub(crate) const SHORTCUT_GROUP_NAVIGATION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_group_navigation");
    pub(crate) const SHORTCUT_GROUP_COMPOSER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_group_composer");
    pub(crate) const SHORTCUT_SEARCH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_search");
    pub(crate) const SHORTCUT_RESULT_MOVE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_result_move");
    pub(crate) const SHORTCUT_RESULT_GROUP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_result_group");
    pub(crate) const SHORTCUT_TOGGLE_SIDEBAR: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_toggle_sidebar");
    pub(crate) const SHORTCUT_TOGGLE_INSPECTOR: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_toggle_inspector");
    pub(crate) const SHORTCUT_CYCLE_TABS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_cycle_tabs");
    pub(crate) const SHORTCUT_CLOSE_TAB: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_close_tab");
    pub(crate) const SHORTCUT_SEND: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_send");
    pub(crate) const SHORTCUT_NEWLINE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_newline");
    pub(crate) const SHORTCUT_QUEUE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_queue");
    pub(crate) const SHORTCUT_STEER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_steer");
    pub(crate) const SHORTCUT_INTERRUPT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_interrupt");
    pub(crate) const SHORTCUT_REVIEW_TAB: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_review_tab");
    pub(crate) const SHORTCUT_REVIEW_FILTER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_review_filter");
    pub(crate) const SHORTCUT_EXTRA_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.shortcut_extra_hint");
    pub(crate) const VERSIONS_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.versions_hint");
    pub(crate) fn desktop_version(first: impl std::fmt::Display) -> String {
        crate::i18n::tf("legacy.e2.f.desktop_version", &[("", (first).to_string())])
    }
    pub(crate) fn protocol_version(first: impl std::fmt::Display) -> String {
        crate::i18n::tf("legacy.e2.f.protocol_version", &[("", (first).to_string())])
    }
    pub(crate) const ONBOARDING_REOPEN_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_reopen_hint");
    pub(crate) const ONBOARDING_REOPEN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_reopen");
    pub(crate) const PALETTE_SELF_CHECK_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.palette_self_check_hint");
    pub(crate) const PALETTE_EXPAND: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.palette_expand");
    pub(crate) const PALETTE_COLLAPSE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.palette_collapse");
    pub(crate) const RESET_ALL_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.reset_all_hint");
    pub(crate) const WORKSPACE_WRITE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.workspace_write_hint");
    pub(crate) const SETTINGS_NO_MATCH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.settings_no_match");
    pub(crate) const SETTINGS_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("mobile.navSettings");
    pub(crate) const SETTINGS_CLOSE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.settings_close");
    pub(crate) const DIAGNOSTICS_COPY_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_copy_empty");
    pub(crate) const DIAGNOSTICS_COPY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_copy_hint");
    pub(crate) const DIAGNOSTICS_COPIED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_copied");
    pub(crate) const COMMIT_GATE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_gate_failed");
    pub(crate) const COMMIT_GATE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_gate_hint");
    pub(crate) const COMMIT_PLAN_STALE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_plan_stale");
    pub(crate) const GIT_REPREVIEW_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.git_repreview_hint");
    pub(crate) const REWIND_SELECT_FIRST: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_select_first");
    pub(crate) const REWIND_PLAN_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_plan_unavailable");
    pub(crate) const REWIND_REPREVIEW_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_repreview_hint");
    pub(crate) fn commit_first_line(first: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.commit_first_line",
            &[("", (first).to_string())],
        )
    }
    pub(crate) fn commit_file_count(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.commit_file_count",
            &[("", (first).to_string()), ("", (second).to_string())],
        )
    }
    pub(crate) const COMMIT_FILES_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_files_empty");
    pub(crate) const COMMIT_FIRST_LINE_GATE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_first_line_gate");
    pub(crate) const COMMIT_SCOPE_GATE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_scope_gate");
    pub(crate) const COMMIT_PATH_GATE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_path_gate");
    pub(crate) const COMMIT_SECRET_GATE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_secret_gate");
    pub(crate) const COMMIT_FORMAT_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_format_hint");
    pub(crate) const COMMIT_PLAN_IDLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_plan_idle");
    pub(crate) const COMMIT_PLAN_LOADING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_plan_loading");
    pub(crate) fn commit_plan_identity(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
        third: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.commit_plan_identity",
            &[
                ("", (first).to_string()),
                ("", (second).to_string()),
                ("", (third).to_string()),
            ],
        )
    }
    pub(crate) fn plan_blocker(first: impl std::fmt::Display) -> String {
        crate::i18n::tf("legacy.e2.f.plan_blocker", &[("", (first).to_string())])
    }
    pub(crate) fn commit_plan_requirements(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.commit_plan_requirements",
            &[("", (first).to_string()), ("", (second).to_string())],
        )
    }
    pub(crate) const YES: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.yes");
    pub(crate) const NO: crate::i18n::LocalizedStr = crate::i18n::LocalizedStr::new("legacy.e2.no");
    pub(crate) fn commit_plan_expiry(first: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.commit_plan_expiry",
            &[("", (first).to_string())],
        )
    }
    pub(crate) const COMMIT_PREVIEW_GATE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_preview_gate_hint");
    pub(crate) const COMMIT_SELECTION_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_selection_hint");
    pub(crate) const COMMIT_PREVIEW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_preview");
    pub(crate) const COMMIT_EXECUTE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_execute");
    pub(crate) const DIAGNOSTICS_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_unavailable");
    pub(crate) const HISTORY_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_unavailable");
    pub(crate) const CAPABILITY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.capability_hint");
    pub(crate) const PAIRING_CLAIMED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_claimed");
    pub(crate) const PAIRING_CLAIM_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_claim_failed");
    pub(crate) const HISTORY_UNGROUPED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_ungrouped");
    pub(crate) const HISTORY_TURNS_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_turns_unavailable");
    pub(crate) const DIAGNOSTICS_METRICS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_metrics");
    pub(crate) const DIAGNOSTICS_MODE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_mode");
    pub(crate) const DIAGNOSTICS_GATEWAY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_gateway");
    pub(crate) const DIAGNOSTICS_MCP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_mcp");
    pub(crate) const DIAGNOSTICS_SKILLS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_skills");
    pub(crate) const CLI_HEALTH_MATRIX: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.cli_health_matrix");
    pub(crate) const ENV_PRESENCE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.env_presence");
    pub(crate) const ENV_PRESENT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.env_present");
    pub(crate) const ENV_ABSENT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.env_absent");
    pub(crate) const GIT_STATUS_LOADED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.git_status_loaded");
    pub(crate) const GIT_STATUS_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.git_status_failed");
    pub(crate) const GIT_TARGET_MISMATCH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.git_target_mismatch");
    pub(crate) const COMMIT_STATS_UNKNOWN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_stats_unknown");
    pub(crate) const COMMIT_BODY_PLACEHOLDER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_body_placeholder");
    pub(crate) const REWIND_SCOPE_CHECKPOINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_scope_checkpoint");
    pub(crate) const REWIND_SCOPE_SAFETY_TREE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_scope_safety_tree");
    pub(crate) const REWIND_SCOPE_SAFETY_INDEX: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_scope_safety_index");
    pub(crate) const REWIND_SAFETY_ID: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_safety_id");
    pub(crate) fn commit_toggle_file(path: &str) -> String {
        crate::i18n::tf(
            "legacy.e2.f.commit_toggle_file",
            &[("path", path.to_string())],
        )
    }
    pub(crate) const INBOX_APPROVAL_PENDING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.inbox_approval_pending");
    pub(crate) const INBOX_ANSWER_PENDING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.inbox_answer_pending");
    pub(crate) const ALL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("inbox.filterAll");
    pub(crate) const INBOX_APPROVAL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("mobile.navApprovals");
    pub(crate) const INBOX_QUESTION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.inbox_question");
    pub(crate) fn rewind_checkpoint_label(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.rewind_checkpoint_label",
            &[("", (first).to_string()), ("", (second).to_string())],
        )
    }
    pub(crate) const INBOX_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.inbox_title");
    pub(crate) fn unread_count(first: impl std::fmt::Display) -> String {
        crate::i18n::tf("legacy.e2.f.unread_count", &[("", (first).to_string())])
    }
    pub(crate) const INBOX_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.inbox_empty");
    pub(crate) const READ: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.read");
    pub(crate) const UNREAD: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.unread");
    pub(crate) fn inbox_project_session(
        project: impl std::fmt::Display,
        session_id: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.inbox_project_session",
            &[
                ("project", project.to_string()),
                ("session_id", session_id.to_string()),
            ],
        )
    }
    pub(crate) fn inbox_session(session_id: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.inbox_session",
            &[("session_id", session_id.to_string())],
        )
    }
    pub(crate) const INBOX_JUMP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.inbox_jump");
    pub(crate) const INBOX_MARK_READ: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.inbox_mark_read");
    pub(crate) const LAN_ADDRESS_REDACTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.lan_address_redacted");
    pub(crate) const ENVIRONMENT_MAGPIE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.environment_magpie");
    pub(crate) const PROBE_AVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.probe_available");
    pub(crate) const PROBE_MISSING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.probe_missing");
    pub(crate) const PROBE_UNREADABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.probe_unreadable");
    pub(crate) const PROBE_INVALID: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.probe_invalid");
    pub(crate) const PROBE_UNCHECKED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.probe_unchecked");
    pub(crate) const DIAGNOSTICS_PRIVACY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_privacy");
    pub(crate) const DIAGNOSTICS_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_title");
    pub(crate) const DIAGNOSTICS_COPY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.timeline.copy_summary");
    pub(crate) const DIAGNOSTICS_IDLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_idle");
    pub(crate) const DIAGNOSTICS_LOADING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_loading");
    pub(crate) fn gateway_reachable_latency(latency: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.gateway_reachable_latency",
            &[("latency", latency.to_string())],
        )
    }
    pub(crate) const GATEWAY_REACHABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.gateway_reachable");
    pub(crate) const GATEWAY_UNREACHABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.gateway_unreachable");
    pub(crate) const GATEWAY_UNCHECKED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.gateway_unchecked");
    pub(crate) fn mcp_counts(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.mcp_counts",
            &[("", (first).to_string()), ("", (second).to_string())],
        )
    }
    pub(crate) fn skill_counts(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.skill_counts",
            &[("", (first).to_string()), ("", (second).to_string())],
        )
    }
    pub(crate) fn inspector_mcp_entries(mcp_label: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.inspector_mcp_entries",
            &[("mcp_label", mcp_label.to_string())],
        )
    }
    pub(crate) fn inspector_skill_entries(label: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.inspector_skill_entries",
            &[("label", label.to_string())],
        )
    }
    pub(crate) const THINKING_SUPPORT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.thinking_support");
    pub(crate) const STEER_SUPPORT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.composer.steer");
    pub(crate) const HISTORY_SUPPORT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_support");
    pub(crate) const HISTORY_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_title");
    pub(crate) const HISTORY_FETCH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_fetch");
    pub(crate) const CLI_CAPABILITY_MISSING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.cli_capability_missing");
    pub(crate) const HISTORY_IDLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_idle");
    pub(crate) const HISTORY_LOADING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_loading");
    pub(crate) const HISTORY_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_empty");
    pub(crate) fn environment_summary(first: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.environment_summary",
            &[("", (first).to_string())],
        )
    }
    pub(crate) fn gateway_summary(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.gateway_summary",
            &[("", (first).to_string()), ("", (second).to_string())],
        )
    }
    pub(crate) const REACHABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.reachable");
    pub(crate) const UNREACHABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.unreachable");
    pub(crate) fn mcp_summary(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
        third: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.mcp_summary",
            &[
                ("", (first).to_string()),
                ("", (second).to_string()),
                ("", (third).to_string()),
            ],
        )
    }
    pub(crate) fn skill_summary(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
        third: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.skill_summary",
            &[
                ("", (first).to_string()),
                ("", (second).to_string()),
                ("", (third).to_string()),
            ],
        )
    }
    pub(crate) const ONBOARDING_SKIP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_skip");
    pub(crate) const ONBOARDING_PREVIOUS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_previous");
    pub(crate) const ONBOARDING_MAGPIE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_magpie");
    pub(crate) const ONBOARDING_STANDALONE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_standalone");
    pub(crate) const ONBOARDING_CLI_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_cli_empty");
    pub(crate) const PAIRING_CODE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_code");
    pub(crate) const PAIRING_LOADING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_loading");
    pub(crate) const PAIRING_QR_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_qr_hint");
    pub(crate) const PAIRING_REFRESH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_refresh");
    pub(crate) const PAIRING_LAN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_lan");
    pub(crate) const PAIRING_RELAY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_relay");
    pub(crate) const PAIRING_LAN_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_lan_hint");
    pub(crate) const PAIRING_RELAY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_relay_hint");
    pub(crate) const PAIRING_SUBMIT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_submit");
    pub(crate) const PAIRING_INPUT_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_input_hint");
    pub(crate) fn paired_device_count(
        first: impl std::fmt::Display,
        second: impl std::fmt::Display,
    ) -> String {
        crate::i18n::tf(
            "legacy.e2.f.paired_device_count",
            &[("", (first).to_string()), ("", (second).to_string())],
        )
    }
    pub(crate) const DEVICE_REVOKE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.device_revoke");
    pub(crate) const MODAL_CLOSE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.modal_close");
    pub(crate) const SEARCH_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.search_empty");
    pub(crate) const REWIND_SAFETY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_safety_hint");
    pub(crate) const REWIND_SELECT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_select");
    pub(crate) const REWIND_CHECKPOINT_IDLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_checkpoint_idle");
    pub(crate) const REWIND_CHECKPOINT_LOADING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_checkpoint_loading");
    pub(crate) const REWIND_CHECKPOINT_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_checkpoint_empty");
    pub(crate) const REWIND_PLAN_IDLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_plan_idle");
    pub(crate) const REWIND_PLAN_LOADING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_plan_loading");
    pub(crate) fn rewind_worktree_count(first: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.rewind_worktree_count",
            &[("", (first).to_string())],
        )
    }
    pub(crate) fn rewind_index_count(first: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.rewind_index_count",
            &[("", (first).to_string())],
        )
    }
    pub(crate) fn rewind_safety_size(first: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.rewind_safety_size",
            &[("", (first).to_string())],
        )
    }
    pub(crate) fn rewind_plan_expiry(first: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.rewind_plan_expiry",
            &[("", (first).to_string())],
        )
    }
    pub(crate) const REWIND_ACKNOWLEDGED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_acknowledged");
    pub(crate) const REWIND_ACKNOWLEDGE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_acknowledge");
    pub(crate) const REWIND_PREVIEW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_preview");
    pub(crate) const REWIND_EXECUTE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_execute");
    pub(crate) const REWIND_EXECUTION_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_execution_hint");
    pub(crate) const SCHEDULE_FIELDS_REQUIRED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_fields_required");
    pub(crate) const QUICK_CHAT_CREATED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.quick_chat_created");
    pub(crate) const SESSION_CREATED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.session_created");
    pub(crate) const WORKBENCH_REFRESHED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.workbench_refreshed");
    pub(crate) const TURN_SUBMITTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.turn_submitted");
    pub(crate) const TURN_STOP_REQUESTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.turn_stop_requested");
    pub(crate) const SESSION_CAPABILITIES_CHANGED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.session_capabilities_changed");
    pub(crate) const QUEUED_MESSAGE_CANCELLED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.queued_message_cancelled");
    pub(crate) const QUEUED_MESSAGE_PROMOTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.queued_message_promoted");
    pub(crate) const APPROVAL_SUBMITTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.approval_submitted");
    pub(crate) const USER_INPUT_SUBMITTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.user_input_submitted");
    pub(crate) const DIFF_LIST_REFRESHED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diff_list_refreshed");
    pub(crate) const DIFF_PATCH_LOADED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diff_patch_loaded");
    pub(crate) const FILES_LOADED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.files_loaded");
    pub(crate) const SCRIPTS_REFRESHED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.scripts_refreshed");
    pub(crate) const SCRIPT_RUN_REQUESTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.script_run_requested");
    pub(crate) const SCRIPT_STOP_REQUESTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.script_stop_requested");
    pub(crate) const TERMINAL_OPENED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.terminal_opened");
    pub(crate) const SCRIPT_STATUS_LOADED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.script_status_loaded");
    pub(crate) const TERMINAL_RESIZED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.terminal_resized");
    pub(crate) const TERMINAL_INPUT_SENT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.terminal_input_sent");
    pub(crate) const WORKSPACE_OPENED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.workspace_opened");
    pub(crate) const DIAGNOSTICS_REFRESHED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_refreshed");
    pub(crate) const HISTORY_LOADED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_loaded");
    pub(crate) const CHECKPOINTS_LOADED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.checkpoints_loaded");
    pub(crate) const REWIND_PLAN_CREATED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_plan_created");
    pub(crate) const REWIND_EXECUTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_executed");
    pub(crate) const COMMIT_PLAN_CREATED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_plan_created");
    pub(crate) const COMMIT_EXECUTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_executed");
    pub(crate) const PAIRING_OFFER_CREATED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_offer_created");
    pub(crate) const DEVICE_REVOKE_DONE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.device_revoke_done");
    pub(crate) const SCHEDULE_CREATED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_created");
    pub(crate) const SCHEDULE_UPDATED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_updated");
    pub(crate) const RPC_COMPLETED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rpc_completed");
    pub(crate) const QUICK_CHAT_CREATE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.quick_chat_create_failed");
    pub(crate) const SESSION_CREATE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.session_create_failed");
    pub(crate) const WORKBENCH_REFRESH_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.workbench_refresh_failed");
    pub(crate) const TURN_SUBMIT_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.turn_submit_failed");
    pub(crate) const TURN_STOP_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.turn_stop_failed");
    pub(crate) const SESSION_CAPABILITIES_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.session_capabilities_failed");
    pub(crate) const QUEUED_MESSAGE_CANCEL_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.queued_message_cancel_failed");
    pub(crate) const QUEUED_MESSAGE_PROMOTE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.queued_message_promote_failed");
    pub(crate) const APPROVAL_SUBMIT_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.approval_submit_failed");
    pub(crate) const USER_INPUT_SUBMIT_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.user_input_submit_failed");
    pub(crate) const DIFF_LIST_REFRESH_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diff_list_refresh_failed");
    pub(crate) const DIFF_PATCH_LOAD_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diff_patch_load_failed");
    pub(crate) const FILES_LOAD_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.files_load_failed");
    pub(crate) const SCRIPTS_REFRESH_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.scripts_refresh_failed");
    pub(crate) const SCRIPT_RUN_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.script_run_failed");
    pub(crate) const SCRIPT_STOP_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.script_stop_failed");
    pub(crate) const TERMINAL_OPEN_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.terminal_open_failed");
    pub(crate) const SCRIPT_STATUS_LOAD_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.script_status_load_failed");
    pub(crate) const TERMINAL_RESIZE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.terminal_resize_failed");
    pub(crate) const TERMINAL_OPERATION_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.terminal_operation_failed");
    pub(crate) const WORKSPACE_OPEN_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.workspace_open_failed");
    pub(crate) const DIAGNOSTICS_REFRESH_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.diagnostics_refresh_failed");
    pub(crate) const HISTORY_LOAD_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_load_failed");
    pub(crate) const CHECKPOINTS_LOAD_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.checkpoints_load_failed");
    pub(crate) const REWIND_PLAN_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_plan_failed");
    pub(crate) const REWIND_EXECUTE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rewind_execute_failed");
    pub(crate) const COMMIT_PLAN_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_plan_failed");
    pub(crate) const COMMIT_EXECUTE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.commit_execute_failed");
    pub(crate) const PAIRING_OFFER_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_offer_failed");
    pub(crate) const DEVICE_REVOKE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.device_revoke_failed");
    pub(crate) const SCHEDULE_CREATE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_create_failed");
    pub(crate) const SCHEDULE_UPDATE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_update_failed");
    pub(crate) const RPC_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rpc_failed");
    #[allow(dead_code)]
    pub(crate) fn requests_interrupted(reason: impl std::fmt::Display) -> String {
        requests_interrupted_source(reason.to_string()).render()
    }
    pub(crate) fn requests_interrupted_source(
        reason: impl Into<String>,
    ) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.e2.f.requests_interrupted")
            .with_raw("reason", reason)
    }
    pub(crate) const RPC_INTERRUPTED_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.rpc_interrupted_hint");

    // ── R1b：配对二维码示意区、认领门控与引导持久化反馈 ──
    pub(crate) const PAIRING_QR_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("header.pair");
    pub(crate) const PAIRING_QR_MATRIX_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_qr_matrix_hint");
    pub(crate) const PAIRING_OFFER_PAYLOAD: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_offer_payload");
    pub(crate) const PAIRING_CLAIM_PENDING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_claim_pending");
    pub(crate) const PAIRING_CLAIM_PENDING_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_claim_pending_hint");
    pub(crate) const PAIRING_CLAIM_OFFLINE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_claim_offline_hint");
    pub(crate) fn pairing_claimed_device(name: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.pairing_claimed_device",
            &[("name", name.to_string())],
        )
    }
    pub(crate) fn pairing_claimed_device_source(
        name: impl Into<String>,
    ) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.e2.f.pairing_claimed_device")
            .with_raw("name", name)
    }
    pub(crate) const PAIRING_CLAIM_ACK_MISSING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.pairing_claim_ack_missing");
    pub(crate) const DEVICE_REVOKE_OFFLINE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.device_revoke_offline_hint");
    pub(crate) const DEVICE_REVOKE_BUSY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.device_revoke_busy_hint");
    pub(crate) const ONBOARDING_PERSIST_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_persist_failed");
    pub(crate) const ONBOARDING_RESET_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_reset_failed");
    pub(crate) const ONBOARDING_PROJECT_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_project_hint");
    pub(crate) const ONBOARDING_PROJECT_PICK: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_project_pick");
    pub(crate) const ONBOARDING_PROJECT_CLONE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_project_clone");
    pub(crate) const ONBOARDING_PROJECT_INIT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_project_init");
    pub(crate) const ONBOARDING_PROJECT_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_project_unavailable");
    pub(crate) const ONBOARDING_PAIRING_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_pairing_hint");
    pub(crate) const ONBOARDING_PAIRING_CODE_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.onboarding_pairing_code_empty");
    pub(crate) fn onboarding_pairing_code(code: impl std::fmt::Display) -> String {
        crate::i18n::tf(
            "legacy.e2.f.onboarding_pairing_code",
            &[("code", code.to_string())],
        )
    }

    // ── R1b：原生历史只读边界与诊断降级提示 ──
    pub(crate) const HISTORY_RESUME: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_resume");
    pub(crate) const HISTORY_FORK: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_fork");
    pub(crate) const HISTORY_WRITE_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.history_write_unavailable");
    pub(crate) const HISTORY_READ_ONLY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.permission_read");

    // ── R1b：调度第 6 个 RPC、能力门控与模板 ──
    pub(crate) const SCHEDULE_EDIT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("queue.edit");
    pub(crate) const SCHEDULE_SECTION_TIMED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_section_timed");
    pub(crate) const SCHEDULE_SECTION_HEARTBEAT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_heartbeat");
    pub(crate) const SCHEDULE_TEMPLATE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_template_title");
    pub(crate) const SCHEDULE_TEMPLATE_NIGHTLY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_template_nightly");
    pub(crate) const SCHEDULE_TEMPLATE_WEEKLY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_template_weekly");
    pub(crate) const SCHEDULE_TEMPLATE_IDLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_template_idle");
    pub(crate) const SCHEDULE_TEMPLATE_NIGHTLY_PROMPT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_template_nightly_prompt");
    pub(crate) const SCHEDULE_TEMPLATE_WEEKLY_PROMPT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_template_weekly_prompt");
    pub(crate) const SCHEDULE_TEMPLATE_IDLE_PROMPT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_template_idle_prompt");
    pub(crate) const SCHEDULE_CAPABILITY_MISSING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_capability_missing");
    pub(crate) const SCHEDULE_HEARTBEAT_MISSING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_heartbeat_missing");
    pub(crate) const SCHEDULE_RUN_LOG_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_run_log_unavailable");
    pub(crate) const SCHEDULE_UPDATE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.schedule_update_hint");

    // ── R1b：分诊分组与批量已读 ──
    pub(crate) const INBOX_ALL_READ: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("inbox.markAllRead");
    pub(crate) const INBOX_ATTENTION_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.inbox_attention_unavailable");
    pub(crate) const INBOX_UNGROUPED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.e2.inbox_ungrouped");
}

/// 右栏检视器（Wave E1 `#359`）用户可见文案的唯一来源。
///
/// 渲染文件与状态机只引用本模块常量/函数，不写裸中文字面量：
/// `scripts/verify-gui-hygiene.ps1` 会把渲染文件里的裸中文、Unicode 占位图标与
/// `text_ghost` 业务文案判为违例，本模块是唯一豁免点（与 [`text`] 同一策略）。
/// 待 `design-system/soxu/i18n/*.json` 解冻后再整体迁入生成物。
pub mod right_panel_text {
    // ---- 页签与面板 ----
    /// 页签：变更对比。
    pub const TAB_DIFF: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.inspector.diff");
    /// 页签：产物。
    pub const TAB_ARTIFACT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.inspector.artifact");
    /// 页签：工作区文件。
    pub const TAB_FILES: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.tab_files");
    /// 页签：脚本。
    pub const TAB_SCRIPTS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.inspector.scripts");
    /// 页签：终端。
    pub const TAB_TERMINAL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.inspector.terminal");
    /// 页签头无障碍角色名。
    pub const TAB_LIST_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.tab_list_aria");
    /// 右栏根区域无障碍名。
    pub const PANEL_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.panel_aria");
    /// 行的陈旧提示（清单刚更新）。
    pub const ROW_STALE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.row_stale");

    // ---- 通用控件 ----
    /// 重试。
    pub const COMMON_RETRY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("common.retry");
    /// 刷新。
    pub const COMMON_REFRESH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.shell.refresh");
    /// 关闭。
    pub const COMMON_CLOSE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.window.close");
    /// 确认。
    pub const COMMON_CONFIRM: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("common.confirm");
    /// 取消。
    pub const COMMON_CANCEL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("common.cancel");
    /// 复制。
    pub const COMMON_COPY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("common.copy");
    /// 提交（打开提交模态）。
    pub const COMMIT_ACTION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.commit_action");
    /// 条目计数徽标：`N 项`。
    pub fn item_count(count: usize) -> String {
        crate::i18n::tf("legacy.panel.f.item_count", &[("count", count.to_string())])
    }

    // ---- Diff 基准与视图形态 ----
    /// 基准：未提交改动。
    pub const DIFF_BASE_UNCOMMITTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("inspector.baseUncommitted");
    /// 基准：对比某个引用。
    pub fn diff_base_ref(reference: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.diff_base_ref",
            &[("reference", reference.to_string())],
        )
    }
    /// 基准：对比某个检查点。
    pub fn diff_base_checkpoint(id: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.diff_base_checkpoint",
            &[("id", id.to_string())],
        )
    }
    /// 基准下拉的无障碍名。
    pub const DIFF_BASE_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_base_aria");
    /// 基准下拉的标签。
    pub const DIFF_BASE_LABEL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_base_label");
    /// 检查点候选的分组标题。
    pub const DIFF_BASE_GROUP_CHECKPOINTS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.timeline.checkpoint");
    /// 检查点清单尚未读取。
    pub const CKPT_IDLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ckpt_idle");
    /// 检查点清单读取中。
    pub const CKPT_LOADING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ckpt_loading");
    /// 检查点清单不可用。
    pub const CKPT_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ckpt_unavailable");
    /// 会话还没有检查点。
    pub const CKPT_EMPTY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ckpt_empty");
    /// 检查点候选标签：`#4 · 86 文件`。
    pub fn ckpt_item(turn: u32, files: u32) -> String {
        crate::i18n::tf(
            "legacy.panel.f.ckpt_item",
            &[("turn", turn.to_string()), ("files", files.to_string())],
        )
    }
    /// 检查点对比概览标题。
    pub const CKPT_COMPARE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ckpt_compare_title");
    /// 检查点对比摘要：`86 文件 +120 -32`。
    pub fn ckpt_compare_summary(files: usize, added: u32, deleted: u32) -> String {
        crate::i18n::tf(
            "legacy.panel.f.ckpt_compare_summary",
            &[
                ("files", files.to_string()),
                ("added", added.to_string()),
                ("deleted", deleted.to_string()),
            ],
        )
    }
    /// 检查点对比覆盖不完整。
    pub const CKPT_COMPARE_INCOMPLETE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ckpt_compare_incomplete");
    /// 检查点对比未展开（只统计已覆盖文件）。
    pub const CKPT_COMPARE_IDLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ckpt_compare_idle");

    /// 视图形态：单栏。
    pub const DIFF_MODE_UNIFIED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.inspector.unified");
    /// 视图形态：双栏。
    pub const DIFF_MODE_SPLIT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.inspector.split");
    /// 窄面板强制回落单栏的提示。
    pub const DIFF_SPLIT_NARROW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_split_narrow");
    /// 双栏左右两侧的列标题。
    pub const DIFF_SPLIT_OLD: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_split_old");
    /// 双栏右侧列标题。
    pub const DIFF_SPLIT_NEW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_split_new");

    /// 差异过长截断提示。
    pub fn diff_truncated(lines: usize) -> String {
        crate::i18n::tf(
            "legacy.panel.f.diff_truncated",
            &[("lines", lines.to_string())],
        )
    }

    // ---- Diff 文件行与空态 ----
    /// 空态：尚未读取变更。
    pub const DIFF_IDLE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_idle_title");
    /// 空态说明。
    pub const DIFF_IDLE_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_idle_desc");
    /// 空态修复建议。
    pub const DIFF_IDLE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_idle_hint");
    /// 加载态标题。
    pub const DIFF_LOADING_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_loading_title");
    /// 加载态说明。
    pub const DIFF_LOADING_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_loading_desc");
    /// 失败态标题。
    pub const DIFF_FAILED_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_failed_title");
    /// 能力缺失态标题。
    pub const DIFF_UNAVAILABLE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_unavailable_title");
    /// 无变更态标题。
    pub const DIFF_EMPTY_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_empty_title");
    /// 无变更态说明。
    pub const DIFF_EMPTY_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_empty_desc");
    /// 失败态修复建议。
    pub const DIFF_FAIL_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.shell.unexpected_rpc_hint");
    /// 过滤无结果标题。
    pub const DIFF_FILTERED_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_filtered_title");
    /// 过滤无结果说明。
    pub const DIFF_FILTERED_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_filtered_desc");
    /// 行统计：二进制。
    pub const DIFF_STAT_BINARY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_stat_binary");
    /// 行统计：服务端未给出。
    pub const DIFF_STAT_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_stat_unavailable");

    // ---- 单文件补丁态 ----
    /// 空态：选择文件。
    pub const PATCH_IDLE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.patch_idle_title");
    /// 空态说明。
    pub const PATCH_IDLE_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.patch_idle_desc");
    /// 加载态标题。
    pub const PATCH_LOADING_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.patch_loading_title");
    /// 加载态说明。
    pub const PATCH_LOADING_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.patch_loading_desc");
    /// 失败态标题。
    pub const PATCH_FAILED_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.patch_failed_title");
    /// 能力缺失态标题。
    pub const PATCH_UNAVAILABLE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.patch_unavailable_title");
    /// 就绪态标题（仅调试断言路径使用）。
    pub const PATCH_READY_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.patch_ready_title");
    /// 就绪态不应进入空态卡片的调试断言。
    pub const PATCH_READY_DEBUG: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.patch_ready_debug");

    /// 跳过原因：预算。
    pub const SKIP_BUDGET_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.skip_budget_title");
    /// 跳过原因说明：预算。
    pub const SKIP_BUDGET_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.skip_budget_desc");
    /// 跳过原因：二进制。
    pub const SKIP_BINARY_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.skip_binary_title");
    /// 跳过原因说明：二进制。
    pub const SKIP_BINARY_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.skip_binary_desc");
    /// 跳过原因：无差异。
    pub const SKIP_UNCHANGED_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.skip_unchanged_title");
    /// 跳过原因说明：无差异。
    pub const SKIP_UNCHANGED_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.skip_unchanged_desc");
    /// 跳过原因：编码。
    pub const SKIP_ENCODING_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.skip_encoding_title");
    /// 跳过原因说明：编码。
    pub const SKIP_ENCODING_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.skip_encoding_desc");

    // ---- Files 页签 ----
    /// 符号链接不可打开。
    pub const FILE_BLOCKED_SYMLINK: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.file_blocked_symlink");
    /// 子模块不可打开。
    pub const FILE_BLOCKED_SUBMODULE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.file_blocked_submodule");
    /// 目录需要展开。
    pub const FILE_BLOCKED_DIR: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.file_blocked_dir");
    /// 被忽略徽标。
    pub const FILE_IGNORED_BADGE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.file_ignored_badge");
    /// 截断原因：条目预算。
    pub const FILE_INCOMPLETE_ENTRY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.file_incomplete_entry");
    /// 截断原因：深度预算。
    pub const FILE_INCOMPLETE_DEPTH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.file_incomplete_depth");
    /// 截断原因：字节预算。
    pub const FILE_INCOMPLETE_BYTES: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.file_incomplete_bytes");
    /// 截断原因：路径不可表示。
    pub const FILE_INCOMPLETE_PATH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.file_incomplete_path");
    /// 截断提示标题。
    pub const FILES_TRUNCATED_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_truncated_title");
    /// 截断提示说明。
    pub fn files_truncated_desc(reasons: &str, entries: u32, mib: u64, depth: u32) -> String {
        crate::i18n::tf(
            "legacy.panel.f.files_truncated_desc",
            &[
                ("reasons", reasons.to_string()),
                ("entries", entries.to_string()),
                ("mib", mib.to_string()),
                ("depth", depth.to_string()),
            ],
        )
    }
    /// 截断提示修复建议。
    pub const FILES_TRUNCATED_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_truncated_hint");
    /// 空态：尚未载入。
    pub const FILES_IDLE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_idle_title");
    /// 空态说明。
    pub const FILES_IDLE_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_idle_desc");
    /// 空态修复建议。
    pub const FILES_IDLE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_idle_hint");
    /// 能力缺失标题。
    pub const FILES_UNAVAILABLE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_unavailable_title");
    /// 失败标题。
    pub const FILES_FAILED_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_failed_title");
    /// 加载态标题。
    pub const FILES_LOADING_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_loading_title");
    /// 加载态说明。
    pub const FILES_LOADING_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_loading_desc");
    /// 过滤无结果标题。
    pub const FILES_FILTERED_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.diff_filtered_title");
    /// 过滤无结果说明。
    pub const FILES_FILTERED_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_filtered_desc");
    /// 空工作区标题。
    pub const FILES_EMPTY_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_empty_title");
    /// 空工作区说明。
    pub const FILES_EMPTY_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.files_empty_desc");

    // ---- Scripts 页签 ----
    /// 运行态：排队中。
    pub const SCRIPT_QUEUED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_queued");
    /// 运行态：运行中。
    pub const SCRIPT_RUNNING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("inbox.filterRunning");
    /// 运行态：停止中。
    pub const SCRIPT_STOPPING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_stopping");
    /// 运行态：已退出。
    pub const SCRIPT_EXITED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_exited");
    /// 运行态：失败。
    pub const SCRIPT_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("status.failed");
    /// 运行态：已取消。
    pub const SCRIPT_CANCELLED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_cancelled");
    /// 运行态：尚未运行。
    pub const SCRIPT_NOT_RUNNING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_not_running");
    /// 运行态：等待服务端确认。
    pub const SCRIPT_PENDING_ACK: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_pending_ack");
    /// 风险：低。
    pub const RISK_LOW: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.thinking_low");
    /// 风险：中。
    pub const RISK_MEDIUM: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.thinking_medium");
    /// 风险：高。
    pub const RISK_HIGH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.composer.thinking_high");
    /// 风险：严重。
    pub const RISK_CRITICAL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.risk_critical");
    /// 风险徽标：`风险 高`。
    pub fn risk_badge(label: &str) -> String {
        crate::i18n::tf("legacy.panel.f.risk_badge", &[("label", label.to_string())])
    }
    /// 风险等级：`高 级`。
    pub fn risk_level(label: &str) -> String {
        crate::i18n::tf("legacy.panel.f.risk_level", &[("label", label.to_string())])
    }
    /// 工作目录：工作区根。
    pub const SCRIPT_WORKDIR_ROOT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_workdir_root");
    /// 工作目录：子目录。
    pub fn script_workdir_sub(relative: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.script_workdir_sub",
            &[("relative", relative.to_string())],
        )
    }
    /// 生命周期相位与快照状态不一致的调试断言。
    pub const SCRIPT_PHASE_MISMATCH: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_phase_mismatch");
    /// 启动确认标题。
    pub fn script_confirm_start(name: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.script_confirm_start",
            &[("name", name.to_string())],
        )
    }
    /// 启动确认正文。
    pub fn script_confirm_start_detail(risk: &str, workdir: &str, command: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.script_confirm_start_detail",
            &[
                ("risk", risk.to_string()),
                ("workdir", workdir.to_string()),
                ("command", command.to_string()),
            ],
        )
    }
    /// 强制停止确认标题。
    pub fn script_confirm_force(name: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.script_confirm_force",
            &[("name", name.to_string())],
        )
    }
    /// 强制停止确认正文。
    pub const SCRIPT_CONFIRM_FORCE_DETAIL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_confirm_force_detail");
    /// 空态：尚未读取清单。
    pub const SCRIPT_EMPTY_IDLE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_idle_title");
    /// 空态说明。
    pub const SCRIPT_EMPTY_IDLE_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_idle_desc");
    /// 空态修复建议。
    pub const SCRIPT_EMPTY_IDLE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_idle_hint");
    /// 加载态标题。
    pub const SCRIPT_EMPTY_LOADING_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_loading_title");
    /// 加载态说明。
    pub const SCRIPT_EMPTY_LOADING_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_loading_desc");
    /// 失败标题。
    pub const SCRIPT_EMPTY_FAILED_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_failed_title");
    /// 能力缺失标题。
    pub const SCRIPT_EMPTY_UNAVAILABLE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_unavailable_title");
    /// 权限不足标题。
    pub const SCRIPT_EMPTY_DENIED_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_denied_title");
    /// 清单为空标题。
    pub const SCRIPT_EMPTY_NONE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_none_title");
    /// 未找到清单标题。
    pub const SCRIPT_EMPTY_NO_MANIFEST_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_no_manifest_title");
    /// 清单里没有可运行脚本。
    pub fn script_manifest_empty(manifest: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.script_manifest_empty",
            &[("manifest", manifest.to_string())],
        )
    }
    /// 未找到清单的修复建议。
    pub const SCRIPT_EMPTY_NO_MANIFEST_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_empty_no_manifest_hint");
    /// 退出码徽标。
    pub fn script_exit_code(code: i32) -> String {
        crate::i18n::tf(
            "legacy.timeline.f.tool_exit_code",
            &[("code", code.to_string())],
        )
    }
    /// 退出码未知。
    pub const SCRIPT_EXIT_UNKNOWN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_exit_unknown");
    /// 耗时徽标。
    pub fn script_duration(text: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.script_duration",
            &[("text", text.to_string())],
        )
    }
    /// 耗时未知。
    pub const SCRIPT_DURATION_UNKNOWN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_duration_unknown");
    /// 时长：`34秒`。
    pub fn duration_seconds(seconds: u64) -> String {
        crate::i18n::tf(
            "legacy.composer.f.duration_seconds",
            &[("seconds", seconds.to_string())],
        )
    }
    /// 时长：`1分34秒`。
    pub fn duration_minutes_seconds(minutes: u64, seconds: u64) -> String {
        crate::i18n::tf(
            "legacy.composer.f.duration_minutes_seconds",
            &[
                ("minutes", minutes.to_string()),
                ("seconds", seconds.to_string()),
            ],
        )
    }
    /// 时长：`850毫秒`。
    pub fn duration_millis(millis: u64) -> String {
        crate::i18n::tf(
            "legacy.panel.f.duration_millis",
            &[("millis", millis.to_string())],
        )
    }
    /// 脚本详情标题。
    pub const SCRIPT_DETAIL_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_detail_title");
    /// 详情字段：脚本。
    pub const SCRIPT_FIELD_NAME: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.inspector.scripts");
    /// 详情字段：命令。
    pub const SCRIPT_FIELD_COMMAND: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_field_command");
    /// 详情字段：风险。
    pub const SCRIPT_FIELD_RISK: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_field_risk");
    /// 详情字段：工作目录。
    pub const SCRIPT_FIELD_WORKDIR: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_field_workdir");
    /// 详情字段：类型。
    pub const SCRIPT_FIELD_KIND: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_field_kind");
    /// 详情：常驻服务。
    pub const SCRIPT_KIND_SERVICE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_kind_service");
    /// 详情：一次性。
    pub const SCRIPT_KIND_ONESHOT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_kind_oneshot");
    /// 详情字段：超时。
    pub const SCRIPT_FIELD_TIMEOUT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_field_timeout");
    /// 常驻脚本没有超时。
    pub const SCRIPT_TIMEOUT_NONE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_timeout_none");
    /// 超时秒数。
    pub fn script_timeout_seconds(seconds: u64) -> String {
        crate::i18n::tf(
            "legacy.panel.f.script_timeout_seconds",
            &[("seconds", seconds.to_string())],
        )
    }
    /// 详情字段：运行 ID。
    pub const SCRIPT_FIELD_RUN_ID: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_field_run_id");
    /// 详情字段：状态。
    pub const SCRIPT_FIELD_STATE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_field_state");
    /// 详情字段：退出码。
    pub const SCRIPT_FIELD_EXIT_CODE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_field_exit_code");
    /// 退出码未知（详情）。
    pub const SCRIPT_EXIT_CODE_UNKNOWN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_exit_code_unknown");
    /// 耗时未知（详情）。
    pub const SCRIPT_DURATION_UNKNOWN_DETAIL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_duration_unknown_detail");
    /// 详情字段：耗时。
    pub const SCRIPT_FIELD_DURATION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_field_duration");
    /// 详情字段：运行。
    pub const SCRIPT_FIELD_RUN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_field_run");
    /// 详情：尚未运行。
    pub const SCRIPT_RUN_NONE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_run_none");
    /// 详情读取失败。
    pub const SCRIPT_DETAIL_ERROR: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_detail_error");
    /// 详情行无障碍名。
    pub fn script_detail_aria(name: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.script_detail_aria",
            &[("name", name.to_string())],
        )
    }
    /// 动作：详情。
    pub const SCRIPT_ACTION_DETAIL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_action_detail");
    /// 动作：温和停止。
    pub const SCRIPT_ACTION_STOP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_action_stop");
    /// 动作：强制停止。
    pub const SCRIPT_ACTION_FORCE_STOP: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_action_force_stop");
    /// 动作：启动。
    pub const SCRIPT_ACTION_RUN: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_action_run");
    /// 过滤无结果标题。
    pub const SCRIPT_FILTERED_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_filtered_title");
    /// 过滤无结果说明。
    pub const SCRIPT_FILTERED_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.script_filtered_desc");

    // ---- Terminal 页签 ----
    /// 状态：未连接。
    pub const TERM_STATUS_IDLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_status_idle");
    /// 状态：正在打开。
    pub const TERM_STATUS_OPENING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_status_opening");
    /// 状态：运行中。
    pub const TERM_STATUS_RUNNING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("inbox.filterRunning");
    /// 状态：进程已退出。
    pub const TERM_STATUS_EXITED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_status_exited");
    /// 状态：会话已关闭。
    pub const TERM_STATUS_CLOSED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_status_closed");
    /// 状态：连接失败。
    pub const TERM_STATUS_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_status_failed");
    /// 状态：能力未开启。
    pub const TERM_STATUS_CAPABILITY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_status_capability");
    /// 状态：权限不足。
    pub const TERM_STATUS_DENIED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_status_denied");
    /// 未运行时的重连提示。
    pub const TERM_HINT_RECONNECT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_hint_reconnect");
    /// 退出态说明。
    pub const TERM_EXITED_SUMMARY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_exited_summary");
    /// 退出态修复建议。
    pub const TERM_EXITED_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_exited_hint");
    /// 重连分界线。
    pub const TERM_REOPENED_NOTICE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_reopened_notice");
    /// 服务端关闭说明。
    pub const TERM_CLOSED_BY_SERVER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_closed_by_server");
    /// 失败摘要。
    pub const TERM_FAILED_SUMMARY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_failed_summary");
    /// 失败修复建议。
    pub const TERM_FAILED_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_failed_hint");
    /// 序号缺口说明。
    pub fn term_sequence_gap(last_sequence: u64, seen: u64) -> String {
        term_sequence_gap_source(last_sequence, seen).render()
    }
    pub fn term_sequence_gap_source(last_sequence: u64, seen: u64) -> crate::i18n::LocalizedSource {
        crate::i18n::LocalizedSource::new("legacy.panel.f.term_sequence_gap")
            .with_raw("last_sequence", last_sequence.to_string())
            .with_raw("seen", seen.to_string())
    }
    /// 软退出说明。
    pub const TERM_EXITED_SOFT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_exited_soft");
    /// 本地关闭标题。
    pub const TERM_CLOSED_LOCAL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_status_closed");
    /// 本地关闭说明。
    pub const TERM_CLOSED_LOCAL_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_closed_local_hint");
    /// 用户主动关闭。
    pub const TERM_CLOSED_BY_USER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_closed_by_user");
    /// 尺寸同步失败。
    pub const TERM_RESIZE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_resize_failed");
    /// 本地清屏提示。
    pub const TERM_CLEARED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_cleared");
    /// 关闭原因：客户端请求。
    pub const TERM_CLOSE_CLIENT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_close_client");
    /// 关闭原因：空闲超时。
    pub const TERM_CLOSE_IDLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_close_idle");
    /// 关闭原因：守护进程。
    pub const TERM_CLOSE_DAEMON: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_close_daemon");
    /// 关闭原因：错误。
    pub const TERM_CLOSE_ERROR: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_close_error");
    /// 输出缓冲截断提示。
    pub fn term_buffer_truncated(dropped: u64) -> String {
        crate::i18n::tf(
            "legacy.panel.f.term_buffer_truncated",
            &[("dropped", dropped.to_string())],
        )
    }
    /// 工具栏：重连。
    pub const TERM_ACTION_RECONNECT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_action_reconnect");
    /// 工具栏：清屏。
    pub const TERM_ACTION_CLEAR: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_action_clear");
    /// 工具栏：粘贴。
    pub const TERM_ACTION_PASTE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_action_paste");
    /// 快捷键提示。
    pub const TERM_HINT_KEYS: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_hint_keys");
    /// 终端输出区无障碍名。
    pub const TERM_OUTPUT_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_output_aria");
    /// 空态标题。
    pub const TERM_EMPTY_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_empty_title");
    /// 空态说明。
    pub const TERM_EMPTY_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_empty_desc");
    /// 空态修复建议。
    pub const TERM_EMPTY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_empty_hint");
    /// 门控标题。
    pub const TERM_GATE_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_gate_title");
    /// 门控：无工作区。
    pub const TERM_GATE_WORKSPACE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_gate_workspace");
    /// 门控修复：无工作区。
    pub const TERM_GATE_WORKSPACE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_gate_workspace_hint");
    /// 门控：未连接。
    pub const TERM_GATE_CONNECTION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_gate_connection");
    /// 门控修复：未连接。
    pub const TERM_GATE_CONNECTION_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_gate_connection_hint");
    /// 门控：能力缺失。
    pub const TERM_GATE_CAPABILITY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_gate_capability");
    /// 门控修复：能力缺失。
    pub const TERM_GATE_CAPABILITY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.term_gate_capability_hint");

    // ---- 产物（Artifact）页签 ----
    /// 空态标题。
    pub const ART_EMPTY_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_empty_title");
    /// 空态说明。
    pub const ART_EMPTY_DESC: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_empty_desc");
    /// 空态修复建议。
    pub const ART_EMPTY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_empty_hint");
    /// 列表标题。
    pub const ART_LIST_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_list_title");
    /// 详情标题。
    pub const ART_DETAIL_TITLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_detail_title");
    /// 复制动作。
    pub const ART_COPY: crate::i18n::LocalizedStr = crate::i18n::LocalizedStr::new("common.copy");
    /// 复制禁用原因。
    pub const ART_COPY_DISABLED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_copy_disabled");
    /// 复制成功。
    pub const ART_COPIED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_copied");
    /// 审阅态：待审阅。
    pub const ART_PENDING: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_pending");
    /// 审阅态：已批准。
    pub const ART_APPROVED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("artifact.approved");
    /// 审阅态：已标注。
    pub const ART_NOTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_noted");
    /// 只读边界说明。
    pub const ART_READONLY_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_readonly_hint");
    /// 联动边界说明（渲染在列表底部）。
    pub const ART_SOURCE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.art_source_hint");

    // ---- 检查点清单与对比 ----
    /// 检查点清单：能力缺失。
    pub const CHECKPOINTS_UNAVAILABLE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.checkpoints_unavailable");
    /// 检查点清单：能力缺失修复建议。
    pub const CHECKPOINTS_UNAVAILABLE_HINT: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.checkpoints_unavailable_hint");
    /// 检查点清单：需要先选中工作区。
    pub const CHECKPOINTS_WORKSPACE_REQUIRED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.checkpoints_workspace_required");
    /// 检查点对比：无工作区会话。
    pub const CP_MISSING_WORKSPACE: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.cp_missing_workspace");
    /// 检查点对比：会话缺失。
    pub const CP_MISSING_SESSION: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.cp_missing_session");
    /// 检查点失败后的重试。
    pub const CKPT_RETRY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("common.retry");
    /// 基准下拉中的检查点对比重试项。
    pub const CKPT_COMPARE_RETRY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ckpt_compare_retry");
    /// 当前对比端点对：`#4 -> #1`。
    pub fn ckpt_endpoints(from: &str, to: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.ckpt_endpoints",
            &[("from", from.to_string()), ("to", to.to_string())],
        )
    }

    /// 终端输出缺口的行内标记。
    pub fn term_output_gap(missing: u64) -> String {
        crate::i18n::tf(
            "legacy.panel.f.term_output_gap",
            &[("missing", missing.to_string())],
        )
    }

    /// 请求结局：检查点清单刷新成功。
    pub const CHECKPOINTS_LISTED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.checkpoints_listed");
    /// 请求结局：检查点对比读取成功。
    pub const CHECKPOINTS_COMPARED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.checkpoints_compared");
    /// 请求结局：检查点清单读取失败。
    pub const CHECKPOINTS_LIST_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.checkpoints_list_failed");
    /// 请求结局：检查点对比读取失败。
    pub const CHECKPOINTS_COMPARE_FAILED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.checkpoints_compare_failed");

    // ---- 行级内联批注 ----
    /// 输入条占位。
    pub const ANN_PLACEHOLDER: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ann_placeholder");
    /// 确认附着。
    pub const ANN_CONFIRM: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ann_confirm");
    /// 取消。
    pub const ANN_CANCEL: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("common.cancel");
    /// 附着成功的可见反馈。
    pub const ANN_CONFIRMED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ann_confirmed");
    /// 复制意见。
    pub const ANN_COPY: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.ann_copy");
    /// 行批注无障碍名。
    pub fn ann_row_aria(line: u32) -> String {
        crate::i18n::tf("legacy.panel.f.ann_row_aria", &[("line", line.to_string())])
    }
    /// 批注计数徽标。
    pub fn ann_count(count: usize) -> String {
        crate::i18n::tf("legacy.panel.f.ann_count", &[("count", count.to_string())])
    }
    /// 批注已附着提示（含文件与行）。
    pub fn ann_attached(path: &str, line: u32, side: &str) -> String {
        format!("{path}:{line} ({side})")
    }
    /// 删除批注的无障碍名称。
    pub fn ann_remove(anchor: &str) -> String {
        crate::i18n::tf(
            "legacy.panel.f.ann_remove",
            &[("anchor", anchor.to_string())],
        )
    }

    /// 分隔条无障碍名称。
    pub const SPLITTER_SIDEBAR: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.splitter_sidebar");
    /// 分隔条无障碍名称。
    pub const SPLITTER_INSPECTOR: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.splitter_inspector");
    /// 分隔条当前宽度的无障碍读数。
    pub fn splitter_width(width: f32) -> String {
        crate::i18n::tf(
            "legacy.panel.f.splitter_width",
            &[("width", (format!("{width:.0}")).to_string())],
        )
    }

    // ---- 全宽审阅 ----
    /// 全宽审阅按钮文案。
    pub const REVIEW_FULL_WIDTH_ON: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("shell.inspector.maximize");
    /// 还原按钮文案。
    pub const REVIEW_FULL_WIDTH_OFF: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.review_full_width_off");
    /// 全宽审阅无障碍名。
    pub const REVIEW_FULL_WIDTH_ARIA: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.review_full_width_aria");
    /// 抽屉态下全宽审阅的禁用原因（同时作为可见提示）。
    pub const REVIEW_FULL_WIDTH_DRAWER_DISABLED: crate::i18n::LocalizedStr =
        crate::i18n::LocalizedStr::new("legacy.panel.review_full_width_drawer_disabled");
}

// Wave F1 视觉卫生：渲染层中文文案的集中词典（`raw-cjk` 检查的唯一豁免点）。
//
// 本模块只收纳「无需运行期切换语言」的稳定文案、诊断说明与无障碍名称；需要三语切换的
// 交互文案仍走 `design-system/soxu/i18n/*.json` 生成的 [`crate::i18n::MsgKey`]，不得在此重复。

/// 渲染层文案分组词典。
pub mod wave_f1_text {
    use std::fmt::Display;

    /// 输入舱（`composer`）文案。
    pub mod composer {
        use super::Display;

        /// 快捷指令芯片：规划。
        pub const CHIP_PLAN: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.chip_plan");
        /// 快捷指令芯片说明：规划。
        pub const CHIP_PLAN_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.chip_plan_desc");
        /// 快捷指令芯片：审阅。
        pub const CHIP_REVIEW: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.chip_review");
        /// 快捷指令芯片说明：审阅。
        pub const CHIP_REVIEW_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.chip_review_desc");
        /// 快捷指令芯片：全仓门禁。
        pub const CHIP_GATE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.chip_gate");
        /// 快捷指令芯片说明：全仓门禁。
        pub const CHIP_GATE_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.chip_gate_desc");
        /// 快捷指令芯片：压缩上下文。
        pub const CHIP_COMPACT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.chip_compact");
        /// 快捷指令芯片说明：压缩上下文。
        pub const CHIP_COMPACT_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.chip_compact_desc");
        /// 快捷指令芯片：检查点。
        pub const CHIP_CHECKPOINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.timeline.checkpoint");
        /// 快捷指令芯片说明：检查点。
        pub const CHIP_CHECKPOINT_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.chip_checkpoint_desc");
        /// 快捷指令芯片：移交。
        pub const CHIP_HANDOFF: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("composer.handoff");
        /// 快捷指令芯片说明：移交。
        pub const CHIP_HANDOFF_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.chip_handoff_desc");

        /// `+` 菜单：源码片段。
        pub const MENU_SNIPPET: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.menu_snippet");
        /// `+` 菜单：目录。
        pub const MENU_FOLDER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.menu_folder");
        /// `+` 菜单：最近终端输出。
        pub const MENU_TERMINAL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.menu_terminal");
        /// `+` 菜单：图片或本地文件。
        pub const MENU_IMAGE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.menu_image");

        /// 变更药丸文案：`3 个文件已更改 +47 -4`。
        pub fn changes_pill(
            files: impl Display,
            additions: impl Display,
            deletions: impl Display,
        ) -> String {
            crate::i18n::tf(
                "legacy.composer_f1.f.changes_pill",
                &[
                    ("files", files.to_string()),
                    ("additions", additions.to_string()),
                    ("deletions", deletions.to_string()),
                ],
            )
        }

        /// 变更药丸无障碍文案：`查看 3 个变更文件的 Diff`。
        pub fn changes_aria(files: impl Display) -> String {
            crate::i18n::tf(
                "legacy.composer_f1.f.changes_aria",
                &[("files", files.to_string())],
            )
        }

        /// 内容列与输入舱上限一致性的编译期守卫说明。
        pub const WIDTH_TOKEN_GUARD: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.width_token_guard");

        /// 权限按钮无障碍文案：`执行权限：询问确认（Alt+P 循环）`。
        pub fn permission_aria(label: &str) -> String {
            crate::i18n::tf(
                "legacy.composer_f1.f.permission_aria",
                &[("label", label.to_string())],
            )
        }

        /// 权限按钮悬停说明：中文标签 + 完整语义 + 循环快捷键。
        pub fn permission_hint(label: &str, description: &str) -> String {
            crate::i18n::tf(
                "legacy.composer_f1.f.permission_hint",
                &[
                    ("label", label.to_string()),
                    ("description", description.to_string()),
                ],
            )
        }

        /// 权限档位：只读规划。
        pub const PERMISSION_PLAN: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_plan");
        /// 权限档位说明：只读规划。
        pub const PERMISSION_PLAN_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_plan_desc");
        /// 权限档位：只读分析。
        pub const PERMISSION_ANALYZE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_analyze");
        /// 权限档位说明：只读分析。
        pub const PERMISSION_ANALYZE_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_analyze_desc");
        /// 权限档位：询问确认。
        pub const PERMISSION_ASK: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_ask");
        /// 权限档位说明：询问确认。
        pub const PERMISSION_ASK_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_ask_desc");
        /// 权限档位：自动编辑。
        pub const PERMISSION_EDIT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.e2.permission_edit");
        /// 权限档位说明：自动编辑。
        pub const PERMISSION_EDIT_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_edit_desc");
        /// 权限档位：完全授权。
        pub const PERMISSION_FULL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_full");
        /// 权限档位说明：完全授权。
        pub const PERMISSION_FULL_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_full_desc");
        /// 权限档位：自主运行。
        pub const PERMISSION_AUTO: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_auto");
        /// 权限档位说明：自主运行。
        pub const PERMISSION_AUTO_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.permission_auto_desc");

        /// 移交范围开关：摘要轮次。
        pub const SCOPE_SUMMARY_TURNS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.scope_summary_turns");
        /// 移交范围开关：未提交 Diff 路径。
        pub const SCOPE_DIFF_PATHS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.scope_diff_paths");
        /// 移交范围开关：新建独立 Worktree。
        pub const SCOPE_SPAWN_WORKTREE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.scope_spawn_worktree");
        /// 未指定思考强度时的默认值。
        pub const THINKING_DEFAULT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer.picker_default_thinking");
        /// 移交范围开关：已开启状态词。
        pub const TOGGLE_ON: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.toggle_on");
        /// 移交范围开关：未开启状态词。
        pub const TOGGLE_OFF: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer_f1.toggle_off");
        /// 思考强度：低。
        pub const EFFORT_LOW: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer.thinking_low");
        /// 思考强度：中。
        pub const EFFORT_MEDIUM: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer.thinking_medium");
        /// 思考强度：高。
        pub const EFFORT_HIGH: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer.thinking_high");
        /// 思考强度：极高。
        pub const EFFORT_XHIGH: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer.thinking_xhigh");
        /// 思考强度：最高。
        pub const EFFORT_MAX: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.composer.thinking_max");
    }

    /// 守护进程连接（`daemon`）文案。
    pub mod daemon {
        use super::Display;

        /// 端点解析失败提示（`{addr}` 为原始输入，`{example}` 为合法示例）。
        pub fn endpoint_parse_failed(addr: impl std::fmt::Debug, example: &str) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.endpoint_parse_failed",
                &[
                    ("addr", (format!("{addr:?}")).to_string()),
                    ("example", example.to_string()),
                ],
            )
        }

        /// 未跟踪/忽略路径未纳入比较的提示。
        pub fn untracked_paths_note(count: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.untracked_paths_note",
                &[("count", count.to_string())],
            )
        }

        /// 清单不完整：端点覆盖。
        pub const INCOMPLETE_ENDPOINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.incomplete_endpoint");
        /// 清单不完整：Diff 预算。
        pub const INCOMPLETE_DIFF_BUDGET: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.incomplete_diff_budget");
        /// 清单不完整：端点覆盖与 Diff 预算同时触顶。
        pub const INCOMPLETE_BOTH: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.incomplete_both");
        /// 清单不完整：条目数达客户端上限。
        pub const INCOMPLETE_ENTRY_BUDGET: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.incomplete_entry_budget");
        /// 清单不完整：深度达服务端上限。
        pub const INCOMPLETE_DEPTH_BUDGET: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.incomplete_depth_budget");
        /// 清单不完整：路径总字节达服务端上限。
        pub const INCOMPLETE_BYTE_BUDGET: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.incomplete_byte_budget");
        /// 清单不完整：存在无法表示为目标平台路径的条目。
        pub const INCOMPLETE_PATH_UNREPRESENTABLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.panel.file_incomplete_path");
        /// 清单不完整标题。
        pub const MANIFEST_INCOMPLETE_TITLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.manifest_incomplete_title");
        /// 清单不完整处置建议。
        pub const MANIFEST_INCOMPLETE_REMEDIATION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.manifest_incomplete_remediation");
        /// 文件清单已截断标题。
        pub const MANIFEST_TRUNCATED_TITLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.panel.files_truncated_title");
        /// 文件清单已截断处置建议。
        pub const MANIFEST_TRUNCATED_REMEDIATION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.panel.files_truncated_hint");
        /// 补丁缺失摘要。
        pub const PATCH_MISSING_SUMMARY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.patch_missing_summary");
        /// 补丁缺失处置建议。
        pub const PATCH_MISSING_REMEDIATION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.unexpected_rpc_hint");
        /// 通用重试建议（多处复用）。
        pub const RETRY_WITH_REQUEST_ID: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell.unexpected_rpc_hint");

        /// 请求失败：服务端拒绝但未给原因。
        pub const REJECTED_WITHOUT_REASON: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.rejected_without_reason");
        /// 请求失败：本次操作未生效。
        pub const NOT_APPLIED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.not_applied");
        /// 请求失败：界面不会把未生效请求当作已完成。
        pub const NOT_APPLIED_DETAIL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.not_applied_detail");
        /// 请求失败：成功响应缺少结果载荷。
        pub const MISSING_PAYLOAD: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.missing_payload");
        /// 请求失败：未连接。
        pub const NOT_CONNECTED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.not_connected");
        /// 请求失败处置：未连接。
        pub const NOT_CONNECTED_REMEDIATION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.not_connected_remediation");
        /// 请求失败：连接中断。
        pub fn transport_interrupted(reason: impl Display) -> String {
            transport_interrupted_source(reason.to_string()).render()
        }
        pub fn transport_interrupted_source(
            reason: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.daemon.f.transport_interrupted")
                .with_raw("reason", reason)
        }
        /// 连接中断原因本身也是 UI 结构化文案时，模板与原因一起按当前语言重渲染。
        pub fn transport_interrupted_ui_source(
            reason: crate::i18n::LocalizedSource,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.daemon.f.transport_interrupted")
                .with_ui("reason", reason)
        }
        /// 请求失败处置：连接中断。
        pub const TRANSPORT_REMEDIATION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.transport_remediation");
        /// 请求失败：超时。
        pub const TIMEOUT_SUMMARY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.timeout_summary");
        /// 请求失败处置：超时。
        pub const TIMEOUT_REMEDIATION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.timeout_remediation");
        /// 请求失败：连接仍在追平。
        pub const CATCH_UP_BUSY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_busy");
        /// 请求失败处置：连接仍在追平。
        pub const CATCH_UP_BUSY_REMEDIATION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_busy_remediation");
        /// 请求未能送达后台（`{message}` 为底层原因）。
        pub fn busy_unreachable(message: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.busy_unreachable",
                &[("message", message.to_string())],
            )
        }
        /// 请求失败处置：未能送达后台。
        pub const BUSY_REMEDIATION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.busy_remediation");
        /// 后台命令通道已满。
        pub const COMMAND_CHANNEL_FULL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.command_channel_full");
        /// 后台连接线程/运行时创建失败（`{error}` 为底层原因）。
        pub fn connection_thread_failed(error: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.connection_thread_failed",
                &[("error", error.to_string())],
            )
        }
        /// 后台连接运行时创建失败（`{error}` 为底层原因）。
        pub fn runtime_build_failed(error: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.runtime_build_failed",
                &[("error", error.to_string())],
            )
        }
        /// 断开原因：应用关闭连接。
        pub const REASON_APP_SHUTDOWN: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.reason_app_shutdown");
        /// 断开原因：用户请求重连。
        pub const REASON_USER_RECONNECT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.reason_user_reconnect");

        /// 握手总预算耗尽（`{stage}` 为阶段名）。
        pub fn handshake_budget_exhausted(stage: &str) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.handshake_budget_exhausted",
                &[("stage", stage.to_string())],
            )
        }
        /// 握手阶段超出截止时间（`{stage}` 为阶段名）。
        pub fn handshake_stage_timeout(stage: &str) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.handshake_stage_timeout",
                &[("stage", stage.to_string())],
            )
        }
        /// 守护进程要求配对（`{code}` 为 HTTP 状态码）。
        pub fn pairing_required(code: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.pairing_required",
                &[("code", code.to_string())],
            )
        }
        /// 守护进程握手返回非 2xx 状态码。
        pub fn handshake_http_error(code: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.handshake_http_error",
                &[("code", code.to_string())],
            )
        }
        /// 无法连接守护进程。
        pub fn connect_failed(error: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.connect_failed",
                &[("error", error.to_string())],
            )
        }
        /// 握手帧序列化失败。
        pub fn hello_serialize_failed(error: impl Display) -> String {
            hello_serialize_failed_source(error.to_string()).render()
        }
        pub fn hello_serialize_failed_source(
            error: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.daemon.f.hello_serialize_failed")
                .with_raw("error", error)
        }
        /// 发送握手帧失败。
        pub fn hello_send_failed(error: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.hello_send_failed",
                &[("error", error.to_string())],
            )
        }
        /// 握手读取失败。
        pub fn handshake_read_failed(error: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.handshake_read_failed",
                &[("error", error.to_string())],
            )
        }
        /// 协议版本不一致（`{daemon}` / `{client}` 为双方版本）。
        pub fn protocol_mismatch(daemon: impl Display, client: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.protocol_mismatch",
                &[
                    ("daemon", daemon.to_string()),
                    ("client", client.to_string()),
                ],
            )
        }
        /// 无法构造刷新握手。
        pub const REFRESH_HELLO_BUILD_FAILED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.refresh_hello_build_failed");
        /// 副连接协议版本与客户端不一致。
        pub const REFRESH_PROTOCOL_MISMATCH: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.refresh_protocol_mismatch");
        /// 守护进程拒绝副连接握手。
        pub const REFRESH_HELLO_REJECTED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.refresh_hello_rejected");
        /// 副连接握手期间连接关闭。
        pub const REFRESH_CLOSED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.refresh_closed");
        /// 副连接刷新握手超时。
        pub const REFRESH_TIMEOUT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.refresh_timeout");
        /// 握手阶段连接关闭。
        pub const HANDSHAKE_CLOSED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.handshake_closed");
        /// 守护进程拒绝握手。
        pub const HANDSHAKE_REJECTED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.handshake_rejected");

        /// 快照刷新失败：保持主连接。
        pub const SNAPSHOT_KEEP_CONNECTION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.snapshot_keep_connection");
        /// 快照刷新失败：重同步期间到达的快照未应用。
        pub const SNAPSHOT_DROPPED_WHILE_RESYNC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.snapshot_dropped_while_resync");
        /// 快照刷新处置建议。
        pub const SNAPSHOT_RETRY_LATER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.snapshot_retry_later");

        /// 请求序列化失败。
        pub fn request_serialize_failed(error: impl Display) -> String {
            request_serialize_failed_source(error.to_string()).render()
        }
        pub fn request_serialize_failed_source(
            error: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.daemon.f.request_serialize_failed")
                .with_raw("error", error)
        }
        /// 本地错误提示。
        pub const LOCAL_ERROR_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.local_error_hint");
        /// 请求发送失败。
        pub fn request_send_failed(error: impl Display) -> String {
            crate::i18n::tf(
                "legacy.daemon.f.request_send_failed",
                &[("error", error.to_string())],
            )
        }
        /// 请求发送超时。
        pub const REQUEST_SEND_TIMEOUT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.request_send_timeout");
        /// 已有刷新正在进行。
        pub const SNAPSHOT_REFRESH_BUSY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.snapshot_refresh_busy");
        /// 副连接与主连接不是同一守护进程。
        pub const SNAPSHOT_DAEMON_MISMATCH: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.snapshot_daemon_mismatch");
        /// 主连接已收到更新内容，本次快照未应用。
        pub const SNAPSHOT_STALE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.snapshot_stale");

        /// 请求写入失败，连接已重建。
        pub const WRITE_FAILED_RECONNECTED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.write_failed_reconnected");
        /// 事件缓冲溢出，已重新握手取快照。
        pub const BUFFER_OVERFLOW_RESYNC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.buffer_overflow_resync");
        /// 守护进程关闭了连接。
        pub const DAEMON_CLOSED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.daemon_closed");
        /// 连接读取失败。
        pub fn read_failed(error: impl Display) -> String {
            read_failed_source(error.to_string()).render()
        }
        pub fn read_failed_source(error: impl Into<String>) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.daemon.f.read_failed")
                .with_raw("error", error)
        }
        /// 追平请求序列化失败。
        pub fn catch_up_serialize_failed(error: impl Display) -> String {
            catch_up_serialize_failed_source(error.to_string()).render()
        }
        pub fn catch_up_serialize_failed_source(
            error: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.daemon.f.catch_up_serialize_failed")
                .with_raw("error", error)
        }
        /// 追平请求发送失败。
        pub fn catch_up_send_failed(error: impl Display) -> String {
            catch_up_send_failed_source(error.to_string()).render()
        }
        pub fn catch_up_send_failed_source(
            error: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.daemon.f.catch_up_send_failed")
                .with_raw("error", error)
        }
        /// 等待追平响应超时。
        pub const CATCH_UP_TIMEOUT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_timeout");
        /// 守护进程拒绝追平请求。
        pub const CATCH_UP_REJECTED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_rejected");
        /// 追平响应缺少事件页。
        pub const CATCH_UP_NO_PAGE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_no_page");
        /// 事件日志已裁剪。
        pub const CATCH_UP_LOG_TRIMMED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_log_trimmed");
        /// 追平期间已应用事件缓冲溢出。
        pub const CATCH_UP_APPLIED_OVERFLOW: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_applied_overflow");
        /// 追平页内出现缺口。
        pub const CATCH_UP_PAGE_GAP: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_page_gap");
        /// 追平未推进游标。
        pub const CATCH_UP_NO_PROGRESS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_no_progress");
        /// 追平后已应用事件缓冲溢出。
        pub const CATCH_UP_TRAILING_OVERFLOW: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_trailing_overflow");
        /// 追平后仍有缺口。
        pub const CATCH_UP_TRAILING_GAP: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_trailing_gap");
        /// 已请求重连。
        pub const RECONNECT_REQUESTED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.reconnect_requested");
        /// 追平期间事件积压溢出。
        pub const CATCH_UP_INBOX_OVERFLOW: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_inbox_overflow");
        /// 追平期间连接关闭。
        pub const CATCH_UP_CLOSED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.daemon.catch_up_closed");
        /// 追平期间读取失败。
        pub fn catch_up_read_failed(error: impl Display) -> String {
            catch_up_read_failed_source(error.to_string()).render()
        }
        pub fn catch_up_read_failed_source(
            error: impl Into<String>,
        ) -> crate::i18n::LocalizedSource {
            crate::i18n::LocalizedSource::new("legacy.daemon.f.catch_up_read_failed")
                .with_raw("error", error)
        }
    }

    /// 模态框与设置面板（`modals`）文案。
    pub mod modals {
        /// 设置/透视：Magpie 协同模式。
        pub const MAGPIE_MANAGED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.magpie_managed");
        /// 设置/透视：独立原生模式。
        pub const STANDALONE_NATIVE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.standalone_native");
        /// 已脱敏标记。
        pub const MASKED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.masked");
        /// 共享构建缓存命中。
        pub const CACHE_HIT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.cache_hit");
        /// 索引根说明。
        pub const INDEX_ROOT_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.index_root_hint");
        /// 未启用扩展宿主时的说明。
        pub const NATIVE_CREDENTIALS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.native_credentials");
        /// 预留扩展点未激活。
        pub const NOOP_EXTENSION_HOST: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.noop_extension_host");

        /// 模态标题：结构化提交。
        pub const TITLE_COMMIT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.title_commit");
        /// 模态标题：手机遥控配对。
        pub const TITLE_PAIRING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.title_pairing");
        /// 模态标题：回退到检查点。
        pub const TITLE_REWIND: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.title_rewind");
        /// 模态标题：启动环境透视。
        pub const TITLE_INSPECTOR: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.title_inspector");

        /// 配对：输入为空。
        pub const PAIRING_EMPTY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.pairing_empty");
        /// 配对：链接缺少令牌。
        pub const PAIRING_MALFORMED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.pairing_malformed");
        /// 配对：配对码格式无效。
        pub const PAIRING_INVALID_CODE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.pairing_invalid_code");
        /// 配对状态：在线。
        pub const PAIRING_ONLINE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.e2.online");
        /// 配对状态：离线。
        pub const PAIRING_OFFLINE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.e2.offline");
        /// 无可用局域网地址。
        pub const PAIRING_LAN_UNREACHABLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.pairing_lan_unreachable");
        /// 传输模式：局域网直连。
        pub const TRANSPORT_LAN: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.e2.pairing_lan");
        /// 传输模式：加密中继通道。
        pub const TRANSPORT_RELAY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.transport_relay");

        /// 回退方式：仅分叉对话。
        pub const REWIND_FORK_ONLY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.rewind_fork_only");
        /// 回退方式：对话与工作树一并回退。
        pub const REWIND_CONVERSATION_AND_WORKTREE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.rewind_conversation_and_worktree");
        /// 回退：取消。
        pub const REWIND_CANCEL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("common.cancel");
        /// 回退错误：未选择方式。
        pub const REWIND_NO_CHOICE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.rewind_no_choice");
        /// 回退错误：已取消。
        pub const REWIND_CANCELLED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.rewind_cancelled");
        /// 回退错误：需要勾选确认。
        pub const REWIND_NEEDS_CONFIRMATION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.rewind_needs_confirmation");
        /// 回退错误：存在冲突文件。
        pub const REWIND_CONFLICTS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.modals.rewind_conflicts");
        /// 冲突处置指引（`{preview}` 为冲突文件预览）。
        pub fn rewind_conflict_guidance(preview: impl super::Display) -> String {
            crate::i18n::tf(
                "legacy.modals.f.rewind_conflict_guidance",
                &[("preview", preview.to_string())],
            )
        }
    }

    /// 引导页（`onboarding`）文案。
    pub mod onboarding {
        /// 生态只读说明。
        pub const ECOSYSTEM_READ_ONLY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.ecosystem_read_only");
        /// 共享编译缓存说明。
        pub const SHARED_CACHE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.shared_cache");
        /// 项目来源：选择本地目录。
        pub const SOURCE_LOCAL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.e2.onboarding_project_pick");
        /// 项目来源：克隆 GitHub 仓库。
        pub const SOURCE_CLONE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.e2.onboarding_project_clone");
        /// 项目来源：新建并初始化 Git 仓库。
        pub const SOURCE_INIT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.e2.onboarding_project_init");
        /// 快捷键说明：命令面板。
        pub const SHORTCUT_PALETTE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.titlebar.command_palette");
        /// 快捷键说明：折叠左栏。
        pub const SHORTCUT_TOGGLE_SIDEBAR: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.shortcut_toggle_sidebar");
        /// 快捷键说明：显隐右栏。
        pub const SHORTCUT_TOGGLE_INSPECTOR: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.shortcut_toggle_inspector");
        /// 快捷键说明：发送。
        pub const SHORTCUT_SEND: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.shortcut_send");
        /// 快捷键说明：清空/关闭。
        pub const SHORTCUT_ESCAPE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.shortcut_escape");
        /// Magpie 已接管。
        pub const MAGPIE_MANAGED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.magpie_managed");
        /// 未安装 Magpie。
        pub const MAGPIE_STANDALONE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.magpie_standalone");
        /// 步骤标题：生态自检。
        pub const STEP_ECOSYSTEM_TITLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.step_ecosystem_title");
        /// 步骤标题：绑定项目。
        pub const STEP_PROJECT_TITLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.step_project_title");
        /// 步骤标题：手机遥控与快捷键。
        pub const STEP_PAIRING_TITLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.step_pairing_title");
        /// 步骤说明：生态自检。
        pub const STEP_ECOSYSTEM_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.step_ecosystem_desc");
        /// 步骤说明：绑定项目。
        pub const STEP_PROJECT_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.step_project_desc");
        /// 步骤说明：手机遥控与快捷键。
        pub const STEP_PAIRING_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.step_pairing_desc");
        /// 下一步按钮。
        pub const NEXT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.next");
        /// 开始使用按钮。
        pub const START: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("onboarding.cta");
        /// 跳过引导。
        pub const SKIP: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.e2.onboarding_skip");
        /// 未探测到原生 CLI。
        pub const EMPTY_CLI: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.onboarding.empty_cli");
        /// 上一步按钮。
        pub const BACK: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.e2.onboarding_previous");
    }

    /// 预览夹具解析（`preview`）文案。
    pub mod preview {
        use super::Display;

        /// 命令行用法。
        pub const USAGE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.preview.usage");
        /// `--preview-fixture` 重复指定。
        pub fn duplicate_flag() -> String {
            crate::i18n::tf(
                "legacy.preview.f.duplicate_flag",
                &[("", (USAGE).to_string())],
            )
        }
        /// `--preview-fixture` 缺少路径。
        pub fn missing_path() -> String {
            crate::i18n::tf(
                "legacy.preview.f.missing_path",
                &[("", (USAGE).to_string())],
            )
        }
        /// `--preview-fixture` 路径为空。
        pub fn empty_path() -> String {
            crate::i18n::tf("legacy.preview.f.empty_path", &[("", (USAGE).to_string())])
        }
        /// 不支持的参数。
        pub fn unknown_argument(argument: impl std::fmt::Debug) -> String {
            crate::i18n::tf(
                "legacy.preview.f.unknown_argument",
                &[
                    ("argument", (format!("{argument:?}")).to_string()),
                    ("USAGE", USAGE.to_string()),
                ],
            )
        }
        /// 夹具读取失败。
        pub fn read_failed(path: impl Display, error: impl Display) -> String {
            crate::i18n::tf(
                "legacy.preview.f.read_failed",
                &[("path", path.to_string()), ("error", error.to_string())],
            )
        }
        /// 夹具 JSON 无效。
        pub fn invalid_json(path: impl Display, error: impl Display) -> String {
            crate::i18n::tf(
                "legacy.preview.f.invalid_json",
                &[("path", path.to_string()), ("error", error.to_string())],
            )
        }
        /// 夹具构建失败。
        pub fn build_failed(path: impl Display, error: impl Display) -> String {
            crate::i18n::tf(
                "legacy.preview.f.build_failed",
                &[("path", path.to_string()), ("error", error.to_string())],
            )
        }
        /// 不支持的夹具版本。
        pub fn unsupported_version(version: impl Display) -> String {
            crate::i18n::tf(
                "legacy.preview.f.unsupported_version",
                &[("version", version.to_string())],
            )
        }
        /// 轮次 id 重复。
        pub fn duplicate_turn(id: impl Display) -> String {
            crate::i18n::tf("legacy.preview.f.duplicate_turn", &[("id", id.to_string())])
        }
        /// 轮次 first_row 越界。
        pub fn turn_out_of_range(
            id: impl Display,
            first_row: impl Display,
            rows: impl Display,
        ) -> String {
            crate::i18n::tf(
                "legacy.preview.f.turn_out_of_range",
                &[
                    ("id", id.to_string()),
                    ("first_row", first_row.to_string()),
                    ("rows", rows.to_string()),
                ],
            )
        }
        /// turns 未按 first_row 递增。
        pub const TURNS_NOT_ASCENDING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.preview.turns_not_ascending");
        /// pins 指向不存在的轮次。
        pub fn pin_target_missing(label: impl Display) -> String {
            crate::i18n::tf(
                "legacy.preview.f.pin_target_missing",
                &[("label", label.to_string())],
            )
        }
        /// 行 id 重复。
        pub fn duplicate_row(id: impl Display) -> String {
            crate::i18n::tf("legacy.preview.f.duplicate_row", &[("id", id.to_string())])
        }
    }

    /// 命令面板（`search`）文案。
    pub mod search {
        use super::Display;

        /// 键位提示：打开面板。
        pub const HINT_TOGGLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.hint_toggle");
        /// 键位提示：清空/关闭。
        pub const HINT_ESCAPE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.hint_escape");
        /// 键位提示：上下选择。
        pub const HINT_MOVE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.hint_move");
        /// 键位提示：分区跳转。
        pub const HINT_SECTION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.hint_section");
        /// 键位提示：执行。
        pub const HINT_CONFIRM: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.hint_confirm");
        /// 底部键位提示栏顺序（选择 / 执行 / 分区 / 关闭）。
        pub const FOOTER_HINTS: [crate::i18n::LocalizedStr; 4] =
            [HINT_MOVE, HINT_CONFIRM, HINT_SECTION, HINT_ESCAPE];
        /// 面板触发器占位文案。
        pub const TRIGGER_PLACEHOLDER: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.titlebar.search_placeholder");

        /// 分区名：推荐动作。
        pub const SECTION_SUGGESTED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.section_suggested");
        /// 分区名：活跃工作区与会话。
        pub const SECTION_SESSIONS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.section_sessions");
        /// 分区名：工作区文件与代码符号。
        pub const SECTION_FILES: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.section_files");
        /// 分区名：原生 CLI 历史。
        pub const SECTION_HISTORY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.section_history");
        /// 分区名：设置与命令。
        pub const SECTION_COMMANDS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.section_commands");

        /// 命令：新建会话。
        pub const CMD_NEW_SESSION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.cmd_new_session");
        /// 命令说明：新建会话。
        pub const CMD_NEW_SESSION_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.cmd_new_session_desc");
        /// 命令：打开或克隆项目。
        pub const CMD_OPEN_PROJECT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.cmd_open_project");
        /// 命令说明：打开或克隆项目。
        pub const CMD_OPEN_PROJECT_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.cmd_open_project_desc");
        /// 命令：打开设置。
        pub const CMD_SETTINGS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.cmd_settings");
        /// 命令说明：打开设置。
        pub const CMD_SETTINGS_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.cmd_settings_desc");
        /// 命令：切换明暗主题。
        pub const CMD_TOGGLE_THEME: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.titlebar.theme");
        /// 命令说明：切换明暗主题。
        pub const CMD_TOGGLE_THEME_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.cmd_toggle_theme_desc");
        /// 命令：新建隔离 Worktree。
        pub const CMD_NEW_WORKTREE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.cmd_new_worktree");
        /// 命令说明：新建隔离 Worktree。
        pub const CMD_NEW_WORKTREE_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.cmd_new_worktree_desc");
        /// 命令：运行全仓门禁。
        pub const CMD_CHECK_ALL: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.cmd_check_all");

        /// 命令面板检索别名。
        pub const ALIASES_SETTINGS: &[&str] = &["settings", "preferences", "设置", "設定", "命令"];
        /// 命令面板检索别名。
        pub const ALIASES_THEME: &[&str] = &["theme", "appearance", "主题", "主題"];
        /// 命令面板检索别名。
        pub const ALIASES_PAIR: &[&str] = &["pair", "pairing", "配对", "配對"];
        /// 命令面板检索别名。
        pub const ALIASES_SCHEDULE: &[&str] = &["schedule", "automation", "调度", "排程"];

        /// 建议：审阅当前变更。
        pub const SUG_REVIEW_DIFF: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.sug_review_diff");
        /// 建议说明：审阅当前变更。
        pub const SUG_REVIEW_DIFF_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.sug_review_diff_desc");
        /// 建议：手机扫码配对。
        pub const SUG_PAIR_MOBILE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.sug_pair_mobile");
        /// 建议说明：手机扫码配对。
        pub const SUG_PAIR_MOBILE_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.sug_pair_mobile_desc");
        /// 建议：打开自动化调度中心。
        pub const SUG_SCHEDULES: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.sug_schedules");
        /// 建议说明：打开自动化调度中心。
        pub const SUG_SCHEDULES_DESC: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.sug_schedules_desc");

        /// 空态：无匹配结果。
        pub const EMPTY_NO_MATCH: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.e2.search_empty");
        /// 空态提示：修正关键词或新建会话。
        pub const EMPTY_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.search.empty_hint");

        /// 会话计数（`{agent}` 为代理名）。
        pub fn session_count(agent: impl Display) -> String {
            crate::i18n::tf(
                "legacy.search.f.session_count",
                &[("agent", agent.to_string())],
            )
        }
    }

    /// 时间线（`timeline`）文案。
    pub mod timeline {
        /// 回退范围：仅分叉对话。
        pub const FORK_ONLY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.timeline_f1.fork_only");
        /// 回退范围：仅回退工作树代码。
        pub const FILES_ONLY: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.timeline_f1.files_only");
        /// 回退范围：代码与对话同步回退。
        pub const BOTH: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.timeline_f1.both");
    }

    /// 壳层与通用控件（`ui`）文案。
    pub mod ui {
        use super::Display;

        /// 设置搜索不支持 Enter 提交的边界标题。
        pub const SETTINGS_SUBMIT_BOUNDARY_TITLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.ui_f1.settings_submit_boundary_title");
        /// 设置搜索的键盘说明。
        pub const SETTINGS_FILTER_HINT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.ui_f1.settings_filter_hint");

        /// 轮次标签（`{index}` 为 1 基轮次号）。
        pub fn turn_label(index: impl Display) -> String {
            crate::i18n::tf("legacy.ui_f1.f.turn_label", &[("index", index.to_string())])
        }
        /// 系统消息作者名。
        pub const SYSTEM_AUTHOR: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.ui_f1.system_author");
        /// 已提交审计行（`{at}` 为提交时间）。
        pub fn submitted_audit(at: impl Display) -> String {
            crate::i18n::tf("legacy.ui_f1.f.submitted_audit", &[("at", at.to_string())])
        }
        /// 已回答提问的标题（`{title}` 为原题）。
        pub fn answered_title(title: &str) -> String {
            crate::i18n::tf(
                "legacy.ui_f1.f.answered_title",
                &[("title", title.to_string())],
            )
        }
        /// 审批结论：已允许一次。
        pub const APPROVE_ONCE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.ui_f1.approve_once");
        /// 审批结论：已允许本会话。
        pub const ALLOW_SESSION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.ui_f1.allow_session");
        /// 审批结论：已拒绝并提交指引。
        pub const REJECT_WITH_GUIDANCE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.ui_f1.reject_with_guidance");

        /// 会话状态：运行中。
        pub const STATUS_RUNNING: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("inbox.filterRunning");
        /// 会话状态：待确认。
        pub const STATUS_NEEDS_INPUT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.ui_f1.status_needs_input");
        /// 会话状态：失败。
        pub const STATUS_FAILED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("status.failed");
        /// 会话状态：新完成。
        pub const STATUS_ATTENTION: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("inbox.filterAttention");
        /// 会话状态：空闲。
        pub const STATUS_IDLE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("status.done");

        /// 树空态：未连接守护进程。
        pub const NO_DAEMON: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.ui_f1.no_daemon");
        /// 树空态：还没有项目。
        pub const NO_PROJECTS: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.ui_f1.no_projects");
        /// 快速对话分组。
        pub const QUICK_CHAT: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.sidebar.quick_chats");
        /// 已归档分组。
        pub const ARCHIVED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.ui_f1.archived");

        /// 窗口控制：最小化。
        pub const WINDOW_MINIMIZE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.window.minimize");
        /// 窗口控制：还原。
        pub const WINDOW_RESTORE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.window.restore");
        /// 窗口控制：最大化。
        pub const WINDOW_MAXIMIZE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.window.maximize");
        /// 窗口控制：关闭。
        pub const WINDOW_CLOSE: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("shell.window.close");
    }

    /// 桌面进程入口（`main`）与启动守卫文案。
    pub mod shell {
        /// 启动日志标题。
        pub const STARTUP: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell_f1.startup");
        /// 主窗口创建失败。
        pub const WINDOW_CREATE_FAILED: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell_f1.window_create_failed");
        /// 焦点栈守卫。
        pub const FOCUS_STACK_GUARD: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell_f1.focus_stack_guard");
        /// 最窄视口守卫。
        pub const NARROW_VIEWPORT_GUARD: crate::i18n::LocalizedStr =
            crate::i18n::LocalizedStr::new("legacy.shell_f1.narrow_viewport_guard");
    }
}

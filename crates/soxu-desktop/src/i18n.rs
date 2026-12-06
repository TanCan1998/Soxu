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

#[path = "i18n_generated.rs"]
mod generated;

pub use generated::MsgKey;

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
    pub const ARCHIVE_OFFLINE: &str = "无法更新归档状态";
    /// 移除工作区被离线阻断。
    pub const FORGET_OFFLINE: &str = "无法移除工作区";
    /// 子代理独立被离线阻断。
    pub const DETACH_OFFLINE: &str = "无法独立子代理";
    /// 离线统一修复建议。
    pub const OFFLINE_HINT: &str = "守护进程未连接：恢复连接后重试，本次未产生任何改动";
    /// 会话已不在快照。
    pub const SESSION_MISSING: &str = "该会话已不在当前快照中";
    /// 会话缺失时的修复建议。
    pub const SESSION_MISSING_HINT: &str = "刷新工作台状态后再试；本次未发送任何请求";
    /// 子代理轨道标题。
    pub const SUBAGENT_RAIL: &str = "子代理轨";
    /// 子代理独立成页签。
    pub const DETACH_LABEL: &str = "独立成页签";
    /// 新建快速对话（页签条固定 `+` 按钮）。
    pub const NEW_QUICK_CHAT: &str = "新建快速对话";
    /// 本地历史导入空态（Wave E 接入真实数据前的显式空列表）。
    pub const IMPORT_EMPTY: &str = "尚未发现可导入的本地历史；连接守护进程后在此列出可导入项";
    /// 偏好已保存。
    pub const PREF_SAVED: &str = "偏好已保存";
    /// 归档状态已更新。
    pub const ARCHIVE_UPDATED: &str = "归档状态已更新";
    /// 工作区已移除。
    pub const FORGET_DONE: &str = "工作区已移除";
    /// 子代理已独立成页签。
    pub const DETACH_DONE: &str = "子代理已独立成页签";
    /// 保存偏好失败。
    pub const PREF_SAVE_FAILED: &str = "保存偏好失败";
    /// 更新归档状态失败。
    pub const ARCHIVE_FAILED: &str = "更新归档状态失败";
    /// 移除工作区失败。
    pub const FORGET_FAILED: &str = "移除工作区失败";
    /// 独立子代理失败。
    pub const DETACH_FAILED: &str = "独立子代理失败";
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

impl Default for I18n {
    fn default() -> Self {
        Self::new()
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
}

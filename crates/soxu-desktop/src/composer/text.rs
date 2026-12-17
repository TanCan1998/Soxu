//! 输入舱文案入口：集中复用三语 `MsgKey` 与 `i18n::composer_text` 常量。
//!
//! 渲染文件禁止裸写中文字面量（`scripts/verify-gui-hygiene.ps1` 拦截），所有用户可见
//! 文案必须经本模块取得：已进入三语真相源的短语走 [`msg`]，其余走
//! [`crate::i18n::composer_text`]。当前输入舱尚未持有全局 `I18n` 实例，因此
//! [`msg`] 固定按默认语言解析；待壳层注入语言句柄后改为偏好语言即可，无需改渲染层。

use gpui::SharedString;

use crate::i18n::{LOCALE_DEFAULT, MsgKey, lookup};

/// 按默认语言解析强类型文案键；缺失时回落到 key 本身，保证界面不出现空文案。
pub fn msg(key: MsgKey) -> SharedString {
    SharedString::from(lookup(LOCALE_DEFAULT, key).unwrap_or(key.as_str()))
}

/// 输入舱占位文案（会话中）。
pub fn placeholder() -> SharedString {
    msg(MsgKey::ComposerPlaceholderWork)
}

/// 空态首条消息的占位文案。
pub fn placeholder_quick() -> SharedString {
    msg(MsgKey::ComposerPlaceholderQuick)
}

/// 发送键无障碍标签。
pub fn send_label() -> SharedString {
    msg(MsgKey::ComposerSend)
}

/// 停止键无障碍标签。
pub fn stop_label() -> SharedString {
    msg(MsgKey::ComposerStop)
}

/// `+` 菜单无能力项的明确原因说明。
pub fn plus_unavailable_reason(reason: crate::composer::PlusUnavailableReason) -> SharedString {
    match reason {
        crate::composer::PlusUnavailableReason::TerminalSnapshot => {
            msg(MsgKey::ComposerPlusTerminalUnavailable)
        }
        crate::composer::PlusUnavailableReason::ImageUpload => {
            msg(MsgKey::ComposerPlusImageUnavailable)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_resolve_through_generated_tables() {
        assert!(!placeholder().is_empty());
        assert!(!placeholder_quick().is_empty());
        assert!(!send_label().is_empty());
        assert!(!stop_label().is_empty());
        assert_eq!(msg(MsgKey::AppName), SharedString::from("Soxu"));
    }
}

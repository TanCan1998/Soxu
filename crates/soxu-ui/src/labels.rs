//! 组件库界面文案（GPUI `Global`）：让 `soxu-ui` 内部零硬编码中文。
//!
//! 组件库不持有语言与词典，只消费宿主提供的 [`UiLabels`]。默认值与原硬编码中文
//! 完全一致，因此未初始化 `UiLabels` 的宿主（含既有单测）行为不变；宿主切换语言时
//! 覆写该全局并 `cx.notify()`，所有读取点下一帧即刷新。

use gpui::{App, Global, SharedString};

/// 帧采样线程无法创建输出文件时的诊断前缀（其后直接拼接底层错误）。
pub(crate) const FRAME_LOG_CREATE_FAILED: &str = "soxu-frame-log: 无法创建采样文件：";

/// 组件库内部使用的全部界面文案。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiLabels {
    /// 右键编辑菜单：剪切。
    pub cut: SharedString,
    /// 右键编辑菜单：复制。
    pub copy: SharedString,
    /// 右键编辑菜单：粘贴。
    pub paste: SharedString,
    /// 右键编辑菜单：全选。
    pub select_all: SharedString,
    /// 右键编辑菜单：撤销。
    pub undo: SharedString,
    /// 右键编辑菜单：重做。
    pub redo: SharedString,
    /// 多行编辑器无障碍名称。
    pub editor_aria_label: SharedString,
    /// 对话框无障碍名称。
    pub dialog_aria_label: SharedString,
    /// 分段控制器无障碍名称。
    pub segmented_aria_label: SharedString,
    /// 快捷键录制中的无障碍名称。
    pub shortcut_recording: SharedString,
    /// 快捷键录制占位提示。
    pub shortcut_press_new: SharedString,
    /// 关闭类操作的通用名称。
    /// 键帽无障碍名称模板（`{}` 为按键文案）。
    pub close: SharedString,
    /// 键帽无障碍名称模板（`{}` 为按键文案）。
    pub keycap_label: SharedString,
}

impl Default for UiLabels {
    fn default() -> Self {
        Self::zh_cn()
    }
}

impl UiLabels {
    /// 简体中文默认文案（与原硬编码值逐字一致）。
    pub fn zh_cn() -> Self {
        Self {
            cut: SharedString::from("\u{526a}\u{5207}"),   // "剪切"
            copy: SharedString::from("\u{590d}\u{5236}"),  // "复制"
            paste: SharedString::from("\u{7c98}\u{8d34}"), // "粘贴"
            select_all: SharedString::from("\u{5168}\u{9009}"), // "全选"
            undo: SharedString::from("\u{64a4}\u{9500}"),  // "撤销"
            redo: SharedString::from("\u{91cd}\u{505a}"),  // "重做"
            editor_aria_label: SharedString::from("\u{8f93}\u{5165}\u{6307}\u{4ee4}"), // "输入指令"
            dialog_aria_label: SharedString::from("\u{5bf9}\u{8bdd}\u{6846}"), // "对话框"
            segmented_aria_label: SharedString::from("\u{5206}\u{6bb5}\u{9009}\u{62e9}"), // "分段选择"
            shortcut_recording: SharedString::from(
                "\u{6b63}\u{5728}\u{5f55}\u{5236}\u{5feb}\u{6377}\u{952e}",
            ), // "正在录制快捷键"
            shortcut_press_new: SharedString::from(
                "\u{6309}\u{4e0b}\u{65b0}\u{7ec4}\u{5408}\u{2026}",
            ), // "按下新组合…"
            close: SharedString::from("\u{5173}\u{95ed}"),                                // "关闭"
            keycap_label: SharedString::from("\u{6309}\u{952e} {}"), // "按键 {}"
        }
    }

    /// 安装为进程级全局；重复安装以最后一次为准。
    pub fn install(self, cx: &mut App) {
        cx.set_global(self);
    }
}

impl Global for UiLabels {}

/// 读取当前界面文案；未初始化时返回简体中文默认值。
pub fn current(cx: &App) -> UiLabels {
    if cx.has_global::<UiLabels>() {
        cx.global::<UiLabels>().clone()
    } else {
        UiLabels::zh_cn()
    }
}

/// 替换全局界面文案（宿主切换语言时调用）。
pub fn set(labels: UiLabels, cx: &mut App) {
    cx.set_global(labels);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_labels_keep_the_original_chinese_wording() {
        let labels = UiLabels::default();
        assert_eq!(labels.cut, "剪切");
        assert_eq!(labels.copy, "复制");
        assert_eq!(labels.paste, "粘贴");
        assert_eq!(labels.select_all, "全选");
        assert_eq!(labels.undo, "撤销");
        assert_eq!(labels.editor_aria_label, "输入指令");
        assert_eq!(labels.dialog_aria_label, "对话框");
        assert_eq!(labels.segmented_aria_label, "分段选择");
        assert_eq!(labels.shortcut_recording, "正在录制快捷键");
        assert_eq!(labels.shortcut_press_new, "按下新组合…");
    }

    #[gpui::test]
    fn host_can_override_labels_at_runtime(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            assert_eq!(current(cx).copy, "复制");
            UiLabels {
                copy: SharedString::from("Copy"),
                ..UiLabels::zh_cn()
            }
            .install(cx);
            assert_eq!(current(cx).copy, "Copy");
        });
    }
}

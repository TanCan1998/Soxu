//! 用户自定义快捷键：`preferences.keybindings` 解析、校验与全局分发状态。
//!
//! 线缆契约保持 `Option<BTreeMap<String, String>>` 语义：`None` 表示不修改，
//! 显式空映射表示清空自定义绑定。

use std::collections::BTreeMap;

use gpui::{App, Global, Keystroke, OperatingSystem, WeakEntity};

use crate::shell::WorkbenchShell;

/// 设置页可录制的动作键：打开全局命令搜索面板。
pub(crate) const SEARCH_OPEN_ACTION: &str = "search.open";

/// 录制被拒绝的类型。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShortcutRejection {
    /// 组合不符合录制规则（主修饰键 + Shift + 字母）。
    Invalid,
    /// 组合与已有壳层/用户快捷键冲突。
    Conflict,
}

/// 已安装到当前 App 的快捷键映射（由偏好同步更新）。
#[derive(Default)]
pub(crate) struct WorkspaceShortcuts {
    bindings: BTreeMap<String, Keystroke>,
}

impl Global for WorkspaceShortcuts {}

/// 壳层弱引用：供设置页录制控件回写偏好而不持有强引用。
#[derive(Clone, Default)]
pub(crate) struct ShortcutSink(pub(crate) Option<WeakEntity<WorkbenchShell>>);

impl Global for ShortcutSink {}

/// 把偏好里的快捷键字符串解析为 GPUI 按键组合。
pub(crate) fn parse_stored_chord(text: &str, os: OperatingSystem) -> Option<Keystroke> {
    let normalized = text.trim().replace('+', "-");
    Keystroke::parse_with_os(&normalized, os).ok()
}

/// 把 GPUI 按键组合规范化为稳定持久化字符串（如 `ctrl+shift+p`）。
pub(crate) fn serialize_chord(key: &Keystroke) -> String {
    let mut parts = Vec::with_capacity(4);
    if key.modifiers.control {
        parts.push("ctrl");
    }
    if key.modifiers.alt {
        parts.push("alt");
    }
    if key.modifiers.shift {
        parts.push("shift");
    }
    if key.modifiers.platform {
        parts.push("cmd");
    }
    if key.modifiers.function {
        parts.push("fn");
    }
    parts.push(key.key.as_str());
    parts.join("+")
}

fn same_chord(left: &Keystroke, right: &Keystroke) -> bool {
    left.modifiers == right.modifiers && left.key == right.key
}

/// 从偏好安装全局快捷键状态；非法条目被忽略，不阻塞其余绑定。
pub(crate) fn install(bindings: Option<&BTreeMap<String, String>>, cx: &mut App) {
    let os = cx.platform_info().os;
    let mut parsed = BTreeMap::new();
    if let Some(bindings) = bindings {
        for (action, raw) in bindings {
            if let Some(chord) = parse_stored_chord(raw, os) {
                parsed.insert(action.clone(), chord);
            }
        }
    }
    cx.set_global(WorkspaceShortcuts { bindings: parsed });
}

/// 当前自定义搜索快捷键（未设置时为 `None`）。
pub(crate) fn search_chord(cx: &App) -> Option<Keystroke> {
    cx.try_global::<WorkspaceShortcuts>()
        .and_then(|state| state.bindings.get(SEARCH_OPEN_ACTION).cloned())
}

/// 是否与用户录制的搜索快捷键一致。
pub(crate) fn is_recorded_search_chord(key: &Keystroke, cx: &App) -> bool {
    search_chord(cx).is_some_and(|chord| same_chord(&chord, key))
}

/// 设置页录制器展示文案：自定义优先，否则显示平台默认搜索快捷键。
pub(crate) fn search_shortcut_label(cx: &App) -> String {
    let os = cx.platform_info().os;
    search_chord(cx).map_or_else(
        || crate::search::open_chord_label(os == OperatingSystem::Mac).to_owned(),
        |chord| chord.unparse(os),
    )
}

/// 校验录制组合：仅允许主修饰键 + Shift + 字母，并拦截已有快捷键冲突。
pub(crate) fn validate_search_chord(key: &Keystroke, cx: &App) -> Result<(), ShortcutRejection> {
    let os = cx.platform_info().os;
    let secondary = if os == OperatingSystem::Mac {
        key.modifiers.platform
    } else {
        key.modifiers.control
    };
    let valid_shape = secondary
        && key.modifiers.shift
        && key.modifiers.number_of_modifiers() == 2
        && key.key.len() == 1
        && key.key.bytes().all(|byte| byte.is_ascii_lowercase());
    if !valid_shape {
        return Err(ShortcutRejection::Invalid);
    }
    // 与壳层已有全局/选择器快捷键保留字母冲突。
    if matches!(key.key.as_str(), "a" | "m" | "n" | "z") {
        return Err(ShortcutRejection::Conflict);
    }
    if let Some(state) = cx.try_global::<WorkspaceShortcuts>() {
        for (action, bound) in &state.bindings {
            if action != SEARCH_OPEN_ACTION && same_chord(bound, key) {
                return Err(ShortcutRejection::Conflict);
            }
        }
    }
    Ok(())
}

/// 仅在无壳层宿主（独立组件测试）时回退更新本地全局映射。
pub(crate) fn update_local_search_chord(key: Option<&Keystroke>, cx: &mut App) {
    let mut next = BTreeMap::new();
    if let Some(key) = key {
        next.insert(SEARCH_OPEN_ACTION.to_owned(), key.clone());
    }
    cx.set_global(WorkspaceShortcuts { bindings: next });
}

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

#[cfg(test)]
impl WorkspaceShortcuts {
    /// 绕过安装入口写入脏映射，验证分发层自身的拒绝守卫。
    pub(crate) fn unvalidated(bindings: BTreeMap<String, Keystroke>) -> Self {
        Self { bindings }
    }
}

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

/// 形状与保留字母准入：录制、持久化安装与运行态分发共用。
pub(crate) fn validate_shape(
    key: &Keystroke,
    os: OperatingSystem,
) -> Result<(), ShortcutRejection> {
    let secondary = if os == OperatingSystem::Mac {
        key.modifiers.platform
    } else {
        key.modifiers.control
    };
    if secondary
        && key.modifiers.shift
        && key.modifiers.number_of_modifiers() == 2
        && key.key.len() == 1
        && key.key.bytes().all(|byte| byte.is_ascii_lowercase())
    {
        return Ok(());
    }
    Err(ShortcutRejection::Invalid)
}

/// 主修饰键检查与保留组合独立于安装集合，避免从旧偏好直接装入。
pub(crate) fn validate_candidate(
    key: &Keystroke,
    os: OperatingSystem,
) -> Result<(), ShortcutRejection> {
    validate_shape(key, os)?;
    if matches!(key.key.as_str(), "a" | "m" | "n" | "z") {
        return Err(ShortcutRejection::Conflict);
    }
    Ok(())
}

fn conflicts_with_bound(
    key: &Keystroke,
    action: &str,
    bindings: &BTreeMap<String, Keystroke>,
) -> bool {
    bindings
        .iter()
        .any(|(other, bound)| other != action && same_chord(bound, key))
}

/// 只安装通过录入口径且无冲突的有效搜索键；错误条目静默忽略并回退默认。
pub(crate) fn install(bindings: Option<&BTreeMap<String, String>>, cx: &mut App) {
    let os = cx.platform_info().os;
    let parsed: BTreeMap<String, Keystroke> = bindings
        .into_iter()
        .flatten()
        .filter_map(|(action, raw)| Some((action.clone(), parse_stored_chord(raw, os)?)))
        .collect();
    let mut installed = parsed;
    let search_valid = installed.get(SEARCH_OPEN_ACTION).is_some_and(|key| {
        validate_candidate(key, os).is_ok()
            && !conflicts_with_bound(key, SEARCH_OPEN_ACTION, &installed)
    });
    if !search_valid {
        installed.remove(SEARCH_OPEN_ACTION);
    }
    cx.set_global(WorkspaceShortcuts {
        bindings: installed,
    });
}

/// 当前自定义搜索快捷键（未设置时为 `None`）。
pub(crate) fn search_chord(cx: &App) -> Option<Keystroke> {
    cx.try_global::<WorkspaceShortcuts>()
        .and_then(|state| state.bindings.get(SEARCH_OPEN_ACTION).cloned())
}

/// 是否与用户录制的搜索快捷键一致。
pub(crate) fn is_recorded_search_chord(key: &Keystroke, cx: &App) -> bool {
    let os = cx.platform_info().os;
    validate_shape(key, os).is_ok()
        && validate_candidate(key, os).is_ok()
        && cx.try_global::<WorkspaceShortcuts>().is_some_and(|state| {
            state.bindings.get(SEARCH_OPEN_ACTION).is_some_and(|chord| {
                same_chord(chord, key)
                    && !conflicts_with_bound(key, SEARCH_OPEN_ACTION, &state.bindings)
            })
        })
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
    validate_candidate(key, cx.platform_info().os)?;
    cx.try_global::<WorkspaceShortcuts>()
        .map_or(Ok(()), |state| {
            if conflicts_with_bound(key, SEARCH_OPEN_ACTION, &state.bindings) {
                Err(ShortcutRejection::Conflict)
            } else {
                Ok(())
            }
        })
}

/// 仅在无壳层宿主（独立组件测试）时回退更新本地全局映射。
pub(crate) fn update_local_search_chord(key: Option<&Keystroke>, cx: &mut App) {
    let os = cx.platform_info().os;
    let mut next = BTreeMap::new();
    if let Some(key) = key
        && validate_candidate(key, os).is_ok()
    {
        next.insert(SEARCH_OPEN_ACTION.to_owned(), key.clone());
    }
    cx.set_global(WorkspaceShortcuts { bindings: next });
}

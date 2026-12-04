//! 壳层键位与输入事件映射（Soxu #306 返工：真实按键路径）。
//!
//! ## 为什么需要这一层
//!
//! GPUI 的按键先派发给**持有焦点的元素**，再沿祖先链冒泡。
//! [`crate::ui::text_field::TextField`] 只消费文本相关键（`enter` / `escape` /
//! `backspace` / `left` / `right` / `home` / `end`），`↑↓` / `⇥` 一律返回 `false`
//! 继续冒泡。单行输入框对 `↑↓` 本来就没有文本语义（不存在换行光标移动），
//! 因此**列表导航必须挂在「拥有焦点的面板」而不是输入框里**——这与参考项目 padu
//! `apps/desktop/src/app/command_palette.rs` 的
//! `KeyBinding::new("down", SelectNext, Some("CommandPalette > TextInput"))`
//! （`SEARCH_CONTEXT = "CommandPalette > TextInput"`，`pub fn init`）是同一结论：
//! 把导航键绑定到面板上下文，输入框上下文只保留文本编辑键。
//!
//! padu 的 `apps/desktop/src/input.rs`（`KeyBinding::new("escape", Clear, Some("TextInput"))`，
//! 以及 `if !self.clear_on_escape || self.content.is_empty() { cx.propagate() }`）
//! 说明了两段 `Esc` 的分工：**输入框先清空并消费，空了才把按键放行给面板**。
//! Soxu 的 `TextField` 用同样的分工实现（`Cancelled` 事件 + `stop_propagation`），
//! 所以本模块**故意不映射 `enter` / `escape`**：它们必须留在
//! [`TextFieldEvent`] 的真实路径上，否则会出现「输入框与壳层各判一次 Esc」的分裂。
//!
//! ## 边界
//!
//! 本模块是纯翻译层：`Keystroke → PaletteKey → WorkbenchAction`，
//! **不保存任何状态，不引入第二套键位状态机**，也不复制 padu 的全局
//! `KeyBinding` 注册表与动作类型；键位语义仍然只由 [`PaletteKey`]、
//! [`crate::search::keymap::resolve`] 与 [`WorkbenchAction`] 裁决。

use gpui::Keystroke;

use crate::right_panel::{RightPanelState, RightPanelTab};
use crate::search::PaletteKey;
use crate::ui::state::{ToastLevel, WorkbenchAction};
use crate::ui::text_field::TextFieldEvent;

/// 设置搜索框 `Enter` 的边界文案（当前无提交语义，必须显式说明而不是伪装成功）。
pub const SETTINGS_SUBMIT_BOUNDARY_TITLE: &str = "设置搜索不支持 Enter 提交";
/// 设置搜索框 `Enter` 的边界说明（给用户可执行的替代路径）。
pub const SETTINGS_SUBMIT_BOUNDARY_DETAIL: &str =
    "分区过滤随输入即时生效；用 ↑↓ 或 ⇥ 切换分区、Esc 关闭设置";

/// 列表导航键族的物理键位 → [`PaletteKey`]（`enter` / `escape` 故意不在其中）。
///
/// `↑↓` 与 `Ctrl+P` / `Ctrl+N` 同义；`⇥` / `⇧⇥` 对应相邻分区跳转。
pub fn palette_nav_key(keystroke: &Keystroke) -> Option<PaletteKey> {
    let control = keystroke.modifiers.control;
    match (control, keystroke.key.as_str()) {
        (true, "p") => Some(PaletteKey::Up),
        (true, "n") => Some(PaletteKey::Down),
        (false, "up") => Some(PaletteKey::Up),
        (false, "down") => Some(PaletteKey::Down),
        (false, "tab") if keystroke.modifiers.shift => Some(PaletteKey::PrevSection),
        (false, "tab") => Some(PaletteKey::NextSection),
        _ => None,
    }
}

/// 命令面板导航键裁决：`↑`/`Ctrl+P` → 上移，`↓`/`Ctrl+N` → 下移，
/// `⇥` → 下一分区，`⇧⇥` → 上一分区。
///
/// 三条边界：
/// 1. 面板**未打开**时返回 `None`：`↑↓` / `⇥` 绝不能影响工作台；
/// 2. IME 组合期（`composing`）返回 `None`：`↑↓` 属于候选窗选词，不得被列表吞掉；
/// 3. `enter` / `escape` 永不在此裁决，它们走 [`TextFieldEvent`]。
pub fn palette_action(
    keystroke: &Keystroke,
    palette_open: bool,
    composing: bool,
) -> Option<WorkbenchAction> {
    if !palette_open || composing {
        return None;
    }
    Some(match palette_nav_key(keystroke)? {
        PaletteKey::Up => WorkbenchAction::SearchMove(-1),
        PaletteKey::Down => WorkbenchAction::SearchMove(1),
        PaletteKey::NextSection => WorkbenchAction::SearchSectionJump(1),
        PaletteKey::PrevSection => WorkbenchAction::SearchSectionJump(-1),
        // `Ctrl+K` / `↵` / `Esc` 分别由全局键位与输入框事件负责，这里不重复裁决。
        PaletteKey::Toggle | PaletteKey::Escape | PaletteKey::Confirm => return None,
    })
}

/// 设置弹窗 7 分区导航键裁决：`↑`/`Ctrl+P` 与 `⇧⇥` 向前，`↓`/`Ctrl+N` 与 `⇥` 向后。
///
/// 设置搜索框是单行输入，`↑↓` / `⇥` 原本没有任何文本语义，
/// 因此在设置打开期间接管它们是安全的；`enter` / `escape` 同样留给输入框事件链。
pub fn settings_action(
    keystroke: &Keystroke,
    settings_open: bool,
    composing: bool,
) -> Option<WorkbenchAction> {
    if !settings_open || composing {
        return None;
    }
    Some(match palette_nav_key(keystroke)? {
        PaletteKey::Up => WorkbenchAction::SettingsNavigate(-1),
        PaletteKey::Down => WorkbenchAction::SettingsNavigate(1),
        PaletteKey::NextSection => WorkbenchAction::SettingsNavigate(1),
        PaletteKey::PrevSection => WorkbenchAction::SettingsNavigate(-1),
        PaletteKey::Toggle | PaletteKey::Escape | PaletteKey::Confirm => return None,
    })
}

/// 右栏 `/` 过滤框事件 → 动作（`Changed` 即时落位，`Esc`/`Enter` 退出并还焦）。
///
/// Enter 在这里没有提交语义，因此与 `Esc` 同路退出输入态，不伪装成成功提交。
pub fn diff_filter_action(event: TextFieldEvent, text: &str) -> WorkbenchAction {
    match event {
        TextFieldEvent::Changed => WorkbenchAction::SetDiffFilter(text.to_owned()),
        TextFieldEvent::Submitted | TextFieldEvent::Cancelled => WorkbenchAction::EscapeDiffFilter,
    }
}

/// Files `/` 过滤框事件 → 动作（同上）。
pub fn file_filter_action(event: TextFieldEvent, text: &str) -> WorkbenchAction {
    match event {
        TextFieldEvent::Changed => WorkbenchAction::SetFileFilter(text.to_owned()),
        TextFieldEvent::Submitted | TextFieldEvent::Cancelled => WorkbenchAction::EscapeFileFilter,
    }
}

/// 终端按键语义（单窗格）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TerminalAction {
    /// 写入 PTY 的字节序列 / 文本。
    Write(String),
    /// 复制本地缓冲。
    Copy,
    /// 本地清屏。
    Clear,
    /// 粘贴系统剪贴板。
    Paste,
}

/// 终端键位映射（Windows 语义）。
///
/// 分工：
/// - `Ctrl+C` → 发送 `\x03`（SIGINT），**不是**复制；
/// - `Ctrl+Shift+C` → 复制本地缓冲；
/// - `Ctrl+V` → 粘贴系统剪贴板；`Ctrl+L` → 本地清屏；
/// - IME 组合期（`composing`）一律返回 `None`：组合键与上屏交给输入法，绝不误发。
///
/// 已知限制（文档同步声明）：本阶段不实现 `EntityInputHandler`，中日韩输入法组合
/// 上屏的文本不会逐字进入 PTY；请用粘贴或 `Ctrl+V` 送入。见
/// `docs/dev/desktop-inspector-2026-12-02.md`。
pub fn terminal_action(keystroke: &Keystroke, composing: bool) -> Option<TerminalAction> {
    // macOS 的 Cmd（以及其它平台的系统修饰键）留给宿主；物理 Ctrl 仍可发 SIGINT。
    if composing || keystroke.modifiers.platform {
        return None;
    }
    let control = keystroke.modifiers.control;
    let shift = keystroke.modifiers.shift;
    let key = keystroke.key.as_str();
    use crate::right_panel::terminal::keys;
    match (control, shift, key) {
        (true, true, "c") => return Some(TerminalAction::Copy),
        (true, false, "c") => return Some(TerminalAction::Write(keys::INTERRUPT.to_owned())),
        (true, false, "v") => return Some(TerminalAction::Paste),
        (true, false, "l") => return Some(TerminalAction::Clear),
        // 其余修饰键组合交给全局键位（`Ctrl+J` 等），终端不吞。
        (true, _, _) => return None,
        _ => {}
    }
    let write = |sequence: &str| Some(TerminalAction::Write(sequence.to_owned()));
    match key {
        "enter" => write(keys::ENTER),
        "tab" => write(keys::TAB),
        "backspace" => write(keys::BACKSPACE),
        "escape" => write(keys::ESCAPE),
        "up" => write(keys::UP),
        "down" => write(keys::DOWN),
        "right" => write(keys::RIGHT),
        "left" => write(keys::LEFT),
        "home" => write(keys::HOME),
        "end" => write(keys::END),
        "delete" => write(keys::DELETE),
        // 可打印字符：优先 `key_char`（真实输入事件），
        // 测试与部分平台只给单字符 `key` 时退回到它。
        _ => keystroke
            .key_char
            .as_ref()
            .filter(|ch| !ch.chars().any(char::is_control))
            .map(|ch| TerminalAction::Write(ch.to_string()))
            .or_else(|| {
                let mut chars = key.chars();
                match (chars.next(), chars.next()) {
                    (Some(ch), None) if !ch.is_control() => {
                        Some(TerminalAction::Write(ch.to_string()))
                    }
                    _ => None,
                }
            }),
    }
}

/// 右栏页签 / 工具栏 / 列表键位（Soxu #308）。
///
/// 路由规则（单一来源，壳层只负责判断「焦点是否在右栏内」）：
/// - `←/→`：相邻页签循环；`Home/End`：首/末页签；
/// - `/`：进入当前页签的路径过滤（仅 `Diff` / `Files`）；
/// - `↑/↓`：当前页签列表内的选择移动。
///
/// 两条边界：
/// 1. **过滤输入态只接管 `↑/↓`**：文本键、`←/→`、`Home/End`、`Esc` 全留给输入框，
///    否则会出现「打字被列表导航吞掉」的分裂行为；
/// 2. **带 `Ctrl/Cmd` 的组合键一律放行**：`Ctrl+J` 显隐右栏等由全局键位裁决，
///    不能在这里被截成页签循环。
pub fn right_panel_action(
    keystroke: &Keystroke,
    state: &RightPanelState,
) -> Option<WorkbenchAction> {
    let modifiers = keystroke.modifiers;
    if (gpui::Modifiers {
        shift: false,
        ..modifiers
    })
    .modified()
    {
        return None;
    }
    let filter_focused = state.filter_focus.is_some();
    let key = keystroke.key.as_str();
    match key {
        "up" | "down" => {
            let delta = if key == "up" { -1 } else { 1 };
            match state.active {
                RightPanelTab::Diff => Some(WorkbenchAction::MoveDiffSelection(delta)),
                RightPanelTab::Files => Some(WorkbenchAction::MoveFileSelection(delta)),
                // 脚本列表与 Diff/Files 共用同一套夹紧语义（`ScriptsState::select_step`）。
                RightPanelTab::Scripts => Some(WorkbenchAction::MoveScriptSelection(delta)),
                // 终端里 `↑/↓` 属于 PTY，由终端键位先接管。
                RightPanelTab::Terminal => None,
            }
        }
        _ if filter_focused => None,
        "left" => Some(WorkbenchAction::CycleRightPanelTab(-1)),
        "right" => Some(WorkbenchAction::CycleRightPanelTab(1)),
        "home" => Some(WorkbenchAction::RightPanelTabBoundary { last: false }),
        "end" => Some(WorkbenchAction::RightPanelTabBoundary { last: true }),
        _ => {
            // 部分平台把 `/` 报成带 `key_char` 的普通按键。
            let slash = key == "/" || keystroke.key_char.as_deref() == Some("/");
            if !slash {
                return None;
            }
            match state.active {
                RightPanelTab::Diff => Some(WorkbenchAction::FocusDiffFilter),
                RightPanelTab::Files => Some(WorkbenchAction::FocusFileFilter),
                RightPanelTab::Scripts | RightPanelTab::Terminal => None,
            }
        }
    }
}

/// 命令面板输入框事件 → 动作（`Enter` 提交、`Esc` 两段、输入即时收窄）。
pub fn search_field_action(event: TextFieldEvent, text: &str) -> WorkbenchAction {
    match event {
        TextFieldEvent::Changed => WorkbenchAction::SetSearchQuery(text.to_owned()),
        TextFieldEvent::Submitted => WorkbenchAction::SearchConfirm,
        // 单一 `Esc` 裁决者：交给 `OverlayHost::escape` 决定清空还是关闭并还焦。
        TextFieldEvent::Cancelled => WorkbenchAction::Escape,
    }
}

/// 设置搜索框事件 → 动作。
///
/// `Cancelled` 必须进入 `Escape` 动作链：以前只处理 `Changed`，
/// 输入框消费掉 `Esc` 之后覆盖层收不到任何信号，于是「按两次 Esc 也关不掉设置」。
/// `Submitted` 目前没有提交语义，用 Warning Toast 显式说明边界，不伪装成功。
pub fn settings_field_action(event: TextFieldEvent, text: &str) -> WorkbenchAction {
    match event {
        TextFieldEvent::Changed => WorkbenchAction::SetSettingsQuery(text.to_owned()),
        TextFieldEvent::Submitted => WorkbenchAction::Notify {
            level: ToastLevel::Warning,
            title: SETTINGS_SUBMIT_BOUNDARY_TITLE.to_owned(),
            detail: Some(SETTINGS_SUBMIT_BOUNDARY_DETAIL.to_owned()),
        },
        TextFieldEvent::Cancelled => WorkbenchAction::Escape,
    }
}

/// 配对输入框事件 → 动作（`Enter` 提交配对请求）。
pub fn pairing_field_action(event: TextFieldEvent, text: &str) -> WorkbenchAction {
    match event {
        TextFieldEvent::Changed => WorkbenchAction::SetPairingInput(text.to_owned()),
        TextFieldEvent::Submitted => WorkbenchAction::PairingSubmit,
        TextFieldEvent::Cancelled => WorkbenchAction::CloseModal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{SearchCatalog, SearchSection};

    use crate::ui::state::{ActionContext, WorkbenchState};

    fn ks(source: &'static str) -> Keystroke {
        Keystroke::parse(source).expect("测试键位必须可解析")
    }

    fn catalog() -> SearchCatalog {
        SearchCatalog::seeded()
    }

    #[test]
    fn terminal_preserves_macos_command_and_physical_control() {
        for key in ["k", "j"] {
            let mut chord = ks(if key == "k" { "cmd-k" } else { "cmd-j" });
            chord.key_char = Some(key.to_owned());
            assert_eq!(terminal_action(&chord, false), None);
        }
        assert_eq!(
            terminal_action(&ks("ctrl-c"), false),
            Some(TerminalAction::Write("\x03".into()))
        );
        assert_eq!(
            terminal_action(&ks("k"), false),
            Some(TerminalAction::Write("k".into()))
        );
    }

    /// 四个导航键族（含同义 `Ctrl+P` / `Ctrl+N`）一一映射到既有 `PaletteKey`。
    #[test]
    fn navigation_keys_map_to_existing_palette_keys() {
        assert_eq!(palette_nav_key(&ks("up")), Some(PaletteKey::Up));
        assert_eq!(palette_nav_key(&ks("down")), Some(PaletteKey::Down));
        assert_eq!(palette_nav_key(&ks("ctrl-p")), Some(PaletteKey::Up));
        assert_eq!(palette_nav_key(&ks("ctrl-n")), Some(PaletteKey::Down));
        assert_eq!(palette_nav_key(&ks("tab")), Some(PaletteKey::NextSection));
        assert_eq!(
            palette_nav_key(&ks("shift-tab")),
            Some(PaletteKey::PrevSection)
        );
    }

    /// 面板打开时的动作映射；`enter` / `escape` 必须留在输入框事件路径上。
    #[test]
    fn palette_actions_cover_navigation_and_own_no_submit_keys() {
        assert_eq!(
            palette_action(&ks("down"), true, false),
            Some(WorkbenchAction::SearchMove(1))
        );
        assert_eq!(
            palette_action(&ks("up"), true, false),
            Some(WorkbenchAction::SearchMove(-1))
        );
        assert_eq!(
            palette_action(&ks("ctrl-n"), true, false),
            Some(WorkbenchAction::SearchMove(1))
        );
        assert_eq!(
            palette_action(&ks("ctrl-p"), true, false),
            Some(WorkbenchAction::SearchMove(-1))
        );
        assert_eq!(
            palette_action(&ks("tab"), true, false),
            Some(WorkbenchAction::SearchSectionJump(1))
        );
        assert_eq!(
            palette_action(&ks("shift-tab"), true, false),
            Some(WorkbenchAction::SearchSectionJump(-1))
        );
        // `Enter` / `Esc` 由 `TextFieldEvent` 派发，壳层不得抢裁决（否则一次 Esc 会被判两次）。
        assert_eq!(palette_action(&ks("enter"), true, false), None);
        assert_eq!(palette_action(&ks("escape"), true, false), None);
    }

    /// 边界一：面板关闭时 `↑↓` / `⇥` 不消费，也不产生任何工作台动作。
    #[test]
    fn closed_palette_does_not_consume_navigation() {
        for source in ["up", "down", "tab", "shift-tab", "ctrl-p", "ctrl-n"] {
            assert_eq!(
                palette_action(&ks(source), false, false),
                None,
                "{source} 在面板关闭时必须放行"
            );
        }
    }

    /// 边界二：IME 组合期的 `↑↓` 属于候选窗选词，不得被列表吞掉。
    #[test]
    fn composing_input_is_never_hijacked() {
        for source in ["up", "down", "tab", "shift-tab"] {
            assert_eq!(palette_action(&ks(source), true, true), None);
            assert_eq!(settings_action(&ks(source), true, true), None);
        }
    }

    /// 边界三：文本光标移动（左右/行首行尾）绝不误接成分区跳转。
    #[test]
    fn caret_keys_are_never_remapped_to_navigation() {
        for source in [
            "left",
            "right",
            "home",
            "end",
            "shift-left",
            "shift-right",
            "backspace",
            "delete",
        ] {
            assert_eq!(palette_action(&ks(source), true, false), None, "{source}");
            assert_eq!(settings_action(&ks(source), true, false), None, "{source}");
        }
    }

    /// 设置弹窗：`↑↓` 与 `⇥`/`⇧⇥` 两组都接通分区导航；关闭时不消费。
    #[test]
    fn settings_navigation_covers_arrows_and_tabs() {
        assert_eq!(
            settings_action(&ks("down"), true, false),
            Some(WorkbenchAction::SettingsNavigate(1))
        );
        assert_eq!(
            settings_action(&ks("up"), true, false),
            Some(WorkbenchAction::SettingsNavigate(-1))
        );
        assert_eq!(
            settings_action(&ks("tab"), true, false),
            Some(WorkbenchAction::SettingsNavigate(1))
        );
        assert_eq!(
            settings_action(&ks("shift-tab"), true, false),
            Some(WorkbenchAction::SettingsNavigate(-1))
        );
        assert_eq!(settings_action(&ks("enter"), true, false), None);
        assert_eq!(settings_action(&ks("escape"), true, false), None);
        for source in ["up", "down", "tab", "shift-tab"] {
            assert_eq!(settings_action(&ks(source), false, false), None);
        }
    }

    /// 三个输入框的事件映射：`Esc` 必须进入动作链，配对 `Enter` 必须提交。
    #[test]
    fn field_events_map_to_existing_actions() {
        assert_eq!(
            search_field_action(TextFieldEvent::Changed, "设置"),
            WorkbenchAction::SetSearchQuery("设置".to_owned())
        );
        assert_eq!(
            search_field_action(TextFieldEvent::Submitted, "设置"),
            WorkbenchAction::SearchConfirm
        );
        assert_eq!(
            search_field_action(TextFieldEvent::Cancelled, ""),
            WorkbenchAction::Escape
        );

        assert_eq!(
            settings_field_action(TextFieldEvent::Changed, "字体"),
            WorkbenchAction::SetSettingsQuery("字体".to_owned())
        );
        assert_eq!(
            settings_field_action(TextFieldEvent::Cancelled, ""),
            WorkbenchAction::Escape,
            "设置搜索框 Esc 必须进入 Escape 动作链，否则覆盖层收不到关闭信号"
        );
        match settings_field_action(TextFieldEvent::Submitted, "") {
            WorkbenchAction::Notify {
                level,
                title,
                detail,
            } => {
                assert_eq!(level, ToastLevel::Warning, "无提交语义时不得伪装成功");
                assert_eq!(title, SETTINGS_SUBMIT_BOUNDARY_TITLE);
                assert!(detail.is_some_and(|d| !d.is_empty()), "必须给出替代路径");
            }
            other => panic!("设置 Enter 必须显式声明边界，实际 {other:?}"),
        }

        assert_eq!(
            pairing_field_action(TextFieldEvent::Changed, "123456"),
            WorkbenchAction::SetPairingInput("123456".to_owned())
        );
        assert_eq!(
            pairing_field_action(TextFieldEvent::Submitted, "123456"),
            WorkbenchAction::PairingSubmit,
            "配对输入框 Enter 的事件链必须真实存在"
        );
        assert_eq!(
            pairing_field_action(TextFieldEvent::Cancelled, ""),
            WorkbenchAction::CloseModal
        );
    }

    /// 真实链路（映射 → reducer）：面板打开后按 `↓` 选中第二行、按 `⇥` 跳分区、
    /// 面板关闭后同样的按键不再改变状态。
    #[test]
    fn palette_navigation_reaches_reducer_state() {
        let catalog = catalog();
        let ctx = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: false,
            snapshot: None,
            narrow: false,
            capabilities: None,
        };
        let mut state = WorkbenchState::new();
        state.dispatch(WorkbenchAction::OpenSearch, &ctx);
        assert!(state.overlay.palette().is_open());

        let ids: Vec<String> = state
            .overlay
            .palette()
            .results()
            .visible_ids()
            .into_iter()
            .map(str::to_string)
            .collect();
        assert!(ids.len() >= 2);
        assert_eq!(state.overlay.palette().active_id(), Some(ids[0].as_str()));

        let down = palette_action(&ks("down"), state.overlay.palette().is_open(), false)
            .expect("面板打开时 ↓ 必须产出动作");
        state.dispatch(down, &ctx);
        assert_eq!(
            state.overlay.palette().active_id(),
            Some(ids[1].as_str()),
            "按 ↓ 后选中必须真的下移"
        );

        let up = palette_action(&ks("up"), state.overlay.palette().is_open(), false)
            .expect("面板打开时 ↑ 必须产出动作");
        state.dispatch(up, &ctx);
        assert_eq!(state.overlay.palette().active_id(), Some(ids[0].as_str()));

        let first_section = state.overlay.palette().active_section();
        let section_order: Vec<SearchSection> = state
            .overlay
            .palette()
            .results()
            .sections()
            .iter()
            .map(|section| section.section())
            .collect();
        let jump = palette_action(&ks("tab"), state.overlay.palette().is_open(), false)
            .expect("面板打开时 ⇥ 必须产出动作");
        state.dispatch(jump, &ctx);
        assert_ne!(
            state.overlay.palette().active_section(),
            first_section,
            "按 ⇥ 后选中的分区必须真的变化"
        );
        // 落到结果集里相邻的下一分区首行（具体分区由目录内容决定，不硬编码）。
        let expected_section = section_order
            .get(1 % section_order.len())
            .copied()
            .expect("空查询结果集不得为空");
        assert_eq!(
            state.overlay.palette().active_section(),
            Some(expected_section)
        );

        // 面板关闭：同样的按键被放行，状态不变。
        state.dispatch(WorkbenchAction::Escape, &ctx); // 无查询 → 关闭
        assert!(!state.overlay.palette().is_open());
        let active = state.overlay.palette().active_id().map(str::to_string);
        for source in ["down", "up", "tab", "shift-tab"] {
            assert_eq!(
                palette_action(&ks(source), state.overlay.palette().is_open(), false),
                None
            );
        }
        assert_eq!(
            state.overlay.palette().active_id().map(str::to_string),
            active
        );
    }

    /// 终端键位：`Ctrl+C` 发 SIGINT、复制走 `Ctrl+Shift+C`、组合期不误发。
    #[test]
    fn terminal_keys_follow_windows_semantics() {
        use crate::right_panel::terminal::keys;

        assert_eq!(
            terminal_action(&ks("ctrl-c"), false),
            Some(TerminalAction::Write(keys::INTERRUPT.to_owned())),
            "Ctrl+C 必须是 SIGINT，不是复制"
        );
        assert_eq!(
            terminal_action(&ks("ctrl-shift-c"), false),
            Some(TerminalAction::Copy)
        );
        assert_eq!(
            terminal_action(&ks("ctrl-v"), false),
            Some(TerminalAction::Paste)
        );
        assert_eq!(
            terminal_action(&ks("ctrl-l"), false),
            Some(TerminalAction::Clear)
        );
        for source in [
            "up", "down", "left", "right", "home", "end", "delete", "tab",
        ] {
            assert!(
                matches!(
                    terminal_action(&ks(source), false),
                    Some(TerminalAction::Write(_))
                ),
                "{source} 必须映射为控制序列"
            );
        }
        assert_eq!(
            terminal_action(&ks("a"), false),
            Some(TerminalAction::Write("a".to_owned()))
        );
        // 组合期一律不发送，避免输入法上屏被误当终端输入。
        for source in ["a", "ctrl-c", "enter", "up"] {
            assert_eq!(terminal_action(&ks(source), true), None, "{source}");
        }
        // 其它 Ctrl 组合放行给全局键位。
        assert_eq!(terminal_action(&ks("ctrl-j"), false), None);
    }

    /// 右栏键位：页签循环、首/末、列表选择与 `/` 聚焦；脚本页签的 `↑/↓` 真的接通。
    #[test]
    fn right_panel_keys_cover_tabs_lists_and_slash() {
        use crate::right_panel::{RightPanelState, RightPanelTab};

        let mut state = RightPanelState::placeholder();
        assert_eq!(
            right_panel_action(&ks("right"), &state),
            Some(WorkbenchAction::CycleRightPanelTab(1))
        );
        assert_eq!(
            right_panel_action(&ks("left"), &state),
            Some(WorkbenchAction::CycleRightPanelTab(-1))
        );
        assert_eq!(
            right_panel_action(&ks("home"), &state),
            Some(WorkbenchAction::RightPanelTabBoundary { last: false })
        );
        assert_eq!(
            right_panel_action(&ks("end"), &state),
            Some(WorkbenchAction::RightPanelTabBoundary { last: true })
        );
        assert_eq!(
            right_panel_action(&ks("down"), &state),
            Some(WorkbenchAction::MoveDiffSelection(1))
        );
        assert_eq!(
            right_panel_action(&ks("/"), &state),
            Some(WorkbenchAction::FocusDiffFilter)
        );

        state.activate(RightPanelTab::Files);
        assert_eq!(
            right_panel_action(&ks("up"), &state),
            Some(WorkbenchAction::MoveFileSelection(-1))
        );
        assert_eq!(
            right_panel_action(&ks("/"), &state),
            Some(WorkbenchAction::FocusFileFilter)
        );

        // 脚本页签：`↑/↓` 走脚本列表（此前是死路径），`/` 不接管。
        state.activate(RightPanelTab::Scripts);
        assert_eq!(
            right_panel_action(&ks("down"), &state),
            Some(WorkbenchAction::MoveScriptSelection(1))
        );
        assert_eq!(
            right_panel_action(&ks("up"), &state),
            Some(WorkbenchAction::MoveScriptSelection(-1))
        );
        assert_eq!(right_panel_action(&ks("/"), &state), None);

        // 终端页签：`↑/↓` 属于 PTY，本层不接管。
        state.activate(RightPanelTab::Terminal);
        assert_eq!(right_panel_action(&ks("down"), &state), None);
    }

    /// 真实链路（映射 → reducer）：设置弹窗 7 分区键盘导航与 Esc 关闭。
    #[test]
    fn settings_navigation_and_escape_reach_reducer_state() {
        let catalog = catalog();
        let ctx = ActionContext {
            now_ms: 0,
            catalog: &catalog,
            connected: false,
            snapshot: None,
            narrow: false,
            capabilities: None,
        };
        let mut state = WorkbenchState::new();
        state.dispatch(WorkbenchAction::OpenSettings, &ctx);
        assert!(state.overlay.settings().is_open());
        assert_eq!(
            state.overlay.settings().active_section(),
            crate::settings::SettingsSection::Appearance
        );

        for (source, expected) in [
            ("down", crate::settings::SettingsSection::Fonts),
            ("down", crate::settings::SettingsSection::Agents),
            ("tab", crate::settings::SettingsSection::Workspace),
            ("up", crate::settings::SettingsSection::Agents),
            ("shift-tab", crate::settings::SettingsSection::Fonts),
        ] {
            let action = settings_action(&ks(source), state.overlay.settings().is_open(), false)
                .expect("设置打开时导航键必须产出动作");
            state.dispatch(action, &ctx);
            assert_eq!(
                state.overlay.settings().active_section(),
                expected,
                "{source}"
            );
        }

        // 设置搜索框 Esc：Cancelled → Escape → 关闭并登记还焦。
        let action = settings_field_action(TextFieldEvent::Cancelled, "");
        let effects = state.dispatch(action, &ctx);
        assert!(!state.overlay.settings().is_open(), "Esc 必须真的关闭设置");
        assert_eq!(
            effects,
            vec![crate::ui::state::Effect::RestoreFocus(
                crate::ui::overlay::FocusReturn::SettingsButton
            )],
            "关闭设置必须把焦点还原到齿轮按钮"
        );
        assert_eq!(state.overlay.effective_context(), "WorkbenchGlobal");
    }
}

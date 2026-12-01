//! 覆盖层宿主：单一 Esc 裁决者与焦点还原登记（Soxu #306）。
//!
//! 层级与优先级严格对齐 `pages/01-desktop-workbench.md` §5.1 与 `pages/06` §5：
//!
//! ```text
//! ModalDialog（提交/配对/回退/透视 + 设置） ＞ CommandPalette ＞ 右侧抽屉 ＞ 左侧抽屉
//! ```
//!
//! 设计要点：
//! - **单一裁决者**：Esc 的顺序、互斥与焦点还原来这里裁决一次，下层
//!   `PaletteState` / `SettingsDialog` / `ModalHost` 只作为各自的视图模型，
//!   互相之间不直接调用；避免三套 `FocusStack` 各判一次导致「按一次 Esc 关两层」；
//! - **焦点还原**：每个覆盖层记录「打开它的控件」，关闭时把它作为
//!   [`OverlayHost::take_focus_return`] 交出，由壳层把真实 `FocusHandle` 还回去；
//! - **模态锁定**：模态（含设置）打开期间任何低层覆盖层都不得夺焦；
//! - **Toast 不是焦点层**：它只是底部堆叠条，不参与 Esc，也不抢焦点。

use crate::focus::FocusLayer;
use crate::modals::{ModalHost, ModalKind};
use crate::search::{KeyOutcome, PaletteKey, PaletteState, SearchAction, SearchCatalog};
use crate::settings::{SettingsDialog, SettingsSection};

/// 覆盖层种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverlayKind {
    /// `Ctrl/Cmd+K` 命令面板。
    SearchPalette,
    /// `Ctrl/Cmd+,` 设置弹窗（属模态级）。
    Settings,
    /// 业务模态（提交/配对/回退/透视）。
    Modal(ModalKind),
    /// 左栏滑出抽屉（窄视口）。
    LeftDrawer,
    /// 右栏滑出抽屉（窄视口）。
    RightDrawer,
}

/// 打开覆盖层的结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayOpen {
    /// 本次打开成功。
    Opened,
    /// 该覆盖层已打开（幂等，不重复入栈）。
    AlreadyOpen,
    /// 被模态锁定拒绝。
    RejectedModalLock,
}

/// Esc 裁决结果（壳层据此决定是否 `stop_propagation`）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EscOutcome {
    /// 关闭了一个模态（设置或业务模态），`focus` 是要还原的控件。
    ClosedModal { focus: FocusReturn },
    /// 命令面板第一段：只清空搜索框，面板仍持有焦点。
    ClearedSearch,
    /// 关闭了命令面板。
    ClosedSearch { focus: FocusReturn },
    /// 关闭了抽屉；`focus` 是要还原的触发控件（标题栏开关或工作区行）。
    ClosedDrawer {
        kind: OverlayKind,
        focus: FocusReturn,
    },
    /// 没有任何覆盖层消费该 Esc（交由全局快捷键层，例如停止当前回合）。
    NotConsumed,
}

impl EscOutcome {
    /// 是否被覆盖层消费（决定 `cx.stop_propagation()`）。
    pub fn consumed(&self) -> bool {
        !matches!(self, Self::NotConsumed)
    }
}

/// 关闭后应把真实焦点还给哪个控件。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FocusReturn {
    /// 标题栏中央搜索触发条。
    SearchTrigger,
    /// 标题栏设置齿轮。
    SettingsButton,
    /// 标题栏左栏开关。
    SidebarToggle,
    /// 标题栏右栏开关。
    InspectorToggle,
    /// 触发抽屉的工作区行。
    WorkspaceRow,
}

/// 覆盖层宿主：持有各覆盖层的视图模型与焦点返还登记。
#[derive(Debug, Default)]
pub struct OverlayHost {
    /// 单一权威层叠（自底向顶），不依赖各子机器内部的 `FocusStack`。
    layers: Vec<FocusLayer>,
    palette: PaletteState,
    settings: SettingsDialog,
    modals: ModalHost,
    left_drawer: bool,
    right_drawer: bool,
    /// 右抽屉的触发控件（关闭/ Esc 时原样还焦，不与其他覆盖层混用 LIFO 栈）。
    right_drawer_origin: Option<FocusReturn>,
    /// 左抽屉的触发控件。
    left_drawer_origin: Option<FocusReturn>,
    /// 各覆盖层打开时的焦点来源（关闭时逐个弹出）。
    returns: Vec<FocusReturn>,
}

impl OverlayHost {
    /// 空宿主（无任何覆盖层）。
    pub fn new() -> Self {
        Self::default()
    }

    /// 命令面板只读视图。
    pub fn palette(&self) -> &PaletteState {
        &self.palette
    }

    /// 命令面板可变视图（输入、防抖推进与选中移动）。
    pub fn palette_mut(&mut self) -> &mut PaletteState {
        &mut self.palette
    }

    /// 设置弹窗只读视图。
    pub fn settings(&self) -> &SettingsDialog {
        &self.settings
    }

    /// 设置弹窗可变视图（分区切换、搜索与偏好写入）。
    pub fn settings_mut(&mut self) -> &mut SettingsDialog {
        &mut self.settings
    }

    /// 模态宿主只读视图。
    pub fn modals(&self) -> &ModalHost {
        &self.modals
    }

    /// 模态宿主可变视图。
    pub fn modals_mut(&mut self) -> &mut ModalHost {
        &mut self.modals
    }

    /// 左抽屉是否展开。
    pub fn left_drawer_open(&self) -> bool {
        self.left_drawer
    }

    /// 右抽屉是否展开。
    pub fn right_drawer_open(&self) -> bool {
        self.right_drawer
    }

    /// 是否存在模态级覆盖层（业务模态或设置）。
    pub fn modal_open(&self) -> bool {
        self.modals.is_open() || self.settings.is_open()
    }

    /// 模态锁定是否生效。
    pub fn focus_locked(&self) -> bool {
        self.modal_open()
    }

    /// 当前生效的焦点上下文（与 [`crate::focus::FocusLayer`] 同源字符串）。
    pub fn effective_context(&self) -> &'static str {
        self.layers
            .last()
            .map_or(FocusLayer::WorkbenchGlobal.key_context(), |layer| {
                layer.key_context()
            })
    }

    /// 当前层叠顺序（自底向顶），诊断与证据用。
    pub fn layers(&self) -> &[FocusLayer] {
        &self.layers
    }

    /// 打开命令面板；模态打开时被拒绝。
    pub fn open_palette(&mut self, catalog: &SearchCatalog, origin: FocusReturn) -> OverlayOpen {
        if self.palette.is_open() {
            return OverlayOpen::AlreadyOpen;
        }
        if self.focus_locked() {
            return OverlayOpen::RejectedModalLock;
        }
        if !self.palette.open(catalog) {
            return OverlayOpen::RejectedModalLock;
        }
        self.push_layer(crate::focus::FocusLayer::CommandPalette);
        self.returns.push(origin);
        OverlayOpen::Opened
    }

    /// 打开设置弹窗；已有模态时被拒绝（模态互斥）。
    pub fn open_settings(&mut self, origin: FocusReturn) -> OverlayOpen {
        if self.settings.is_open() {
            return OverlayOpen::AlreadyOpen;
        }
        if self.modal_open() {
            return OverlayOpen::RejectedModalLock;
        }
        if !self.settings.open_dialog() {
            return OverlayOpen::RejectedModalLock;
        }
        self.push_layer(crate::focus::FocusLayer::ModalDialog);
        self.returns.push(origin);
        OverlayOpen::Opened
    }

    /// 打开业务模态；已有模态（含设置）时被拒绝。
    pub fn open_modal(&mut self, kind: ModalKind, origin: FocusReturn) -> OverlayOpen {
        if self.modals.kind() == Some(kind) {
            return OverlayOpen::AlreadyOpen;
        }
        if self.modal_open() {
            return OverlayOpen::RejectedModalLock;
        }
        if !self.modals.open_modal(kind) {
            return OverlayOpen::RejectedModalLock;
        }
        self.push_layer(crate::focus::FocusLayer::ModalDialog);
        self.returns.push(origin);
        OverlayOpen::Opened
    }

    /// 打开/收起左抽屉（窄视口）。模态打开时不响应。
    pub fn toggle_left_drawer(&mut self, origin: FocusReturn) -> OverlayOpen {
        self.toggle_drawer(OverlayKind::LeftDrawer, origin)
    }

    /// 打开/收起右抽屉（窄视口）。模态打开时不响应。
    pub fn toggle_right_drawer(&mut self, origin: FocusReturn) -> OverlayOpen {
        self.toggle_drawer(OverlayKind::RightDrawer, origin)
    }

    fn toggle_drawer(&mut self, kind: OverlayKind, origin: FocusReturn) -> OverlayOpen {
        if self.focus_locked() {
            return OverlayOpen::RejectedModalLock;
        }
        match kind {
            OverlayKind::LeftDrawer => self.left_drawer = !self.left_drawer,
            OverlayKind::RightDrawer => self.right_drawer = !self.right_drawer,
            _ => return OverlayOpen::RejectedModalLock,
        }
        if self.drawer_open(kind) {
            self.push_layer(crate::focus::FocusLayer::WorkbenchGlobal);
            match kind {
                OverlayKind::RightDrawer => self.right_drawer_origin = Some(origin),
                OverlayKind::LeftDrawer => self.left_drawer_origin = Some(origin),
                _ => {}
            }
        } else {
            match kind {
                OverlayKind::RightDrawer => self.right_drawer_origin = None,
                OverlayKind::LeftDrawer => self.left_drawer_origin = None,
                _ => {}
            }
            self.pop_layer_if(crate::focus::FocusLayer::WorkbenchGlobal);
        }
        OverlayOpen::Opened
    }

    fn drawer_open(&self, kind: OverlayKind) -> bool {
        match kind {
            OverlayKind::LeftDrawer => self.left_drawer,
            OverlayKind::RightDrawer => self.right_drawer,
            _ => false,
        }
    }

    /// 强制关闭某抽屉（点击遮罩或切到宽断点时调用）。
    pub fn close_drawer(&mut self, kind: OverlayKind) {
        match kind {
            OverlayKind::LeftDrawer if self.left_drawer => {
                self.left_drawer = false;
                self.left_drawer_origin = None;
                self.pop_layer_if(crate::focus::FocusLayer::WorkbenchGlobal);
            }
            OverlayKind::RightDrawer if self.right_drawer => {
                self.right_drawer = false;
                self.right_drawer_origin = None;
                self.pop_layer_if(crate::focus::FocusLayer::WorkbenchGlobal);
            }
            _ => {}
        }
    }

    /// Esc 单一裁决入口。
    ///
    /// 顺序：业务模态 → 设置 → 命令面板（先清空再关闭）→ 右抽屉 → 左抽屉。
    /// 与 `pages/06` §二的双段 Esc、`pages/01` §5.1 的层级完全一致。
    pub fn escape(&mut self, catalog: &SearchCatalog) -> EscOutcome {
        if self.modals.is_open() && self.modals.handle_escape() {
            self.pops_for_modal();
            return EscOutcome::ClosedModal {
                focus: self.pop_return_or(FocusReturn::WorkspaceRow),
            };
        }
        if self.settings.is_open() && self.settings.handle_escape() {
            self.pops_for_modal();
            return EscOutcome::ClosedModal {
                focus: self.pop_return_or(FocusReturn::SettingsButton),
            };
        }
        if self.palette.is_open() {
            if self.palette.has_query() {
                self.palette.clear_query(catalog);
                return EscOutcome::ClearedSearch;
            }
            self.palette.close();
            self.pop_layer_if(crate::focus::FocusLayer::CommandPalette);
            return EscOutcome::ClosedSearch {
                focus: self.pop_return_or(FocusReturn::SearchTrigger),
            };
        }
        if self.right_drawer {
            // 还焦目标必须在关闭前取出：`close_drawer` 会清掉它。
            let focus = self
                .right_drawer_origin
                .take()
                .unwrap_or(FocusReturn::InspectorToggle);
            self.close_drawer(OverlayKind::RightDrawer);
            self.pop_layer_if(crate::focus::FocusLayer::WorkbenchGlobal);
            return EscOutcome::ClosedDrawer {
                kind: OverlayKind::RightDrawer,
                focus,
            };
        }
        if self.left_drawer {
            let focus = self
                .left_drawer_origin
                .take()
                .unwrap_or(FocusReturn::SidebarToggle);
            self.close_drawer(OverlayKind::LeftDrawer);
            self.pop_layer_if(crate::focus::FocusLayer::WorkbenchGlobal);
            return EscOutcome::ClosedDrawer {
                kind: OverlayKind::LeftDrawer,
                focus,
            };
        }
        EscOutcome::NotConsumed
    }

    /// 命令面板键位裁决。
    ///
    /// `Toggle` / `Escape` / `Confirm` 会改变层叠与焦点，必须由本宿主处理；
    /// 纯选中移动（`↑↓`、`⇥`）才委托给 `search::keymap` 的纯函数。
    pub fn palette_key(&mut self, key: PaletteKey, catalog: &SearchCatalog) -> KeyOutcome {
        match key {
            PaletteKey::Toggle => {
                if self.palette.is_open() {
                    KeyOutcome::Ignored
                } else if self.open_palette(catalog, FocusReturn::SearchTrigger)
                    == OverlayOpen::Opened
                {
                    KeyOutcome::Opened
                } else {
                    KeyOutcome::Ignored
                }
            }
            PaletteKey::Escape => match self.escape(catalog) {
                EscOutcome::ClearedSearch => KeyOutcome::Cleared,
                EscOutcome::ClosedSearch { .. } => KeyOutcome::Closed,
                _ => KeyOutcome::Ignored,
            },
            PaletteKey::Confirm => match self.confirm_palette() {
                Some(action) => KeyOutcome::Confirmed(action),
                None => KeyOutcome::Ignored,
            },
            other => {
                let context = crate::search::KeyContext::new(0, catalog);
                crate::search::resolve(self.palette_mut(), other, &context)
            }
        }
    }

    /// 执行命令面板选中项；返回待执行语义动作。
    pub fn confirm_palette(&mut self) -> Option<SearchAction> {
        match self.palette.confirm() {
            KeyOutcome::Confirmed(action) => {
                self.pop_layer_if(crate::focus::FocusLayer::CommandPalette);
                // 焦点返还保留在栈里，由调用方 `take_focus_return()` 取走并真正还焦。
                Some(action)
            }
            _ => None,
        }
    }

    /// 取走待还原的焦点目标（壳层用真实 `FocusHandle` 还焦）。
    pub fn take_focus_return(&mut self) -> Option<FocusReturn> {
        self.returns.pop()
    }

    /// 切换设置分区（键盘 `↑↓` 或鼠标点击共用）。
    pub fn activate_settings_section(&mut self, section: SettingsSection) {
        self.settings.activate(section);
    }

    /// 自栈顶关闭一个 `ModalDialog` 层（子机器的 `handle_escape` 已完成状态清理）。
    fn pops_for_modal(&mut self) {
        self.pop_layer_if(FocusLayer::ModalDialog);
    }

    fn push_layer(&mut self, layer: FocusLayer) {
        // 覆盖层内部已各自校验互斥，这里的重复只可能是幂等，忽略即可。
        if self.layers.last() != Some(&layer) {
            self.layers.push(layer);
        }
    }

    fn pop_layer_if(&mut self, layer: FocusLayer) {
        if self.layers.last() == Some(&layer) {
            self.layers.pop();
        }
    }

    fn pop_return_or(&mut self, fallback: FocusReturn) -> FocusReturn {
        self.returns.pop().unwrap_or(fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::{SearchAction, SearchCatalog, SearchItem, SearchSection};

    fn catalog() -> SearchCatalog {
        let mut catalog = SearchCatalog::seeded();
        catalog.push(SearchItem::new(
            "sess-1",
            SearchSection::Sessions,
            "feat/306 壳层",
            SearchAction::OpenSession {
                session_id: "sess-1".to_owned(),
            },
        ));
        catalog
    }

    /// 模态优先级：业务模态 > 命令面板 > 抽屉，一次 Esc 只关一层。
    #[test]
    fn escape_closes_exactly_one_layer_in_priority_order() {
        let catalog = catalog();
        let mut host = OverlayHost::new();
        assert_eq!(
            host.open_palette(&catalog, FocusReturn::SearchTrigger),
            OverlayOpen::Opened
        );
        host.palette_mut().set_query("设置", 0);

        // 模态可以叠在面板之上（打开时把面板压到下层）。
        assert_eq!(
            host.open_modal(ModalKind::Inspector, FocusReturn::WorkspaceRow),
            OverlayOpen::Opened
        );
        assert_eq!(host.effective_context(), "ModalDialog");

        // 第一次 Esc：只关模态，命令面板仍在。
        assert_eq!(
            host.escape(&catalog),
            EscOutcome::ClosedModal {
                focus: FocusReturn::WorkspaceRow
            }
        );
        assert!(!host.modals().is_open());
        assert!(host.palette().is_open());
        assert_eq!(host.effective_context(), "CommandPalette");

        // 第二次：面板有查询 → 只清空。
        assert_eq!(host.escape(&catalog), EscOutcome::ClearedSearch);
        assert!(!host.palette().has_query());
        assert!(host.palette().is_open());

        // 第三次：关闭面板并交出焦点来源。
        assert_eq!(
            host.escape(&catalog),
            EscOutcome::ClosedSearch {
                focus: FocusReturn::SearchTrigger
            }
        );
        assert!(!host.palette().is_open());
        assert_eq!(host.effective_context(), "WorkbenchGlobal");

        // 第四次：无覆盖层消费。
        assert_eq!(host.escape(&catalog), EscOutcome::NotConsumed);
        assert!(!host.escape(&catalog).consumed());
    }

    /// 模态锁定：模态打开时命令面板与抽屉都不得夺焦。
    #[test]
    fn modal_lock_rejects_palette_and_drawers() {
        let catalog = catalog();
        let mut host = OverlayHost::new();
        assert_eq!(
            host.open_settings(FocusReturn::SettingsButton),
            OverlayOpen::Opened
        );
        assert!(host.focus_locked());

        assert_eq!(
            host.open_palette(&catalog, FocusReturn::SearchTrigger),
            OverlayOpen::RejectedModalLock
        );
        assert_eq!(
            host.toggle_left_drawer(FocusReturn::SidebarToggle),
            OverlayOpen::RejectedModalLock
        );
        assert_eq!(
            host.toggle_right_drawer(FocusReturn::InspectorToggle),
            OverlayOpen::RejectedModalLock
        );
        assert_eq!(
            host.open_modal(ModalKind::Commit, FocusReturn::WorkspaceRow),
            OverlayOpen::RejectedModalLock
        );
        assert_eq!(host.effective_context(), "ModalDialog");
        assert!(!host.left_drawer_open());
        assert!(!host.right_drawer_open());
    }

    /// 设置关闭后焦点交还给齿轮按钮。
    #[test]
    fn settings_escape_returns_focus_to_gear() {
        let catalog = catalog();
        let mut host = OverlayHost::new();
        assert_eq!(
            host.open_settings(FocusReturn::SettingsButton),
            OverlayOpen::Opened
        );
        assert_eq!(
            host.escape(&catalog),
            EscOutcome::ClosedModal {
                focus: FocusReturn::SettingsButton
            }
        );
        assert!(!host.settings().is_open());
        assert_eq!(host.effective_context(), "WorkbenchGlobal");
        assert_eq!(host.take_focus_return(), None, "焦点返还只交出一次");
    }

    /// 抽屉在窄视口独立开关，Esc 依次关右再关左。
    #[test]
    fn drawers_toggle_and_escape_after_modals() {
        let catalog = catalog();
        let mut host = OverlayHost::new();
        assert_eq!(
            host.toggle_right_drawer(FocusReturn::InspectorToggle),
            OverlayOpen::Opened
        );
        assert_eq!(
            host.toggle_left_drawer(FocusReturn::SidebarToggle),
            OverlayOpen::Opened
        );
        assert_eq!(
            host.escape(&catalog),
            EscOutcome::ClosedDrawer {
                kind: OverlayKind::RightDrawer,
                focus: FocusReturn::InspectorToggle,
            }
        );
        assert!(host.left_drawer_open() && !host.right_drawer_open());
        assert_eq!(
            host.escape(&catalog),
            EscOutcome::ClosedDrawer {
                kind: OverlayKind::LeftDrawer,
                focus: FocusReturn::SidebarToggle,
            }
        );
        assert!(!host.left_drawer_open());
        assert_eq!(host.escape(&catalog), EscOutcome::NotConsumed);
    }

    /// 重复打开同一覆盖层是幂等的，不重复入栈。
    #[test]
    fn opening_twice_is_idempotent() {
        let catalog = catalog();
        let mut host = OverlayHost::new();
        assert_eq!(
            host.open_palette(&catalog, FocusReturn::SearchTrigger),
            OverlayOpen::Opened
        );
        assert_eq!(
            host.open_palette(&catalog, FocusReturn::SearchTrigger),
            OverlayOpen::AlreadyOpen
        );
        assert_eq!(host.layers().len(), 1);
    }

    /// 面板确认后弹出动作并还原焦点。
    #[test]
    fn confirming_palette_yields_action_and_restores_focus() {
        let catalog = catalog();
        let mut host = OverlayHost::new();
        host.open_palette(&catalog, FocusReturn::SearchTrigger);
        assert!(host.palette_mut().select("sess-1"));
        let action = host.confirm_palette().expect("选中行必须能执行");
        assert_eq!(
            action,
            SearchAction::OpenSession {
                session_id: "sess-1".to_owned()
            }
        );
        assert!(!host.palette().is_open());
        assert_eq!(host.effective_context(), "WorkbenchGlobal");
        assert_eq!(host.take_focus_return(), Some(FocusReturn::SearchTrigger));
    }
}

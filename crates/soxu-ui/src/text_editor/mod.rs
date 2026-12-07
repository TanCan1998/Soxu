//! 多行编辑器：自动换行、按行数增高、内部滚动、选区与剪贴板、撤销重做、IME 组合护栏。
//!
//! 事件语义：`Change` 只代表真实编辑（键入、粘贴、菜单、IME 上屏、撤销重做），`set_value`
//! 不派发；`PressEnter` 只在非组合态派发，Shift+Enter 由编辑器自己插入换行；组合期
//! `Enter` / `Shift+Enter` / `Mod+Enter` / `Esc` 全部吞掉，绝不提交或取消。
//!
//! 模块边界：`state` 持有编辑状态与文本操作，`input` 处理键盘与平台输入接口，
//! `render` 只做绘制与浮层菜单，`view` 是轻量视图壳，`layout` 负责换行排版。

use std::cell::Cell;
use std::rc::Rc;

use gpui::{Bounds, FocusHandle, Pixels, SharedString};

use crate::text_input::TextModel;

mod input;
mod layout;
mod render;
mod state;
#[cfg(test)]
mod tests;
mod view;

pub use view::{TextEditor, set_value_without_change};

use layout::Layout;

/// 光标竖线宽度（亚像素宽度保证高 DPI 下不断线）。
const CARET_WIDTH_PX: f32 = 1.5;

/// 多行编辑器发出的编辑、按键及焦点事件。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEditorEvent {
    /// 真实编辑发生；`set_value` 不触发。
    Change,
    /// 非组合态下按下 Enter；`secondary` 为 Ctrl/Cmd。
    PressEnter {
        /// 是否按下当前平台的主快捷键修饰键。
        secondary: bool,
        /// 是否同时按下 Shift。
        shift: bool,
    },
    /// 焦点进入编辑器。
    Focus,
    /// 焦点离开编辑器。
    Blur,
}

/// 多行编辑状态、IME 平台输入处理和原生 GPUI 渲染。
pub struct TextEditorState {
    pub(crate) model: TextModel,
    pub(crate) placeholder: SharedString,
    pub(crate) focus: FocusHandle,
    pub(crate) scroll: gpui::ScrollHandle,
    pub(crate) min_rows: usize,
    pub(crate) max_rows: usize,
    pub(crate) menu: Option<gpui::Point<Pixels>>,
    pub(crate) layout: Option<Rc<Layout>>,
    pub(crate) width: Pixels,
    pub(crate) text_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    pub(crate) drag_anchor: Option<usize>,
    pub(crate) reveal_caret: bool,
    pub(crate) composition_start: Option<String>,
    pub(crate) bar: Rc<crate::scrollbar::ScrollbarState>,
    /// 保持焦点订阅存活；丢掉它们会静默丢失 Focus/Blur 事件。
    pub(crate) _focus_subs: Vec<gpui::Subscription>,
}

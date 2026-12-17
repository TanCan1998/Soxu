//! 输入控件占位文案刷新：`soxu-ui` 的 `TextField`/`TextEditorState` 占位在构造时固定，
//! 语言切换时在桌面端就地重建单行输入实体，并保留当前文本与焦点；多行输入由视图层
//! 叠加本地化占位层，避免重建编辑器状态。

use gpui::{App, AppContext, Entity, Focusable, SharedString, Window};
use soxu_ui::text_input::TextField;

/// 以新占位文案重建单行输入实体，保留已输入文本与当前焦点。
pub(crate) fn refresh_text_field(
    old: &Entity<TextField>,
    placeholder: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextField> {
    let value = old.read(cx).text().to_owned();
    let focused = old.read(cx).focus_handle(cx).is_focused(window);
    let field = cx.new(|cx| {
        let mut field = TextField::new(placeholder, cx);
        field.set_value(&value, cx);
        field
    });
    if focused {
        field.read(cx).focus_handle(cx).focus(window, cx);
    }
    field
}

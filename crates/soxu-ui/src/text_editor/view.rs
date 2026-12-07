//! 视图壳：只承载元素 id 与状态实体引用，渲染时挂载状态实体。

use gpui::{
    App, Entity, InteractiveElement, IntoElement, ParentElement, RenderOnce, Styled, Window, div,
};

use super::TextEditorState;

/// 轻量视图壳。输入内容、滚动与焦点均保存在跨帧的 `TextEditorState` 实体中。
#[derive(gpui::IntoElement)]
pub struct TextEditor {
    id: gpui::ElementId,
    state: Entity<TextEditorState>,
}

impl TextEditor {
    /// 挂载既有编辑器实体；同一父容器下的 id 必须唯一。
    pub fn new(id: impl Into<gpui::ElementId>, state: &Entity<TextEditorState>) -> Self {
        Self {
            id: id.into(),
            state: state.clone(),
        }
    }
}

impl RenderOnce for TextEditor {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        div().id(self.id).min_w_0().w_full().child(self.state)
    }
}

/// 宿主回填草稿时使用：不触发 `Change`。
pub fn set_value_without_change(state: &mut TextEditorState, text: String) {
    state.model.set_text(&text);
    state.reveal_caret = true;
}

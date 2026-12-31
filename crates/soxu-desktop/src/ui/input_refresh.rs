//! 单行输入控件的本地化占位叠加层。
//!
//! `soxu-ui` 的 `TextField` 占位文案在构造时固定；桌面端统一以空占位创建输入实体，
//! 由渲染层在文本为空时叠加当前界面的占位文案。占位层自身观察输入实体变化，
//! 因此输入首字/清空时无需父视图重绘即可立即显示或隐藏，且不重建、不触碰编辑态。

#[cfg(test)]
use std::collections::BTreeMap;

#[cfg(test)]
use gpui::EntityId;
use gpui::prelude::*;
use gpui::{
    App, Context, Entity, IntoElement, ParentElement, Render, RenderOnce, Role, SharedString,
    Styled, Subscription, Window, div, px,
};
use soxu_ui::a11y::A11yExt;
use soxu_ui::text_input::{FOCUSED_PLACEHOLDER_INSET_PX, TextField, placeholder_color};

use crate::i18n::LocalizedStr;
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state;
use crate::tokens::typography;

#[cfg(test)]
thread_local! {
    /// 测试辅助：记录每个占位层最近一次实际落图的占位文案（`None` 表示已非空）。
    static RENDERED_PLACEHOLDERS: std::cell::RefCell<
        BTreeMap<(EntityId, &'static str), Option<String>>,
    > = const { std::cell::RefCell::new(BTreeMap::new()) };
    /// 测试辅助：记录外层无障碍标签（当前语言解析出的占位名称）。
    static RENDERED_PLACEHOLDER_LABELS: std::cell::RefCell<
        BTreeMap<(EntityId, &'static str), String>,
    > = const { std::cell::RefCell::new(BTreeMap::new()) };
}

#[cfg(test)]
pub(crate) fn last_rendered_placeholder(
    field: EntityId,
    key: &'static str,
) -> Option<Option<String>> {
    RENDERED_PLACEHOLDERS.with_borrow(|map| map.get(&(field, key)).cloned())
}

#[cfg(test)]
pub(crate) fn last_rendered_placeholder_label(
    field: EntityId,
    key: &'static str,
) -> Option<String> {
    RENDERED_PLACEHOLDER_LABELS.with_borrow(|map| map.get(&(field, key)).cloned())
}

/// 单行输入的本地化占位层（独立实体，观察输入实体的文本/组合态变化）。
pub(crate) struct PlaceholderLayer {
    field: Entity<TextField>,
    placeholder: LocalizedStr,
    _observation: Subscription,
}

impl PlaceholderLayer {
    fn new(field: Entity<TextField>, placeholder: LocalizedStr, cx: &mut Context<Self>) -> Self {
        let observation = cx.observe(&field, |_, _, cx| cx.notify());
        Self {
            field,
            placeholder,
            _observation: observation,
        }
    }
}

impl Render for PlaceholderLayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (empty, focused) = {
            let field = self.field.read(cx);
            (field.is_empty(), field.is_focused(window))
        };
        let palette = theme_state::current(cx).palette();
        let ui_family = soxu_ui::theme::typography::current(cx).ui_family;
        let placeholder = self.placeholder;
        #[cfg(test)]
        RENDERED_PLACEHOLDERS.with_borrow_mut(|map| {
            map.insert(
                (self.field.entity_id(), placeholder.key()),
                empty.then(|| placeholder.text().to_owned()),
            );
        });
        div().when(empty, |layer| {
            record_placeholder_family(&ui_family);
            layer
                .debug_selector(move || format!("input-placeholder:{}", placeholder.key()))
                .absolute()
                .top(px(0.0))
                .left(px(if focused {
                    FOCUSED_PLACEHOLDER_INSET_PX
                } else {
                    0.0
                }))
                .right(px(0.0))
                .h(px(20.0))
                .font_family(ui_family.clone())
                .text_size(px(typography::TEXT_BODY_PX))
                .line_height(px(20.0))
                .text_color(placeholder_color(&palette))
                .child(SharedString::from(placeholder.text().to_owned()))
        })
    }
}

/// 带本地化占位叠加层的单行输入视图。
#[derive(IntoElement)]
pub(crate) struct PlaceholderInput {
    field: Entity<TextField>,
    placeholder: LocalizedStr,
    _palette: Palette,
}

impl PlaceholderInput {
    /// 包装一个桌面端单行输入实体；`placeholder` 每次渲染按当前界面语言解析。
    pub(crate) fn new(
        field: &Entity<TextField>,
        placeholder: LocalizedStr,
        palette: &Palette,
    ) -> Self {
        Self {
            field: field.clone(),
            placeholder,
            _palette: *palette,
        }
    }
}

impl RenderOnce for PlaceholderInput {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let field = self.field;
        let placeholder = self.placeholder;
        // 占位层按（输入实体 + 占位键 + 当前语言）缓存；语言切换只重建轻量占位层实体，
        // 输入实体本身、草稿、选区、IME 组合、撤销栈与焦点均保持不变。
        let layer_key = SharedString::from(format!(
            "placeholder-layer:{:?}:{}:{}",
            field.entity_id(),
            placeholder.key(),
            crate::i18n::runtime_locale()
        ));
        let field_for_layer = field.clone();
        let layer = window.use_keyed_state(layer_key, cx, |_window, cx| {
            PlaceholderLayer::new(field_for_layer, placeholder, cx)
        });
        let label = placeholder.text().to_owned();
        #[cfg(test)]
        RENDERED_PLACEHOLDER_LABELS.with_borrow_mut(|map| {
            map.insert((field.entity_id(), placeholder.key()), label.clone());
        });
        let wrapper_id = SharedString::from(format!(
            "placeholder-input:{:?}:{}",
            field.entity_id(),
            placeholder.key()
        ));
        let wrapper_selector = format!("input-field:{}", placeholder.key());
        div()
            .id(wrapper_id)
            .debug_selector(move || wrapper_selector.clone())
            .a11y(Role::TextInput, label)
            .relative()
            .w_full()
            .h(px(20.0))
            .overflow_hidden()
            .child(layer)
            .child(field)
    }
}

fn record_placeholder_family(family: &SharedString) {
    #[cfg(test)]
    test_hooks::record(family);
    #[cfg(not(test))]
    let _ = family;
}

#[cfg(test)]
pub(crate) fn last_rendered_placeholder_family() -> Option<String> {
    test_hooks::last_rendered_family()
}

#[cfg(test)]
mod test_hooks {
    use std::cell::RefCell;

    thread_local! {
        static RENDERED_PLACEHOLDER_FAMILY: RefCell<Option<gpui::SharedString>> =
            const { RefCell::new(None) };
    }

    pub(super) fn record(family: &gpui::SharedString) {
        RENDERED_PLACEHOLDER_FAMILY.with_borrow_mut(|slot| *slot = Some(family.clone()));
    }

    pub(super) fn last_rendered_family() -> Option<String> {
        RENDERED_PLACEHOLDER_FAMILY.with_borrow(|slot| slot.as_ref().map(ToString::to_string))
    }
}

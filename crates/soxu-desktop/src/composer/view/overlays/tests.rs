//! GPUI 在 prepaint 中按元素 ID 和角色创建节点，再写入标签和动作。
//! 测试窗口没有接入平台读屏服务，直接校验同一套生产元素接口。

use gpui::{AccessibleAction, Element, Role, accesskit::Node};

use super::*;
use crate::composer::{chips, text};

fn element_node(element: &impl Element, role: Role) -> Node {
    assert_eq!(element.a11y_role(), Some(role), "缺少无障碍角色");
    assert!(element.id().is_some(), "缺少稳定元素标识");
    let mut node = Node::new(role);
    element.write_a11y_info(&mut node);
    node
}

#[test]
fn menu_containers_expose_localized_titles_and_stable_ids() {
    let palette = Palette::dark();
    let previous = crate::i18n::runtime_locale();
    for title in [
        copy::PLUS_MENU_TITLE,
        copy::PERMISSION_MENU_TITLE,
        copy::HANDOFF_MENU_TITLE,
    ] {
        let id = Element::id(&menu_shell(title, &palette));
        for locale in ["zh-CN", "zh-TW", "en-US"] {
            crate::i18n::set_runtime_locale(locale);
            let panel = menu_shell(title, &palette);
            let node = element_node(&panel, Role::Menu);
            assert_eq!(node.label(), Some(title.text()));
            assert_eq!(Element::id(&panel), id);
        }
    }
    crate::i18n::set_runtime_locale(&previous);
}

#[gpui::test]
fn plus_menu_exposes_labels_reasons_and_only_enabled_clicks(cx: &mut gpui::TestAppContext) {
    cx.update(soxu_ui::init);
    let (composer, visual) = cx.add_window_view(ComposerView::new);
    composer.update(visual, |view, cx| {
        let palette = Palette::dark();
        for (index, item) in chips::PLUS_MENU_ITEMS.iter().enumerate() {
            let key = item.key;
            let enabled = item.is_enabled();
            let id = format!("plus-{key}");
            let (row, label) = if let Some(reason) = item.unavailable_reason() {
                let reason = text::plus_unavailable_reason(reason);
                (
                    menu_row_with_reason(id, item.label, reason.as_ref(), key, &palette),
                    format!("{}（{reason}）", item.label),
                )
            } else {
                (
                    menu_row(id, item.label, true, false, &palette),
                    item.label.to_owned(),
                )
            };
            let focus = view.focus_for(format!("plus-menu:{key}"), cx);
            let row = activate_control(
                row,
                enabled,
                400 + index,
                &focus,
                &palette,
                cx,
                |_, _, _| {},
            );
            let node = element_node(&row, Role::MenuItem);
            assert_eq!(node.label(), Some(label.as_str()), "{key}");
            assert_eq!(
                node.supports_action(AccessibleAction::Click),
                enabled,
                "{key}"
            );
        }
    });
}

#[test]
fn permission_options_expose_exclusive_checked_state() {
    use soxu_protocol::PermissionLevel::{Ask, ReadOnly};

    let palette = Palette::light();
    for current in [Ask, ReadOnly] {
        for level in [Ask, ReadOnly] {
            let row = permission_row(level, true, level == current, &palette);
            let node = element_node(&row, Role::MenuItemRadio);
            assert_eq!(
                node.label(),
                Some(super::super::support::permission_label(level).text())
            );
            assert_eq!(node.toggled(), Some(gpui::Toggled::from(level == current)));
        }
    }
}

#[test]
fn handoff_items_with_the_same_model_identify_their_agent() {
    let palette = Palette::dark();
    let label = format!("Model · {}", copy::HANDOFF_DEFAULT_THINKING);
    for agent in ["Claude", "Codex"] {
        let row = handoff_row(format!("handoff-{agent}"), agent, &label, &palette);
        let node = element_node(&row, Role::MenuItem);
        let expected = format!("{agent} · {label}");
        assert_eq!(node.label(), Some(expected.as_str()));
    }
}

#[gpui::test]
fn autocomplete_exposes_localized_lists_and_only_selectable_rows_have_actions(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(soxu_ui::init);
    let (composer, visual) = cx.add_window_view(ComposerView::new);
    composer.update(visual, |view, cx| {
        let palette = Palette::dark();
        let previous = crate::i18n::runtime_locale();
        for locale in ["zh-CN", "zh-TW", "en-US"] {
            crate::i18n::set_runtime_locale(locale);
            for kind in [AutocompleteKind::Slash, AutocompleteKind::Agent] {
                let mut auto = Autocomplete {
                    kind,
                    query: String::new(),
                    selected: 0,
                    rows: vec![
                        ("first".into(), "First detail".into()),
                        ("second".into(), "Second detail".into()),
                    ],
                    targets: Vec::new(),
                };
                let panel = view.autocomplete_panel(&auto, &palette, cx);
                assert_eq!(
                    element_node(&panel, Role::ListBox).label(),
                    Some(kind.title().text())
                );
                for selected in 0..auto.rows.len() {
                    auto.selected = selected;
                    for (index, (value, detail)) in auto.rows.iter().enumerate() {
                        let row = view.autocomplete_row(&auto, index, &palette, cx);
                        let node = element_node(&row, Role::ListBoxOption);
                        assert_eq!(node.label(), Some(value.as_str()));
                        assert_eq!(node.description(), Some(detail.as_str()));
                        assert_eq!(node.is_selected(), Some(index == selected));
                        assert!(node.supports_action(AccessibleAction::Click));
                        assert!(node.supports_action(AccessibleAction::Focus));
                    }
                }
            }
            let Some(auto) = crate::composer::autocomplete::compute("#", &[]) else {
                panic!("# 应生成只读说明浮层");
            };
            let panel = view.autocomplete_panel(&auto, &palette, cx);
            assert_eq!(panel.a11y_role(), None);
            let row = view.autocomplete_row(&auto, 0, &palette, cx);
            let node = element_node(&row, Role::Label);
            let expected = format!(
                "{} · {}",
                copy::AUTOCOMPLETE_HASH_UNAVAILABLE,
                copy::AUTOCOMPLETE_HASH_HINT
            );
            assert_eq!(node.value(), Some(expected.as_str()));
            assert_eq!(node.is_selected(), None);
            assert!(!node.supports_action(AccessibleAction::Click));
            assert!(!node.supports_action(AccessibleAction::Focus));
        }
        crate::i18n::set_runtime_locale(&previous);
    });
}

#[gpui::test]
fn picker_groups_are_distinct_and_expose_checked_rows_and_read_only_empty_states(
    cx: &mut gpui::TestAppContext,
) {
    cx.update(soxu_ui::init);
    let (composer, visual) = cx.add_window_view(ComposerView::new);
    composer.update(visual, |view, cx| {
        let palette = Palette::light();
        let previous = crate::i18n::runtime_locale();
        for locale in ["zh-CN", "zh-TW", "en-US"] {
            crate::i18n::set_runtime_locale(locale);
            let groups = [
                copy::PICKER_AGENT_SECTION,
                copy::PICKER_MODEL_SECTION,
                copy::PICKER_THINKING_SECTION,
            ];
            let mut ids = Vec::new();
            for title in groups {
                let group = picker_group(title, &palette);
                assert_eq!(
                    element_node(&group, Role::RadioGroup).label(),
                    Some(title.text())
                );
                let Some(id) = Element::id(&group) else {
                    panic!("选择器分组缺少稳定元素标识");
                };
                assert!(!ids.contains(&id));
                ids.push(id);
            }
            for text in [copy::PICKER_NO_AGENTS, copy::PICKER_NO_MODELS] {
                let empty = picker_empty(text, &palette);
                let node = element_node(&empty, Role::Label);
                assert_eq!(node.value(), Some(text.text()));
                assert!(!node.supports_action(AccessibleAction::Click));
                assert!(!node.supports_action(AccessibleAction::Focus));
            }
            let focus = view.focus_for("picker-thinking:None", cx);
            for selected in [true, false] {
                let row = activate_control(
                    picker_row(
                        "picker-thinking-None".into(),
                        selected,
                        copy::PICKER_DEFAULT_THINKING,
                        &palette,
                    ),
                    true,
                    640,
                    &focus,
                    &palette,
                    cx,
                    |_, _, _| {},
                );
                let node = element_node(&row, Role::RadioButton);
                assert_eq!(node.label(), Some(copy::PICKER_DEFAULT_THINKING.text()));
                assert_eq!(node.toggled(), Some(gpui::Toggled::from(selected)));
                assert!(node.supports_action(AccessibleAction::Click));
            }
        }
        crate::i18n::set_runtime_locale(&previous);
    });
}

//! GPUI 在 prepaint 中按元素 ID 和角色创建节点，再写入标签和动作。
//! 测试窗口没有接入平台读屏服务，直接校验同一套生产元素接口。

use gpui::{AccessibleAction, Element, Role, accesskit::Node};

use super::*;
use crate::composer::{chips, text};

fn menu_node(element: &impl Element, role: Role) -> Node {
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
            let node = menu_node(&panel, Role::Menu);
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
            let node = menu_node(&row, Role::MenuItem);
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
            let node = menu_node(&row, Role::MenuItemRadio);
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
        let node = menu_node(&row, Role::MenuItem);
        let expected = format!("{agent} · {label}");
        assert_eq!(node.label(), Some(expected.as_str()));
    }
}

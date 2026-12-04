//! 只在辅助技术已连接时构建无障碍名称和描述。作用域在预绘制期按真实行顺序入栈和出栈。

use std::cell::{Cell, RefCell};

use accesskit::{Live, Node};
use gpui::{
    IntoElement, Role, SharedString, StatefulInteractiveElement, Styled, Toggled, Window, canvas,
};

struct Label {
    name: SharedString,
    description: Option<SharedString>,
}

thread_local! {
    static ACTIVE: Cell<bool> = const { Cell::new(false) };
    static SCOPES: RefCell<Vec<Label>> = const { RefCell::new(Vec::new()) };
}

/// 在每个窗口的根视图开始绘制时同步。
pub fn sync(window: &Window) {
    ACTIVE.set(window.is_a11y_active());
    SCOPES.with_borrow_mut(Vec::clear);
}

pub fn active() -> bool {
    ACTIVE.get()
}

pub fn label_scope(name: impl Into<SharedString>) -> impl IntoElement {
    described_scope(name, None)
}

pub fn described_scope(
    name: impl Into<SharedString>,
    description: Option<SharedString>,
) -> impl IntoElement {
    let name = name.into();
    canvas(
        move |_, _, _| {
            if active() {
                SCOPES.with_borrow_mut(|scopes| scopes.push(Label { name, description }));
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_0()
}

pub fn end_label_scope() -> impl IntoElement {
    canvas(
        |_, _, _| {
            SCOPES.with_borrow_mut(|scopes| {
                scopes.pop();
            });
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_0()
}

fn scoped_name(node: &mut Node, suffix: Option<&str>) {
    SCOPES.with_borrow(|scopes| {
        if let Some(scope) = scopes.last() {
            node.set_label(suffix.map_or_else(
                || scope.name.to_string(),
                |suffix| format!("{}, {suffix}", scope.name),
            ));
            if let Some(description) = &scope.description {
                node.set_description(description.to_string());
            }
        }
    });
}

pub const fn toggled(on: bool) -> Toggled {
    if on { Toggled::True } else { Toggled::False }
}

pub trait A11yExt: StatefulInteractiveElement {
    fn a11y(self, role: Role, label: impl Into<SharedString>) -> Self {
        let element = self.role(role);
        if active() {
            element.aria_label(label)
        } else {
            element
        }
    }

    /// 一个元素只有一个节点编辑器；需要多个属性时在同一闭包中组合。
    fn a11y_node(self, edit: impl FnOnce(&mut Node) + 'static) -> Self {
        if active() {
            self.a11y_synthetic_children(move |tree| edit(tree.parent_node()))
        } else {
            self
        }
    }

    fn a11y_button(self, label: impl Into<SharedString>) -> Self {
        self.a11y(Role::Button, label)
    }

    fn a11y_toggle(self, label: impl Into<SharedString>, on: bool) -> Self {
        self.a11y_button(label).aria_toggled(toggled(on))
    }

    fn a11y_switch(self, on: bool) -> Self {
        self.role(Role::Switch)
            .aria_toggled(toggled(on))
            .a11y_node(|node| scoped_name(node, None))
    }

    fn a11y_combo(self, value: impl Into<SharedString>, expanded: bool) -> Self {
        let element = self.role(Role::ComboBox).aria_expanded(expanded);
        if active() {
            element
                .aria_value(value)
                .a11y_node(|node| scoped_name(node, None))
        } else {
            element
        }
    }

    fn a11y_live(self, role: Role, label: impl Into<SharedString>) -> Self {
        let live = if role == Role::Alert {
            Live::Assertive
        } else {
            Live::Polite
        };
        self.a11y(role, label)
            .a11y_node(move |node| node.set_live(live))
    }

    fn a11y_disabled(self, disabled: bool) -> Self {
        if disabled {
            self.a11y_node(Node::set_disabled)
        } else {
            self
        }
    }

    fn a11y_row_button(self, label: impl Into<SharedString>) -> Self {
        let label = label.into();
        self.a11y_button(label.clone())
            .a11y_node(move |node| scoped_name(node, Some(&label)))
    }
}

impl<T: StatefulInteractiveElement> A11yExt for T {}

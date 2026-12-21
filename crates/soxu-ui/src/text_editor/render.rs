//! 绘制：换行布局缓存、选区/组合区高亮、光标、右键菜单与滚动条挂载。

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, ElementInputHandler, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled,
    Window, canvas, div, fill, point, px, size,
};

use super::layout::Layout;
use super::{CARET_WIDTH_PX, TextEditorState};
use crate::popup;
use crate::text_input::byte_index_of_utf16;
use crate::theme::state;

/// 右键菜单里可直接执行的编辑动作。
#[derive(Clone, Copy)]
enum Action {
    Cut,
    Copy,
    Paste,
    SelectAll,
    Undo,
}

impl Render for TextEditorState {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = state::current(cx).palette();
        let focused = self.focus.is_focused(window);
        let empty = self.model.is_empty();
        let text = if empty {
            self.placeholder.clone()
        } else {
            SharedString::from(self.model.text().to_owned())
        };
        let row = self.row_height();
        let width = if self.width > px(0.0) {
            self.width
        } else {
            window.viewport_size().width.max(px(1.0))
        };
        // 空内容占位文案提高一档对比度（text_ghost 仅保留给禁用态）。
        let color = if empty {
            palette.text_tertiary
        } else {
            palette.text_primary
        };
        let ui_family = crate::theme::typography::current(cx).ui_family;
        let family_changed = self
            .layout
            .as_ref()
            .is_some_and(|cached| cached.family != ui_family);
        let layout = if let Some(cached) = self.layout.as_ref().filter(|cached| {
            cached.width == width
                && cached.text == text
                && cached.color == color
                && cached.family == ui_family
        }) {
            Rc::clone(cached)
        } else {
            if family_changed {
                // 字体族变化可能改变换行与总高度；复用旧滚动位置前先揭示光标。
                self.reveal_caret = true;
            }
            let layout = Rc::new(Layout::new(
                text,
                width,
                color,
                row,
                ui_family.clone(),
                window,
            ));
            self.layout = Some(layout.clone());
            layout
        };
        let height = if empty { row } else { layout.height() };
        let editor_height = height.clamp(row * self.min_rows, row * self.max_rows);
        let entity = cx.entity().clone();
        let focus = self.focus.clone();
        let selection = self.model.selection();
        let to_bytes = |range: Range<usize>| {
            byte_index_of_utf16(self.value(), range.start)
                ..byte_index_of_utf16(self.value(), range.end)
        };
        let caret = layout.position(byte_index_of_utf16(self.value(), self.model.caret()));
        let selection = to_bytes(selection);
        let marked = self.model.marked_range().map(to_bytes);
        if std::mem::take(&mut self.reveal_caret) {
            // 在 GPUI 计算内容偏移之前使用本帧的换行布局与限高。
            self.ensure_cursor_visible(caret.y, row, height, editor_height);
        }
        let text_bounds = self.text_bounds.clone();
        let menu = self.menu;
        let menu_palette = palette;

        let mut root = div()
            .id("soxu-text-editor")
            .relative()
            .w_full()
            .h(editor_height)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .track_focus(&self.focus)
            .tab_stop(true)
            .key_context("Input")
            .role(gpui::Role::MultilineTextInput)
            .aria_label(crate::labels::current(cx).editor_aria_label.clone())
            .cursor_text()
            .font_family(ui_family)
            .text_size(px(crate::theme::tokens::typography::TEXT_BODY_PX))
            .line_height(row)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    this.menu = None;
                    this.focus.focus(window, cx);
                    if !this.model.has_marked() {
                        let target = this.index_at(event.position);
                        let anchor = if event.modifiers.shift {
                            this.model.anchor()
                        } else {
                            target
                        };
                        this.drag_anchor = Some(anchor);
                        this.select_to(target, Some(anchor));
                    }
                    this.caret_changed(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &gpui::MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    this.menu = Some(event.position);
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left)
                    && let Some(anchor) = this.drag_anchor
                {
                    this.select_to(this.index_at(event.position), Some(anchor));
                    this.caret_changed(cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag_anchor = None),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.drag_anchor = None),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_key(event, window, cx);
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        text_bounds.set(Some(bounds));
                        if focused {
                            layout.paint_range(
                                bounds.origin,
                                selection,
                                false,
                                palette.interaction_selection,
                                window,
                            );
                        }
                        layout.paint(bounds.origin, window, cx);
                        if let Some(marked) = marked {
                            layout.paint_range(
                                bounds.origin,
                                marked,
                                true,
                                palette.semantic_accent,
                                window,
                            );
                        }
                        if focused {
                            window.paint_quad(fill(
                                Bounds::new(
                                    bounds.origin + caret + point(px(0.0), px(2.0)),
                                    size(px(CARET_WIDTH_PX), row - px(4.0)),
                                ),
                                palette.text_primary,
                            ));
                            window.handle_input(
                                &focus,
                                ElementInputHandler::new(bounds, entity),
                                cx,
                            );
                        }
                    },
                )
                .w_full()
                .h(height)
                .flex_shrink_0(),
            );

        root = crate::scrollbar::chain_vertical(root, &self.scroll);
        if let Some(position) = menu {
            let labels = crate::labels::current(cx);
            let items = [
                (labels.cut.clone(), Action::Cut),
                (labels.copy.clone(), Action::Copy),
                (labels.paste.clone(), Action::Paste),
                (labels.select_all.clone(), Action::SelectAll),
                (labels.undo.clone(), Action::Undo),
            ];
            let panel = div()
                .flex()
                .flex_col()
                .bg(menu_palette.surface_floating)
                .border_1()
                .border_color(menu_palette.border_strong)
                .rounded(px(8.0))
                .py(px(4.0))
                .children(items.into_iter().map(|(label, action)| {
                    div()
                        .id(SharedString::from(format!("editor-menu-{label}")))
                        .px(px(12.0))
                        .py(px(4.0))
                        .text_size(px(12.0))
                        .cursor_pointer()
                        .hover(|style| style.bg(menu_palette.interaction_hover))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.menu = None;
                            this.run(action, cx);
                            let _ = window;
                            cx.notify();
                        }))
                        .child(label)
                }));
            let dismiss = cx.weak_entity();
            root = root.child(popup::floating(
                position,
                popup::dismissible("editor-context-menu", panel, move |_, cx| {
                    let _ = dismiss.update(cx, |this, cx| {
                        this.menu = None;
                        cx.notify();
                    });
                }),
            ));
        }

        let weak = cx.weak_entity();
        div()
            .relative()
            .w_full()
            .min_w_0()
            .child(root)
            .child(crate::measure::PrepaintMeasure::new(
                move |bounds: Bounds<Pixels>, window: &mut Window, _cx: &mut App| {
                    let measured = bounds.size.width;
                    if measured > px(0.0) && measured != width {
                        window.on_next_frame(move |_, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.width = measured;
                                this.caret_changed(cx);
                            });
                        });
                    }
                },
            ))
            .child(crate::scrollbar::vertical(&self.scroll, &self.bar))
    }
}

impl TextEditorState {
    fn run(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Cut => self.cut(cx),
            Action::Copy => {
                self.copy(cx);
            }
            Action::Paste => self.paste(cx),
            Action::SelectAll => {
                self.model.select_all();
                self.caret_changed(cx);
            }
            Action::Undo => {
                if self.model.undo() {
                    self.edited(cx);
                }
            }
        }
    }
}

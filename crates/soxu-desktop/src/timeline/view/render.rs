//! 帧装配：虚拟窗口、导航轨、悬停预览与选区引用浮层。

use gpui::prelude::*;
use gpui::{IntoElement, MouseButton, Window, div, point, px};
use soxu_ui::assets::Icon;
use soxu_ui::measure::PrepaintMeasure;
use soxu_ui::popup;
use soxu_ui::{TypographyExt, scrollbar};

use crate::layout::WorkbenchGeometry;
use crate::theme::gpui_colors::Palette;
use crate::theme::tokens::{radius, spacing};
use crate::timeline::model::TURN_GAP_PX;
use crate::timeline::text;
use crate::timeline::{rail, window};

use super::quote_popover::{QUOTE_POPOVER_HEIGHT_PX, QUOTE_POPOVER_WIDTH_PX};
use super::scroll::TimelineScroll;
use super::widgets::{activate, tab_focus, tick_color, timeline_surface};
use super::{TimelineView, VIEWPORT_HEIGHT_EPSILON_PX, fallback_viewport_height, hover};

impl TimelineView {
    /// 单帧渲染入口。
    pub(super) fn render_frame(
        &mut self,
        window: &mut Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl IntoElement {
        #[cfg(test)]
        {
            soxu_ui::redraw::drawing(cx.entity_id());
            super::ASSISTANT_LAYOUTS.with_borrow_mut(std::collections::BTreeMap::clear);
        }
        let palette = crate::theme::theme_state::current(cx).palette();
        let size = window.viewport_size();
        let canvas_width = self.measured_viewport_width.unwrap_or_else(|| {
            WorkbenchGeometry::for_logical_size(size.width.as_f32(), size.height.as_f32())
                .canvas_width
        });
        let available = self
            .measured_viewport_height
            .unwrap_or_else(|| fallback_viewport_height(size.height.as_f32()));
        self.sync_viewport_height(available);
        if let Some(offset) = self.scroll_request.take() {
            self.scroll_by(offset.as_f32() - self.scroll_offset);
        }
        let rail_layout = rail::layout(self.snapshot.turns().len(), available);
        // 导航轨是右侧绝对浮层，不再作为独立 flex 列扣除中栏宽度；阅读列与输入舱
        // `content_width` 同源（同为 `canvas_width - 2 * gutter` 钳制到 760px）。
        let gutter = spacing::SPACE_4_PX;
        let measure = (canvas_width - 2.0 * gutter)
            .clamp(0.0, crate::tokens::layout::TRANSCRIPT_MAX_WIDTH_PX);

        let at_bottom =
            window::is_at_bottom(self.scroll_offset, self.metrics.total_height(), available);
        self.scroll_offset =
            window::clamped_offset(self.scroll_offset, self.metrics.total_height(), available);
        self.active_turn = rail::active_turn_index(&self.turn_tops, self.scroll_offset, at_bottom);
        // `gpui::list` 与像素偏移模型双向镜像：先对齐行数，再推/收养滚动。
        self.sync_row_count();
        self.sync_list_state();

        // 空态：与 M4 壳层保持一致的中栏引导页。
        if self.snapshot.rows().is_empty() {
            return div()
                .flex()
                .flex_row()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .items_center()
                .justify_center()
                .bg(timeline_surface(&palette))
                .child(
                    div()
                        .text_title_app(&palette, cx)
                        .text_color(palette.text_secondary)
                        .child(text::CANVAS_EMPTY),
                );
        }

        let column = self.conversation_list(measure, gutter, cx);
        let rail_ticks = self.rail_ticks(&palette, &rail_layout, cx);
        let hover_preview =
            self.hover_preview_element(&palette, &rail_layout, canvas_width, available);
        let quote_popover = self.quote_popover_element(&palette, canvas_width, available, cx);
        let context_menu = super::message_header::context_menu_overlay(self, &palette, cx);

        let weak_view = cx.weak_entity();
        let view_id = cx.entity_id();
        let scroll_surface = TimelineScroll {
            viewport: px(available),
            maximum: px((self.metrics.total_height() - available).max(0.0)),
            offset: px(self.scroll_offset),
            requested: self.scroll_request.clone(),
        };

        let rail_visible = rail_layout.visible;
        let scrollbar_right = if rail_visible {
            px(rail::RAIL_WIDTH_PX)
        } else {
            px(0.0)
        };
        div()
            .debug_selector(|| "timeline-viewport".into())
            .relative()
            .size_full()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .bg(timeline_surface(&palette))
            .capture_key_down(
                cx.listener(|this, event: &gpui::KeyDownEvent, _window, cx| {
                    if this.handle_context_menu_key(event, cx) {
                        cx.stop_propagation();
                    }
                }),
            )
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .overflow_hidden()
                    .child(column)
                    .child(
                        div()
                            .debug_selector(|| "timeline-scrollbar".into())
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .right(scrollbar_right)
                            .child(scrollbar::vertical(&scroll_surface, &self.scrollbar)),
                    ),
            )
            .when(rail_visible, |root| {
                root.child(
                    div()
                        .id("timeline-rail-hit")
                        .debug_selector(|| "timeline-rail".into())
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .w(px(rail::RAIL_WIDTH_PX))
                        .child(rail_ticks),
                )
            })
            .children(hover_preview)
            .children(quote_popover)
            .children(context_menu)
            .child(PrepaintMeasure::new(
                move |bounds: gpui::Bounds<gpui::Pixels>,
                      window: &mut Window,
                      cx: &mut gpui::App| {
                    let height = bounds.size.height.as_f32();
                    let width = bounds.size.width.as_f32();
                    if height <= VIEWPORT_HEIGHT_EPSILON_PX || width <= f32::EPSILON {
                        return;
                    }
                    let changed = weak_view
                        .update(cx, |this, _| {
                            let height_changed =
                                this.measured_viewport_height.is_none_or(|previous| {
                                    (previous - height).abs() > VIEWPORT_HEIGHT_EPSILON_PX
                                });
                            let width_changed = this
                                .measured_viewport_width
                                .is_none_or(|previous| (previous - width).abs() > f32::EPSILON);
                            this.measured_viewport_height = Some(height);
                            this.measured_viewport_width = Some(width);
                            height_changed || width_changed
                        })
                        .unwrap_or(false);
                    if changed {
                        window.on_next_frame(move |_, cx| cx.notify(view_id));
                    }
                },
            ))
    }

    /// 对话列：`gpui::list` 虚拟化渲染（逐项真实测量 + 上下 overdraw）。
    ///
    /// 像素偏移镜像保存在 [`super::TimelineView::scroll_offset`]，由
    /// [`super::list_sync`] 与 `ListState` 双向同步；行高度量仍由快照估算驱动，
    /// 用于导航轨、贴底与单测的确定性像素语义。
    fn conversation_list(
        &mut self,
        measure: f32,
        gutter: f32,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::Div {
        let rows = self.snapshot.rows_rc();
        let total = rows.len();
        let weak = cx.weak_entity();
        let element = gpui::list(self.list_state.clone(), move |index, window, cx| {
            let Some(row) = rows.get(index).cloned() else {
                return div().into_any_element();
            };
            let mut item = div()
                .debug_selector(move || format!("timeline-row:{index}"))
                .w_full()
                .min_w_0();
            if let Ok(rendered) = weak.update(cx, |this, cx| {
                let palette = crate::theme::theme_state::current(cx).palette();
                this.row_element(window, &palette, &row, measure, cx)
            }) {
                item = item.child(rendered);
            }
            if index == 0 {
                // 首行顶部呼吸留白，避免紧贴 TabStrip。
                item = item.pt(px(spacing::SPACE_4_PX));
            }
            if index + 1 < total {
                item = item.pb(px(TURN_GAP_PX));
            } else {
                // 末行底部呼吸留白，避免紧贴输入舱。
                item = item.pb(px(spacing::SPACE_6_PX));
            }
            // 阅读列窄框：`timeline-content` 必须与行同左缘、宽度 = 阅读测量宽。
            div()
                .flex()
                .flex_row()
                .justify_center()
                .px(px(gutter))
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .debug_selector(|| "timeline-content".into())
                        .flex()
                        .flex_col()
                        .w_full()
                        .min_w_0()
                        .max_w(px(measure))
                        .child(item),
                )
                .into_any_element()
        })
        .flex_1()
        .min_h_0()
        .w_full()
        .min_w_0();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .min_w_0()
            .child(element)
    }

    /// 轮次导航轨刻度。
    fn rail_ticks(
        &mut self,
        palette: &Palette,
        rail_layout: &rail::RailLayout,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::Div {
        let mut rail_ticks = div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .h(px(rail_layout.height));
        let turn_flags = self
            .snapshot
            .turns()
            .iter()
            .map(rail::TurnFlags::of)
            .collect::<Vec<_>>();
        for (index, flags) in turn_flags.into_iter().enumerate() {
            let (tone, tick_width) =
                rail::tick_style(index, self.active_turn, self.hovered_turn, flags);
            let color = tick_color(palette, tone);
            let focus = self.focus_for(&format!("rail-tick:{index}"), cx);
            let tracked_focus = tab_focus(&focus, 1000 + index as isize, true);
            let focus_ring = palette.border_focus_ring;
            let tick = div()
                .id(("timeline-rail-tick", index))
                .track_focus(&tracked_focus)
                .focus_visible(move |style| style.bg(focus_ring))
                .cursor_pointer()
                .role(gpui::Role::Button)
                .aria_label(text::rail_turn_label(index))
                .w(px(tick_width))
                .h(px(rail_layout.tick_height))
                .rounded(px(1.5))
                .bg(color);
            let tick = activate(tick, cx, move |this, _window, cx| {
                this.on_rail_tick_clicked(index, cx);
            });
            let slot = div()
                .id(("timeline-rail-slot", index))
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .w_full()
                .h(px(rail_layout.slot))
                .on_hover(cx.listener(move |this, hovering: &bool, _window, cx| {
                    if *hovering {
                        this.hovered_turn = Some(index);
                    } else if this.hovered_turn == Some(index) {
                        this.hovered_turn = None;
                    }
                    cx.notify();
                }))
                .child(tick);
            rail_ticks = rail_ticks.child(slot);
        }
        rail_ticks
    }

    /// 悬停预览浮窗（`240px` 宽，贴在导航轨左侧）。
    fn hover_preview_element(
        &mut self,
        palette: &Palette,
        rail_layout: &rail::RailLayout,
        canvas_width: f32,
        available: f32,
    ) -> Option<gpui::AnyElement> {
        let index = self.hovered_turn?;
        let turn = self.snapshot.turns().get(index)?.clone();
        let geometry = hover::hover_preview_geometry(index, rail_layout, canvas_width, available)?;
        Some(
            div()
                .absolute()
                .left(px(geometry.left))
                .top(px(geometry.top))
                .w(px(geometry.width))
                .h(px(geometry.height))
                .overflow_hidden()
                .rounded(px(radius::RADIUS_MD_PX))
                .border_1()
                .border_color(palette.border_strong)
                .bg(palette.surface_floating)
                .px(px(spacing::SPACE_3_PX))
                .py(px(spacing::SPACE_2_PX))
                .flex()
                .flex_col()
                .gap(px(spacing::SPACE_1_5_PX))
                .child(
                    div()
                        .text_size(px(crate::tokens::typography::TEXT_CAPTION_PX))
                        .text_color(palette.text_tertiary)
                        .child(text::rail_turn_label(index)),
                )
                .child(
                    div()
                        .min_h_0()
                        .overflow_hidden()
                        .text_size(px(13.0))
                        .line_height(px(19.0))
                        .text_color(palette.text_primary)
                        .child(turn.prompt_preview.clone()),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(spacing::SPACE_1_PX))
                        .text_size(px(10.5))
                        .text_color(palette.text_tertiary)
                        .when(turn.needs_input, |meta| {
                            meta.child(text::RAIL_NEEDS_INPUT)
                                .text_color(palette.semantic_warning)
                        })
                        .when_some(turn.checkpoint, |meta, ordinal| {
                            meta.child(text::checkpoint_short(ordinal))
                        }),
                )
                .into_any_element(),
        )
    }

    /// 选区引用浮层：`deferred` + `anchored` + `.occlude()` + 点外关闭。
    fn quote_popover_element(
        &mut self,
        palette: &Palette,
        canvas_width: f32,
        available: f32,
        cx: &mut gpui::Context<Self>,
    ) -> Option<gpui::AnyElement> {
        if !self.quote.is_open() {
            return None;
        }
        let anchor = self.quote.anchor().unwrap_or((
            canvas_width / 2.0,
            (available - crate::timeline::model::RAIL_HOVER_PREVIEW_HEIGHT_PX).max(0.0),
        ));
        let (left, top) = super::quote_popover::place(
            anchor,
            (QUOTE_POPOVER_WIDTH_PX, QUOTE_POPOVER_HEIGHT_PX, 0.0, 0.0),
            canvas_width,
            available,
        );
        let text = self.quote.text().unwrap_or_default().to_owned();
        if text.is_empty() {
            return None;
        }
        let quote_text = text.clone();
        let copy_text = text.clone();
        let preview_text = text;
        let ring = palette.border_strong;

        let panel = div()
            .id("timeline-quote-popover")
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.clear_quote(cx);
            }))
            .flex()
            .items_center()
            .gap(px(spacing::SPACE_2_PX))
            .h(px(QUOTE_POPOVER_HEIGHT_PX))
            .px(px(spacing::SPACE_2_PX))
            .rounded(px(radius::RADIUS_SM_PX))
            .border_1()
            .border_color(ring)
            .bg(palette.surface_floating)
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(Icon::MessageSquare.render(12.0, palette.semantic_accent)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(palette.text_secondary)
                    .child(preview_text),
            )
            .child({
                let focus = self.focus_for("quote-reply", cx);
                let button = super::widgets::card_button(
                    "quote-action-reply",
                    text::QUOTE_ACTION,
                    true,
                    true,
                    false,
                    0,
                    &focus,
                    palette,
                );
                activate(button, cx, move |this, _, cx| {
                    cx.emit(super::TimelineEvent::QuoteSelection {
                        text: quote_text.clone(),
                    });
                    // 引用已写入输入舱：立即收起浮层，避免遮挡阅读列。
                    this.clear_quote(cx);
                    cx.stop_propagation();
                })
            })
            .child({
                let focus = self.focus_for("quote-copy", cx);
                let button = super::widgets::card_button(
                    "quote-action-copy",
                    text::QUOTE_COPY,
                    true,
                    false,
                    false,
                    1,
                    &focus,
                    palette,
                );
                // 复用 `CopySelection` 通道：壳层 Toast 文案为「选区已复制」，
                // 与「引用到输入舱」提示彻底分离。
                activate(button, cx, move |_, _, cx| {
                    cx.emit(super::TimelineEvent::CopySelection {
                        text: copy_text.clone(),
                    });
                    cx.stop_propagation();
                })
            });

        Some(popup::floating(point(px(left), px(top)), panel).into_any_element())
    }
}

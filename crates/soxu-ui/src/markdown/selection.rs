//! 可选中文本的换行布局与选区模型：绘制、命中测试与复制共用同一份布局。

use std::ops::Range;

use gpui::{
    App, Bounds, FocusHandle, Hsla, Pixels, Point, SharedString, TextAlign, TextRun, Window,
    WrappedLine, fill, point, px, size,
};

/// 一次排版结果：按可用宽度换行后的行走线集合。
///
/// 除文本与宽度，本结构同时**冻结**整形时使用的 `font_size`、`row` 与全部
/// [`TextRun`]：主题切换只改变 `runs` 颜色而不改变文本与宽度，若不复核样式，
/// 旧排版会带着深色主题的近白字被无限复用。
pub struct TextLayout {
    text: SharedString,
    width: Pixels,
    font_size: Pixels,
    row: Pixels,
    runs: Vec<TextRun>,
    lines: Vec<WrappedLine>,
}

impl TextLayout {
    /// 按给定宽度与行高整形文本；`runs` 决定每段的字体与颜色。
    pub fn new(
        text: SharedString,
        runs: &[TextRun],
        font_size: Pixels,
        width: Pixels,
        row: Pixels,
        window: &Window,
    ) -> Self {
        let lines = window
            .text_system()
            .shape_text(text.clone(), font_size, runs, Some(width), None)
            .map(|lines| lines.into_vec())
            .unwrap_or_default();
        #[cfg(any(test, feature = "test-support"))]
        shape_probe::record(text.len(), runs.first().map(|run| run.color));
        Self {
            text,
            width,
            font_size,
            row,
            runs: runs.to_vec(),
            lines,
        }
    }

    /// 同一份文本与宽度是否可直接复用。
    ///
    /// **仅看文本与宽度不足以判定可复用**：需要样式敏感判断时必顶用
    /// [`TextLayout::matches_styled`]，否则主题切换后颜色不会刷新。
    pub fn matches(&self, text: &str, width: Pixels) -> bool {
        self.text == text && self.width == width
    }

    /// 同一份文本、宽度与**全部排版样式**是否可直接复用。
    ///
    /// 逐字段比对 `font_size`、`row` 与每段 `TextRun` 的字节长度、字体、
    /// 前景色、背景色、下划线与删除线；任何一项不等都必须重新整形。
    pub fn matches_styled(
        &self,
        text: &str,
        runs: &[TextRun],
        font_size: Pixels,
        width: Pixels,
        row: Pixels,
    ) -> bool {
        self.matches(text, width)
            && self.font_size == font_size
            && self.row == row
            && runs_equal(&self.runs, runs)
    }

    /// 首段文本样式的前景色（实窗回归测试断言主题切换已生效）。
    #[cfg(any(test, feature = "test-support"))]
    pub fn first_run_color(&self) -> Option<Hsla> {
        self.runs.first().map(|run| run.color)
    }

    /// 文本原始字节长度。
    pub fn len(&self) -> usize {
        self.text.len()
    }

    /// 文本是否为空。
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// 排版总高度（至少一行）。
    pub fn height(&self) -> Pixels {
        self.lines
            .iter()
            .map(|line| line.size(self.row).height)
            .sum::<Pixels>()
            .max(self.row)
    }

    /// 字节下标 → 相对布局原点的坐标。
    pub fn position(&self, mut index: usize) -> Point<Pixels> {
        let mut y = px(0.0);
        for line in &self.lines {
            if index <= line.len() {
                let local = line.position_for_index(index, self.row).unwrap_or_default();
                return point(local.x, y + local.y);
            }
            index = index.saturating_sub(line.len() + 1);
            y += line.size(self.row).height;
        }
        point(px(0.0), (y - self.row).max(px(0.0)))
    }

    /// 相对布局原点的坐标 → 最近的字节下标。
    pub fn index(&self, position: Point<Pixels>) -> usize {
        let mut y = position.y.max(px(0.0));
        let mut start = 0;
        for line in &self.lines {
            let height = line.size(self.row).height;
            if y < height {
                let x = position.x.max(px(0.0));
                let index = line
                    .closest_index_for_position(point(x, y), self.row)
                    .unwrap_or_else(|index| index);
                return (start + index).min(self.text.len());
            }
            y -= height;
            start += line.len() + 1;
        }
        self.text.len()
    }

    /// 绘制整段文本。
    pub fn paint(&self, origin: Point<Pixels>, window: &mut Window, cx: &mut App) {
        let mut y = origin.y;
        let clip = window.content_mask().bounds;
        for line in &self.lines {
            let height = line.size(self.row).height;
            if y < clip.bottom() && y + height > clip.top() {
                let _ = line.paint(
                    point(origin.x, y),
                    self.row,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            y += height;
            if y >= clip.bottom() {
                break;
            }
        }
    }

    /// 绘制选区底色。
    pub fn paint_range(
        &self,
        origin: Point<Pixels>,
        range: Range<usize>,
        color: Hsla,
        window: &mut Window,
    ) {
        if range.is_empty() {
            return;
        }
        let start = self.position(range.start);
        let end = self.position(range.end);
        let clip = window.content_mask().bounds;
        let first = start.y.max((clip.top() - origin.y - self.row).max(px(0.0)));
        let first = self.row * (first / self.row).floor();
        let last = end.y.min(clip.bottom() - origin.y);
        let mut y = first;
        while y <= last {
            let left = if y == start.y { start.x } else { px(0.0) };
            let right = if y == end.y { end.x } else { self.width };
            if right > left {
                window.paint_quad(fill(
                    Bounds::new(
                        point(origin.x + left, origin.y + y),
                        size(right - left, self.row),
                    ),
                    color,
                ));
            }
            y += self.row;
        }
    }
}

/// 逐段比对两份 `TextRun` 的视觉字段；字段集合取自 `gpui-pre-0.3.14` 的
/// `TextRun` 定义（`len/font/color/background_color/underline/strikethrough`）。
fn runs_equal(left: &[TextRun], right: &[TextRun]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(current, next)| {
            current.len == next.len
                && current.font == next.font
                && current.color == next.color
                && current.background_color == next.background_color
                && current.underline == next.underline
                && current.strikethrough == next.strikethrough
        })
}

/// 实窗回归测试专用探针：记录最近一次整形的文本长度与首段颜色。
///
/// 只在 `test` / `test-support` 下编译，生产路径与发布构建零开销。
/// 读取端由 `soxu-desktop` 与 `soxu-ui` 的实窗测试使用；单独构建带
/// `test-support` 特性但无测试的库时不存在调用方，因此显式允许未使用。
#[cfg(any(test, feature = "test-support"))]
#[allow(dead_code)]
pub mod shape_probe {
    use std::cell::{Cell, RefCell};

    use gpui::Hsla;

    thread_local! {
        static LAST_SHAPED: RefCell<Option<(usize, Option<Hsla>)>> = const { RefCell::new(None) };
        static SHAPED_COUNT: Cell<usize> = const { Cell::new(0) };
    }

    /// 清空记录（每次断言前调用）。
    pub fn reset() {
        LAST_SHAPED.with_borrow_mut(|slot| *slot = None);
        SHAPED_COUNT.with(|count| count.set(0));
    }

    /// 最近一次整形的 `(文本字节长度, 首段前景色)`。
    pub fn last_shaped() -> Option<(usize, Option<Hsla>)> {
        LAST_SHAPED.with_borrow(|slot| *slot)
    }

    /// 自上次 [`reset`] 以来发生的整形次数。
    pub fn shaped_count() -> usize {
        SHAPED_COUNT.with(Cell::get)
    }

    pub(super) fn record(len: usize, color: Option<Hsla>) {
        LAST_SHAPED.with_borrow_mut(|slot| *slot = Some((len, color)));
        SHAPED_COUNT.with(|count| count.set(count.get() + 1));
    }
}

/// 选区模型：`anchor` 固定、`head` 随指针移动，支持双向前后拖选。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextSelection {
    anchor: usize,
    head: usize,
}

impl TextSelection {
    /// 以同一位置创建空选区。
    pub fn collapsed(index: usize) -> Self {
        Self {
            anchor: index,
            head: index,
        }
    }

    /// 起始位置。
    pub fn anchor(&self) -> usize {
        self.anchor
    }

    /// 当前拖动端。
    pub fn head(&self) -> usize {
        self.head
    }

    /// 是否没有选中任何字符。
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// 归一化后的字节区间（允许反向拖选）。
    pub fn range(&self) -> Range<usize> {
        if self.anchor <= self.head {
            self.anchor..self.head
        } else {
            self.head..self.anchor
        }
    }

    /// 固定起点并移动拖动端；下标自动钳制到文本长度内。
    pub fn drag_to(&mut self, head: usize, len: usize) {
        self.head = head.min(len);
        self.anchor = self.anchor.min(len);
    }

    /// 重新开始一次拖选。
    pub fn begin(&mut self, index: usize, len: usize) {
        let index = index.min(len);
        self.anchor = index;
        self.head = index;
    }

    /// 全选。
    pub fn select_all(&mut self, len: usize) {
        self.anchor = 0;
        self.head = len;
    }

    /// 清空选区（折叠到末尾）。
    pub fn clear(&mut self) {
        self.anchor = self.head;
    }

    /// 安全截取选中文本：跨中文与 Emoji 时按字符边界回退，绝不产生非法切片。
    pub fn text(&self, source: &str) -> String {
        let range = self.range();
        if range.is_empty() {
            return String::new();
        }
        let start = floor_boundary(source, range.start);
        let end = floor_boundary(source, range.end);
        source.get(start..end).unwrap_or_default().to_string()
    }
}

/// 回退到不超过 `index` 的最近字符边界。
pub fn floor_boundary(source: &str, index: usize) -> usize {
    if index >= source.len() {
        return source.len();
    }
    let mut index = index;
    while index > 0 && !source.is_char_boundary(index) {
        index -= 1;
    }
    index
}

/// 可选中文本的跨帧状态：焦点、宽度、测量原点、选区与布局缓存。
pub struct SelectableState {
    focus: FocusHandle,
    width: Pixels,
    origin: Option<Point<Pixels>>,
    selection: TextSelection,
    dragging: bool,
    layout: Option<std::rc::Rc<TextLayout>>,
}

impl SelectableState {
    /// 创建空选区状态。
    pub fn new(cx: &mut gpui::Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            width: px(0.0),
            origin: None,
            selection: TextSelection::default(),
            dragging: false,
            layout: None,
        }
    }

    /// 焦点句柄。
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// 当前选区。
    pub fn selection(&self) -> TextSelection {
        self.selection
    }

    /// 可变选区（全选等宿主直接操作）。
    pub fn selection_mut(&mut self) -> &mut TextSelection {
        &mut self.selection
    }

    /// 当前可用宽度。
    pub fn width(&self) -> Pixels {
        self.width
    }

    /// 当前排版缓存。
    pub fn layout_ref(&self) -> Option<std::rc::Rc<TextLayout>> {
        self.layout.clone()
    }

    /// 写入新的排版缓存。
    pub fn set_layout(&mut self, layout: std::rc::Rc<TextLayout>) {
        self.layout = Some(layout);
    }

    /// 记录最近一次布局原点（鼠标命中测试基准）。
    pub fn set_origin(&mut self, origin: Point<Pixels>) {
        self.origin = Some(origin);
    }

    /// 记录可用宽度；宽度变化会触发重新排版。
    pub fn set_width(&mut self, width: Pixels) {
        if self.width != width && width > px(0.0) {
            self.width = width;
        }
    }

    /// 开始拖选。
    pub fn begin_drag(&mut self, index: usize, len: usize) {
        self.selection.begin(index, len);
        self.dragging = true;
    }

    /// 拖动到新位置。
    pub fn drag_to(&mut self, index: usize, len: usize) {
        if self.dragging {
            self.selection.drag_to(index, len);
        }
    }

    /// 结束拖动。
    pub fn end_drag(&mut self) {
        self.dragging = false;
    }

    /// 命中测试：把窗口坐标换算成字节下标。
    pub fn index_at(&self, position: Point<Pixels>) -> usize {
        match (self.origin, self.layout.as_ref()) {
            (Some(origin), Some(layout)) => layout.index(position - origin),
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_text_is_utf8_safe_for_chinese_and_emoji() {
        let source = "前😀后";
        let mut selection = TextSelection::collapsed(0);
        selection.begin(0, source.len());
        selection.drag_to(source.len(), source.len());
        assert_eq!(selection.text(source), source);
        selection.drag_to(4, source.len());
        assert_eq!(
            selection.text(source),
            "前",
            "落在代理对中间必须回退到字符边界"
        );
        selection.begin(7, source.len());
        selection.drag_to(10, source.len());
        assert_eq!(selection.text(source), "后");
    }

    #[test]
    fn reverse_drag_normalizes_the_range() {
        let mut selection = TextSelection::collapsed(8);
        selection.begin(8, 20);
        selection.drag_to(3, 20);
        assert_eq!(selection.range(), 3..8);
        assert!(selection.head() < selection.anchor());
    }

    #[test]
    fn select_all_and_clear_are_clamped_to_the_source_length() {
        let mut selection = TextSelection::collapsed(0);
        selection.drag_to(99, 10);
        selection.select_all(10);
        assert_eq!(selection.range(), 0..10);
        selection.clear();
        assert!(selection.is_empty());
        assert_eq!(selection.text("0123456789"), "");
    }

    /// 主题切换只改 `runs[0].color`、文本与宽度不变：缓存也必须判定失效。
    #[gpui::test]
    fn matches_styled_invalidates_on_color_font_size_row_and_width(cx: &mut gpui::TestAppContext) {
        let visual = cx.add_empty_window();
        let dark = crate::theme::Palette::dark();
        let light = crate::theme::Palette::light();
        assert_ne!(
            dark.text_primary, light.text_primary,
            "两套色板前景色必须不同"
        );

        let text: SharedString = "深浅主题正文".into();
        let dark_runs = vec![crate::markdown::inline::text_run(
            text.as_ref(),
            crate::markdown::inline::RunStyle::body(&dark),
        )];
        let light_runs = vec![crate::markdown::inline::text_run(
            text.as_ref(),
            crate::markdown::inline::RunStyle::body(&light),
        )];
        let layout = visual.update(|window, _| {
            TextLayout::new(
                text.clone(),
                &dark_runs,
                px(14.0),
                px(240.0),
                px(20.0),
                window,
            )
        });

        assert!(
            layout.matches_styled(text.as_ref(), &dark_runs, px(14.0), px(240.0), px(20.0)),
            "完全相同时必须命中缓存"
        );
        assert!(
            layout.matches(text.as_ref(), px(240.0)),
            "旧接口必须保持向后兼容"
        );
        assert!(
            !layout.matches_styled(text.as_ref(), &light_runs, px(14.0), px(240.0), px(20.0)),
            "仅切换主题颜色也必须判定失效，否则浅色主题会继续画深色白字"
        );
        assert!(
            !layout.matches_styled(text.as_ref(), &dark_runs, px(15.0), px(240.0), px(20.0)),
            "字号变化必须失效"
        );
        assert!(
            !layout.matches_styled(text.as_ref(), &dark_runs, px(14.0), px(240.0), px(22.0)),
            "行高变化必须失效"
        );
        assert!(
            !layout.matches_styled(text.as_ref(), &dark_runs, px(14.0), px(241.0), px(20.0)),
            "宽度变化必须失效"
        );
        assert!(
            !layout.matches_styled("另一段文本", &dark_runs, px(14.0), px(240.0), px(20.0)),
            "文本变化必须失效"
        );
    }
}

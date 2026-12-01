//! 顶栏窗口控制簇（Issue #316 D1–D4）。
//!
//! 职责边界：
//! - **只画 OS 窗口 chrome 的三键**（最小化 / 最大化·还原 / 关闭），几何与配色
//!   严格来自 `design-system/soxu/MASTER.md` §6.1 与 `tokens.json -> sizing.windowControl*`；
//! - **动作分流**：Windows 由系统 caption 命中（`WM_NCHITTEST` 返回 `HTMINBUTTON` /
//!   `HTMAXBUTTON` / `HTCLOSE`）后原生执行，本模块**不得**再绑点击处理器，
//!   否则最大化会被「系统切换 + 应用切换」双触发抵消；Linux CSD 才由本模块调用
//!   `minimize_window` / `zoom_window` / `remove_window`；
//! - **平台门控**：macOS 用系统红绿灯（保留 `layout.macosTrafficLightsInset`），不绘制自有簇；
//!   Linux Server 装饰用系统键，仅 Client 装饰（GNOME Wayland）绘制自有簇；
//! - **零过渡**：hover / pressed 即时切换（0ms），不引入定时器、轮询或常驻重绘。

use std::time::Duration;

use gpui::{
    AnyView, App, Bounds, ClickEvent, Context, CursorStyle, Decorations, Div, FocusHandle, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, LineCap, LineJoin, MouseButton, MouseDownEvent,
    MouseUpEvent, Path, PathBuilder, PathStyle, Pixels, Render, SharedString, Stateful,
    StatefulInteractiveElement, StrokeOptions, Styled, Subscription, Window, WindowControlArea,
    canvas, div, hsla, point, prelude::*, px, white,
};

use crate::layout::chrome;
use crate::theme::gpui_colors::Palette;
use crate::theme::theme_state;
use crate::tokens::color::{dark, light};
use crate::tokens::{radius, sizing, spacing, typography};

/// 图标线性描边宽度（D1「1.75px 描边」，与 Lucide 线性风格一致）。
pub const GLYPH_STROKE_PX: f32 = 1.75;

/// tooltip 出现前的停留时长：与系统 caption 的短延迟一致，悬停即时反馈。
pub const TOOLTIP_DELAY: Duration = Duration::from_millis(400);

/// 当前进程的目标平台（用于窗口 chrome 门控；纯值类型便于单测）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromePlatform {
    /// Windows：自绘三键 + 系统 caption 命中（含 Win11 snap layouts）。
    Windows,
    /// macOS：系统红绿灯，不绘制自有簇。
    Macos,
    /// Linux / FreeBSD：按装饰归属决定（`Decorations::Client` 才自绘）。
    Unix,
}

/// 当前进程的目标平台。
pub const fn current_platform() -> ChromePlatform {
    if cfg!(target_os = "windows") {
        ChromePlatform::Windows
    } else if cfg!(target_os = "macos") {
        ChromePlatform::Macos
    } else {
        ChromePlatform::Unix
    }
}

/// 窗口 chrome 的平台行为计划（D3/D4 的唯一裁决点）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowChromePlan {
    /// 是否绘制自有窗口控制簇。
    pub draw_own_controls: bool,
    /// 三键是否进入 Tab 序列（仅 Linux CSD 为真）。
    pub keyboard_focusable: bool,
    /// 是否由平台 caption 命中执行动作（Windows 为真 → 不得再绑点击处理器）。
    pub native_caption_actions: bool,
    /// 是否由平台原生拖动（`HTCAPTION`）而非 `start_window_move()`。
    pub platform_drag: bool,
}

impl WindowChromePlan {
    /// 由平台与装饰归属推导计划。
    ///
    /// `client_side_decorations` 只在非 Windows / 非 macOS 上有意义：
    /// Linux 上 `Decorations::Client` 表示 GNOME Wayland 等 CSD 会话。
    pub const fn resolve(platform: ChromePlatform, client_side_decorations: bool) -> Self {
        match platform {
            ChromePlatform::Windows => Self {
                draw_own_controls: true,
                keyboard_focusable: false,
                native_caption_actions: true,
                platform_drag: true,
            },
            ChromePlatform::Macos => Self {
                draw_own_controls: false,
                keyboard_focusable: false,
                native_caption_actions: true,
                platform_drag: true,
            },
            ChromePlatform::Unix => Self {
                draw_own_controls: client_side_decorations,
                keyboard_focusable: client_side_decorations,
                native_caption_actions: false,
                platform_drag: false,
            },
        }
    }
}

/// 三键中的一键。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowButton {
    /// 最小化。
    Minimize,
    /// 最大化 / 还原（图标随窗口状态切换）。
    Maximize,
    /// 关闭。
    Close,
}

impl WindowButton {
    /// 元素 ID（GPUI 的 hover / pressed 状态需要一个稳定 ID）。
    pub const fn element_id(self) -> &'static str {
        match self {
            Self::Minimize => "wc-min",
            Self::Maximize => "wc-max",
            Self::Close => "wc-close",
        }
    }

    /// 无障碍名称 / tooltip 文案。
    pub const fn label(self, maximized: bool) -> &'static str {
        match self {
            Self::Minimize => "最小化",
            Self::Maximize if maximized => "还原",
            Self::Maximize => "最大化",
            Self::Close => "关闭",
        }
    }

    /// 平台 caption 命中区域。
    pub const fn control_area(self) -> WindowControlArea {
        match self {
            Self::Minimize => WindowControlArea::Min,
            Self::Maximize => WindowControlArea::Max,
            Self::Close => WindowControlArea::Close,
        }
    }
}

/// 三键的可用性（D3：`window.window_controls()` 为假时不渲染对应键）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowButtonAvailability {
    /// 最小化键可用。
    pub minimize: bool,
    /// 最大化键可用。
    pub maximize: bool,
    /// 关闭键恒可用。
    pub close: bool,
}

impl WindowButtonAvailability {
    /// 由平台能力与窗口可缩放性推导。
    ///
    /// 最大化同时要求「平台支持」与「窗口可缩放」：Windows 后端在不可缩放时会把
    /// `HTMAXBUTTON` 退化为 `HTCAPTION`（点击变成拖动），因此直接不渲染该键。
    pub const fn resolve(
        minimize_supported: bool,
        maximize_supported: bool,
        resizable: bool,
    ) -> Self {
        Self {
            minimize: minimize_supported,
            maximize: maximize_supported && resizable,
            close: true,
        }
    }

    /// 按固定顺序（最小化 → 最大化/还原 → 关闭）返回需要渲染的键。
    pub fn visible_buttons(self) -> Vec<WindowButton> {
        let mut buttons = Vec::with_capacity(3);
        if self.minimize {
            buttons.push(WindowButton::Minimize);
        }
        if self.maximize {
            buttons.push(WindowButton::Maximize);
        }
        if self.close {
            buttons.push(WindowButton::Close);
        }
        buttons
    }

    /// 某一键是否可用。
    pub const fn is_enabled(self, button: WindowButton) -> bool {
        match button {
            WindowButton::Minimize => self.minimize,
            WindowButton::Maximize => self.maximize,
            WindowButton::Close => self.close,
        }
    }
}

/// 按钮视觉状态（D2）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVisual {
    /// 常态：透明底 + `text_secondary` 图标。
    Normal,
    /// 悬停：`interaction.hover`；关闭键用 `#C42B1C` + 白图标。
    Hover,
    /// 按下：`interaction.pressed`；关闭键用 `#B02A1B` + 白图标。
    Pressed,
    /// 禁用：`opacity 0.45`、`cursor_default`、不响应。
    Disabled,
}

/// 由启用态与指针状态推导视觉状态（按下优先于悬停，禁用优先于两者）。
pub const fn visual_for(enabled: bool, hovered: bool, pressed: bool) -> ButtonVisual {
    if !enabled {
        ButtonVisual::Disabled
    } else if pressed {
        ButtonVisual::Pressed
    } else if hovered {
        ButtonVisual::Hover
    } else {
        ButtonVisual::Normal
    }
}

/// 三键共用的指针状态（hover / pressed 的唯一真相源，可无窗口单测）。
///
/// 关键不变量（返工修复）：**键外松开必须清 `pressed`**。
/// gpui-pre-0.3.14 的 `OnMouseUp` 只在 `hitbox.is_hovered(window)` 为真时回调
/// （`elements/div.rs:215`），指针移出后松开不会触发常规 `on_mouse_up`；
/// 若不额外绑定 `on_mouse_up_out`，按钮会永久停在 `pressed` 态
/// （关闭键长期 `#B02A1B` 红底 + 白 ×）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointerState {
    /// 当前悬停的键。
    pub hovered: Option<WindowButton>,
    /// 当前按下的键。
    pub pressed: Option<WindowButton>,
}

impl PointerState {
    /// 指针进入 / 离开某一键。**不**改动 `pressed`：系统 caption 在按住拖出后仍保持按下态，
    /// 回移重入后才“再按下”，故离场不清 pressed（只在松开时清）。
    pub fn hover(&mut self, button: WindowButton, entered: bool) {
        if entered {
            self.hovered = Some(button);
        } else if self.hovered == Some(button) {
            self.hovered = None;
        }
    }

    /// 在某一键上按下。
    pub fn press(&mut self, button: WindowButton) {
        self.pressed = Some(button);
    }

    /// 松开：`outside` 为真表示指针已离开该键（由 `on_mouse_up_out` 上报）。
    /// 两种路径都清 `pressed`。
    pub fn release(&mut self, button: WindowButton, outside: bool) {
        let _ = outside;
        if self.pressed == Some(button) {
            self.pressed = None;
        }
    }

    /// 某一键当前的视觉状态。
    pub fn visual(&self, button: WindowButton, enabled: bool) -> ButtonVisual {
        visual_for(
            enabled,
            self.hovered == Some(button),
            self.pressed == Some(button),
        )
    }
}

/// 线性图标形状（D1：`minus` / `square` / `copy` / `x`，不复用字符或 Emoji）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowGlyph {
    /// 最小化：一条横线。
    Minus,
    /// 最大化：单个方框。
    Square,
    /// 还原：两枚叠方。
    Restore,
    /// 关闭：交叉两条斜线。
    Cross,
}

/// 三键对应的图标（最大化/还原随窗口状态切换）。
pub const fn glyph_for(button: WindowButton, maximized: bool) -> WindowGlyph {
    match button {
        WindowButton::Minimize => WindowGlyph::Minus,
        WindowButton::Maximize if maximized => WindowGlyph::Restore,
        WindowButton::Maximize => WindowGlyph::Square,
        WindowButton::Close => WindowGlyph::Cross,
    }
}

/// Linux CSD 双击最大化判定：按下到抬起的位移（绝对值最大轴）必须 `< 3px`。
pub fn click_is_stationary(dx: f32, dy: f32) -> bool {
    dx.abs().max(dy.abs()) < chrome::DRAG_CLICK_SLOP_PX
}

/// 标题栏窗口控制簇（三键相连，贴窗口右上角）。
pub struct WindowControls {
    pointer: PointerState,
    maximized: bool,
    focus_min: FocusHandle,
    focus_max: FocusHandle,
    focus_close: FocusHandle,
    _bounds_observer: Option<Subscription>,
}

impl WindowControls {
    /// 创建控制簇视图，并观察窗口 bounds 以同步最大化/还原图标。
    ///
    /// 只挂 `observe_window_bounds`（事件驱动），**不**引入定时器或轮询。
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let maximized = window.is_maximized();
        let bounds_observer = cx.observe_window_bounds(window, |this, window, cx| {
            let maximized = window.is_maximized();
            if this.maximized != maximized {
                this.maximized = maximized;
                cx.notify();
            }
        });
        Self {
            pointer: PointerState::default(),
            maximized,
            focus_min: cx.focus_handle(),
            focus_max: cx.focus_handle(),
            focus_close: cx.focus_handle(),
            _bounds_observer: Some(bounds_observer),
        }
    }

    /// 当前记录的最大化状态（供单测 / 调试读取）。
    pub fn maximized(&self) -> bool {
        self.maximized
    }

    fn focus_handle(&self, button: WindowButton) -> &FocusHandle {
        match button {
            WindowButton::Minimize => &self.focus_min,
            WindowButton::Maximize => &self.focus_max,
            WindowButton::Close => &self.focus_close,
        }
    }

    /// 关闭键的危险底色（`color.*.interaction.windowCloseHover` / `...Pressed`，D2）。
    fn close_color(is_dark: bool, pressed: bool) -> Hsla {
        let token = match (is_dark, pressed) {
            (true, false) => dark::INTERACTION_WINDOW_CLOSE_HOVER,
            (true, true) => dark::INTERACTION_WINDOW_CLOSE_PRESSED,
            (false, false) => light::INTERACTION_WINDOW_CLOSE_HOVER,
            (false, true) => light::INTERACTION_WINDOW_CLOSE_PRESSED,
        };
        crate::theme::gpui_colors::solid_hsla(token)
    }

    /// 构建单键（三键共用同一套状态机与命中规则）。
    fn button(
        &self,
        button: WindowButton,
        plan: WindowChromePlan,
        availability: WindowButtonAvailability,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let enabled = availability.is_enabled(button);
        let visual = self.pointer.visual(button, enabled);
        let close_danger = matches!(button, WindowButton::Close)
            && matches!(visual, ButtonVisual::Hover | ButtonVisual::Pressed);

        let background = match visual {
            ButtonVisual::Hover if close_danger => Self::close_color(palette.is_dark, false),
            ButtonVisual::Pressed if close_danger => Self::close_color(palette.is_dark, true),
            ButtonVisual::Hover => palette.interaction_hover,
            ButtonVisual::Pressed => palette.interaction_pressed,
            ButtonVisual::Normal | ButtonVisual::Disabled => hsla(0.0, 0.0, 0.0, 0.0),
        };
        // 关闭键在危险底色上用纯白图标（对比度 ≥ 4.5:1）；禁用态退为 ghost + 45% 不透明。
        let foreground = if close_danger {
            white()
        } else if enabled {
            palette.text_secondary
        } else {
            palette.text_ghost
        };
        let opacity = if matches!(visual, ButtonVisual::Disabled) {
            0.45
        } else {
            1.0
        };
        let focus_ring = palette.border_focus_ring;
        let tooltip_label: SharedString = button.label(self.maximized).into();
        let tooltip_palette = *palette;

        let mut element = div()
            .id(button.element_id())
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .w(px(sizing::WINDOW_CONTROL_WIDTH_PX))
            .h(px(sizing::WINDOW_CONTROL_HEIGHT_PX))
            .bg(background)
            .opacity(opacity)
            .window_control_area(button.control_area())
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                let mut next = this.pointer;
                next.hover(button, *hovered);
                if this.pointer != next {
                    this.pointer = next;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, _window, cx| {
                    if enabled && this.pointer.pressed != Some(button) {
                        this.pointer.press(button);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseUpEvent, _window, cx| {
                    // 键内松开：`OnMouseUp` 仅在 `hitbox.is_hovered` 为真时回调。
                    let mut next = this.pointer;
                    next.release(button, false);
                    if this.pointer != next {
                        this.pointer = next;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseUpEvent, _window, cx| {
                    // 键外松开（返工修复）：必须在此清 pressed，否则按钮永久停在 interaction_pressed。
                    let mut next = this.pointer;
                    next.release(button, true);
                    if this.pointer != next {
                        this.pointer = next;
                        cx.notify();
                    }
                }),
            )
            .child(glyph_element(glyph_for(button, self.maximized), foreground));

        // 指针形态：Windows 三键保持系统 caption 的锐头指针；Linux CSD（自绘窗口装饰）
        // 用可点击手型；禁用态统一为默认锐头（D2）。
        let pointer_cursor = if !enabled || plan.native_caption_actions {
            CursorStyle::Arrow
        } else {
            CursorStyle::PointingHand
        };
        element.style().mouse_cursor = Some(pointer_cursor);

        // 键盘可达性：仅 Linux CSD（D3）。Windows 三键不进入 Tab 序列。
        if plan.keyboard_focusable && enabled {
            element = element
                .track_focus(self.focus_handle(button))
                .tab_stop(true)
                .focus_visible(move |style| style.border_1().border_color(focus_ring))
                .on_key_down(
                    cx.listener(move |_this, event: &KeyDownEvent, window, _cx| {
                        let key = event.keystroke.key.as_str();
                        if key == "enter" || key == "space" {
                            activate(button, window);
                        }
                    }),
                );
        }

        // 动作分流：Windows 由系统 caption 命中执行，此处不绑处理器以免双触发。
        if !plan.native_caption_actions && enabled {
            element = element.on_click(cx.listener(move |_this, _event, window, _cx| {
                activate(button, window);
            }));
        }

        element
            .tooltip_show_delay(TOOLTIP_DELAY)
            .tooltip(move |_window, cx| tooltip_view(tooltip_label.clone(), tooltip_palette, cx))
    }
}

/// 执行窗口动作（Linux CSD 点击与键盘路径）。
fn activate(button: WindowButton, window: &mut Window) {
    match button {
        WindowButton::Minimize => window.minimize_window(),
        WindowButton::Maximize => window.zoom_window(),
        WindowButton::Close => window.remove_window(),
    }
}

/// 由当前窗口能力推导三键可用性。
fn availability_for(window: &Window) -> WindowButtonAvailability {
    let controls = window.window_controls();
    WindowButtonAvailability::resolve(controls.minimize, controls.maximize, window.is_resizable())
}

impl Render for WindowControls {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme_state::current(cx).palette();
        let client_side = matches!(window.window_decorations(), Decorations::Client { .. });
        let plan = WindowChromePlan::resolve(current_platform(), client_side);
        if !plan.draw_own_controls {
            // macOS 红绿灯 / Linux Server 装饰：系统键已足够，不绘制自有簇。
            return div().into_any_element();
        }

        let availability = availability_for(window);
        let mut cluster = div()
            .flex()
            .flex_row()
            .flex_shrink_0()
            .items_center()
            .h(px(sizing::WINDOW_CONTROL_HEIGHT_PX))
            .child(
                div()
                    .flex_shrink_0()
                    .w(px(chrome::WINDOW_CONTROL_SEPARATOR_PX))
                    .h_full()
                    .bg(palette.border_hairline),
            );

        for button in availability.visible_buttons() {
            cluster = cluster.child(self.button(button, plan, availability, &palette, cx));
        }

        cluster.into_any_element()
    }
}

/// 三键 tooltip 内容（纯图标按钮的可读名称）。
struct ControlTooltip {
    label: SharedString,
    palette: Palette,
}

impl Render for ControlTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(spacing::SPACE_2_PX))
            .py(px(spacing::SPACE_1_PX))
            .rounded(px(radius::RADIUS_XS_PX))
            .bg(self.palette.surface_floating)
            .border_1()
            .border_color(self.palette.border_subtle)
            .text_size(px(typography::TEXT_CAPTION_PX))
            .text_color(self.palette.text_secondary)
            .child(self.label.clone())
    }
}

fn tooltip_view(label: SharedString, palette: Palette, cx: &mut App) -> AnyView {
    cx.new(|_cx| ControlTooltip { label, palette }).into()
}

/// 12×12 线性图标（`PathBuilder` 描边 1.75px，圆头端点）。
fn glyph_element(glyph: WindowGlyph, color: Hsla) -> impl IntoElement {
    canvas(
        move |_bounds: Bounds<Pixels>, _window: &mut Window, _cx: &mut App| {},
        move |bounds: Bounds<Pixels>, _state: (), window: &mut Window, _cx: &mut App| {
            if let Some(path) = glyph_path(glyph, bounds) {
                window.paint_path(path, color);
            }
        },
    )
    .flex_shrink_0()
    .w(px(sizing::WINDOW_CONTROL_GLYPH_PX))
    .h(px(sizing::WINDOW_CONTROL_GLYPH_PX))
}

/// 在 `bounds` 内构造线性图标路径（12×12 盒，内缩 1.75 避免描边被裁切）。
fn glyph_path(glyph: WindowGlyph, bounds: Bounds<Pixels>) -> Option<Path> {
    let ox = bounds.origin.x.as_f32();
    let oy = bounds.origin.y.as_f32();
    let at = |x: f32, y: f32| point(px(ox + x), px(oy + y));

    let mut builder =
        PathBuilder::stroke(px(GLYPH_STROKE_PX)).with_style(PathStyle::Stroke(StrokeOptions {
            line_width: GLYPH_STROKE_PX,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: 4.0,
        }));

    match glyph {
        WindowGlyph::Minus => {
            builder.move_to(at(1.75, 6.0));
            builder.line_to(at(10.25, 6.0));
        }
        WindowGlyph::Square => {
            builder.add_polygon(
                &[
                    at(1.75, 1.75),
                    at(10.25, 1.75),
                    at(10.25, 10.25),
                    at(1.75, 10.25),
                ],
                true,
            );
        }
        WindowGlyph::Restore => {
            // 前框完整，后框只描上、右两段（两枚叠方）。
            builder.add_polygon(
                &[
                    at(1.75, 4.75),
                    at(7.25, 4.75),
                    at(7.25, 10.25),
                    at(1.75, 10.25),
                ],
                true,
            );
            builder.move_to(at(4.75, 4.75));
            builder.line_to(at(4.75, 1.75));
            builder.line_to(at(10.25, 1.75));
            builder.line_to(at(10.25, 7.25));
            builder.line_to(at(7.25, 7.25));
        }
        WindowGlyph::Cross => {
            builder.move_to(at(2.0, 2.0));
            builder.line_to(at(10.0, 10.0));
            builder.move_to(at(10.0, 2.0));
            builder.line_to(at(2.0, 10.0));
        }
    }

    builder.build().ok()
}

/// 标题栏拖拽槽（D4）：只挂在**非交互空白**上，绝不包裹按钮或搜索触发条。
///
/// - Windows：`WindowControlArea::Drag` → `HTCAPTION`，拖动与双击最大化由系统原生完成；
/// - Linux CSD：`start_window_move()` 拖动，按下到抬起位移 `< 3px` 时视为双击最大化。
pub fn drag_slot(id: &'static str, width: f32, plan: WindowChromePlan) -> Stateful<Div> {
    let mut slot = div().id(id).flex_shrink_0().w(px(width)).h_full();
    slot.style().mouse_cursor = Some(CursorStyle::Arrow);

    if width <= 0.0 {
        return slot;
    }
    if plan.platform_drag {
        return slot.window_control_area(WindowControlArea::Drag);
    }
    if !plan.draw_own_controls {
        return slot;
    }

    slot.on_mouse_down(MouseButton::Left, |_event: &MouseDownEvent, window, _cx| {
        window.start_window_move();
    })
    .on_click(move |event: &ClickEvent, window, _cx| {
        if let ClickEvent::Mouse(mouse) = event {
            let dx = mouse.up.position.x.as_f32() - mouse.down.position.x.as_f32();
            let dy = mouse.up.position.y.as_f32() - mouse.down.position.y.as_f32();
            if click_is_stationary(dx, dy) {
                window.zoom_window();
            }
        }
    })
}

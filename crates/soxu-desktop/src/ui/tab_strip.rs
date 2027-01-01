//! 会话页签条渲染：材质感知的轨底/活跃页签样式、键盘可达页签控件与右键上下文菜单。
//!
//! 几何沿用 `pages/01` §三：活跃页签 `34px` 贴合画布、`4px` 页签缝、右侧 `+` 固定。
//! 材质口径：`Solid` 保留不透明 `surface_sidebar` 轨底 + `surface_canvas` 活跃页签；
//! 毛玻璃材质下轨底透明仅留底部 `border_hairline`，活跃页签透明仅加顶部细边，
//! 绝不在半透明纸面 `surface_canvas` 之上二次叠铺同源表面色造成发灰断层。

use gpui::{
    App, AppContext, Context, Div, Entity, Hsla, IntoElement, ParentElement, Point, SharedString,
    Styled, WeakEntity, Window, div, prelude::*, px,
};
use soxu_ui::a11y::A11yExt;
use soxu_ui::components::IconButton;
use soxu_ui::keynav::{ActivationExt, KeyStop};
use soxu_ui::popup::{MenuState, PopupState};
use soxu_ui::{BrandIcon, Icon as IconName, SurfaceMaterial, TypographyExt, rhythm};

use crate::i18n::{I18n, MsgKey};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing};
use crate::ui::state::WorkbenchAction;
use crate::ui::status::{status_color, status_dot};
use crate::ui::tabs::{SessionTab, SessionTabs, TAB_STRIP_HEIGHT_PX, TabStatus};
use crate::ui::views::WorkbenchHost;

/// 活跃页签高度（px）：下沿平贴画布，仅顶部圆角。
const ACTIVE_TAB_HEIGHT_PX: f32 = 34.0;
const TAB_ACTION_SIZE_PX: f32 = 20.0;
/// 右侧固定操作组内收件箱/历史图标键的独立热区（28×28）。
const FIXED_ACTION_SIZE_PX: f32 = 28.0;
const TAB_STRIP_PADDING_PX: f32 = rhythm::GAP_INNER_PX;
const TAB_ACTION_GROUP_PADDING_PX: f32 = rhythm::GAP_INNER_PX;
/// 页签条在当前材质下的表面与描边口径（纯值对象，便于单测双材质分支）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TabStripChrome {
    /// 轨底填充；`None` 表示透明不叠铺。
    pub(crate) strip_background: Option<Hsla>,
    /// 轨底底部细线；`None` 表示不绘制。
    pub(crate) strip_bottom_border: Option<Hsla>,
    /// 活跃页签填充；`None` 表示透明不叠铺。
    pub(crate) active_tab_background: Option<Hsla>,
    /// 活跃页签顶部细边；`None` 表示不绘制。
    pub(crate) active_tab_top_border: Option<Hsla>,
}

/// 按当前材质推导页签条样式：`Solid` 保持不透明原样，毛玻璃避免同源表面二次叠铺。
pub(crate) fn tab_strip_chrome(palette: &Palette) -> TabStripChrome {
    if palette.material == SurfaceMaterial::Solid {
        TabStripChrome {
            strip_background: Some(palette.surface_sidebar),
            strip_bottom_border: None,
            active_tab_background: Some(palette.surface_canvas),
            active_tab_top_border: None,
        }
    } else {
        TabStripChrome {
            strip_background: None,
            strip_bottom_border: Some(palette.border_hairline),
            active_tab_background: None,
            active_tab_top_border: Some(palette.border_subtle),
        }
    }
}

#[path = "tab_strip_menu.rs"]
mod tab_strip_menu;
use tab_strip_menu::{
    TabMenuRequest, TabMenuState, open_tab_context_menu, render_tab_context_menu,
};

/// 按当前页签状态构造渲染期参数（拥有所有权，便于事件闭包 `'static` 捕获）。
struct TabRenderCtx<'a, V: WorkbenchHost> {
    chrome: TabStripChrome,
    palette: &'a Palette,
    typo: &'a soxu_ui::theme::typography::TypographyConfig,
    i18n: &'a I18n,
    tab_width: f32,
    menu_state: &'a Entity<TabMenuState>,
    weak: &'a WeakEntity<V>,
    all_ids: &'a [String],
}

type TabClickHandler = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;
type TabMenuOpenHandler = std::rc::Rc<dyn Fn(Point<gpui::Pixels>, &mut Window, &mut App)>;

struct TabSurface<'a> {
    tab: &'a SessionTab,
    title: SharedString,
    session_id: String,
    selected: bool,
    chrome: TabStripChrome,
    palette: &'a Palette,
    typo: &'a soxu_ui::theme::typography::TypographyConfig,
    group: SharedString,
    select: TabClickHandler,
    archive: TabClickHandler,
    close: TabClickHandler,
    open_menu: TabMenuOpenHandler,
    i18n: &'a I18n,
    status_msg: MsgKey,
    tab_width: f32,
}

fn tab_surface(surface: TabSurface<'_>) -> Div {
    let TabSurface {
        tab,
        title,
        session_id,
        selected,
        chrome,
        palette,
        typo,
        group,
        select,
        archive,
        close,
        open_menu,
        i18n,
        status_msg,
        tab_width,
    } = surface;
    let palette = *palette;
    let focus_color = palette.border_focus_ring;
    let hover = palette.interaction_hover;
    let mut tab_container = div()
        .group(group.clone())
        .flex()
        .flex_shrink_0()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .px(px(spacing::SPACE_2_PX + spacing::SPACE_HALF_PX))
        .gap(px(rhythm::GAP_TIGHT_PX))
        .w(px(tab_width))
        .h(px(ACTIVE_TAB_HEIGHT_PX))
        .rounded_tl(px(radius::RADIUS_SM_PX))
        .rounded_tr(px(radius::RADIUS_SM_PX))
        .when(!selected, |tab| tab.text_color(palette.text_secondary));
    if selected {
        if let Some(background) = chrome.active_tab_background {
            tab_container = tab_container.bg(background);
        }
        if let Some(border) = chrome.active_tab_top_border {
            tab_container = tab_container.border_t_1().border_color(border);
        }
    }
    let tab_debug = format!("session-tab:{session_id}");
    let aux_menu = open_menu.clone();
    let key_menu = open_menu;
    tab_container = tab_container
        .child(
            div()
                .id(group.clone())
                .debug_selector(move || tab_debug.clone())
                .role(gpui::Role::Tab)
                .aria_selected(selected)
                .aria_label(format!("{} ({})", tab.title, i18n.msg(status_msg)))
                .key_stop(focus_color)
                .tab_stop(true)
                .on_activate(move |window, cx| select(window, cx))
                .on_aux_click(move |event, window, cx| {
                    cx.stop_propagation();
                    aux_menu(event.position(), window, cx);
                })
                .on_key_down(move |event, window, cx| {
                    if event.keystroke.key == "f10" && event.keystroke.modifiers.shift {
                        cx.stop_propagation();
                        let position = window.mouse_position();
                        key_menu(position, window, cx);
                    }
                })
                .hover(move |style| style.bg(hover))
                .cursor_pointer()
                .flex()
                .items_center()
                .gap(px(rhythm::GAP_INNER_PX))
                .h_full()
                .min_w_0()
                .flex_1()
                .child(status_dot(status_color(tab.status, &palette), true))
                .child(agent_mark(&tab.agent_id, &palette))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(selected, |title| title.text_body_strong(&palette, typo))
                        .when(!selected, |title| title.text_body(&palette, typo))
                        .child(title),
                ),
        )
        .child(tab_action(
            SharedString::from(format!("tab-archive:{session_id}")),
            IconName::Archive,
            i18n.msg(MsgKey::ShellTabsArchive),
            group.clone(),
            &palette,
            archive,
        ))
        .child(tab_action(
            SharedString::from(format!("tab-close:{session_id}")),
            IconName::X,
            i18n.msg(MsgKey::ShellTabsClose),
            group,
            &palette,
            close,
        ));
    tab_container
}

fn render_tab<V: WorkbenchHost>(
    tab: &SessionTab,
    selected: bool,
    ctx: &TabRenderCtx<'_, V>,
) -> Div {
    let i18n = ctx.i18n;
    let session_id = tab.session_id.clone();
    let title = tab.title.clone();
    let menu_state = ctx.menu_state.clone();
    let weak_ctx = ctx.weak.clone();
    let i18n_ctx = i18n.clone();
    let others: Vec<String> = ctx
        .all_ids
        .iter()
        .filter(|id| **id != tab.session_id)
        .cloned()
        .collect();
    let dispatch = |action: WorkbenchAction| -> TabClickHandler {
        let weak = weak_ctx.clone();
        std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
            let _ = weak.update(cx, |shell, cx| {
                shell.dispatch_workbench(action.clone(), window, cx);
            });
        })
    };
    let select_inner = dispatch(WorkbenchAction::ActivateSession(session_id.clone()));
    let select: TabClickHandler = std::rc::Rc::new(move |window, cx| {
        select_inner(window, cx);
        cx.stop_propagation();
    });
    let archive = dispatch(WorkbenchAction::SetSessionArchived {
        session_id: session_id.clone(),
        archived: true,
    });
    let close = dispatch(WorkbenchAction::CloseTab(session_id.clone()));
    let open_menu_ctx = menu_state.clone();
    let open_weak = weak_ctx.clone();
    let open_i18n = i18n_ctx;
    let open_ids = others;
    let open_session = session_id.clone();
    let open_title = title.clone();
    let open_menu: TabMenuOpenHandler = std::rc::Rc::new(move |position, window, cx| {
        open_tab_context_menu(
            TabMenuRequest {
                i18n: &open_i18n,
                menu_state: &open_menu_ctx,
                weak: &open_weak,
                session_id: &open_session,
                title: &open_title,
                selected,
                others: open_ids.clone(),
                position,
                restore: window.focused(cx),
            },
            cx,
        );
    });
    tab_surface(TabSurface {
        tab,
        title: SharedString::from(title),
        group: SharedString::from(format!("tab:{session_id}")),
        session_id,
        selected,
        chrome: ctx.chrome,
        palette: ctx.palette,
        typo: ctx.typo,
        select,
        archive,
        close,
        open_menu,
        i18n,
        status_msg: status_message_key(tab.status),
        tab_width: ctx.tab_width,
    })
}

fn status_message_key(status: TabStatus) -> MsgKey {
    match status {
        TabStatus::Running => MsgKey::StatusRunning,
        TabStatus::NeedsInput => MsgKey::StatusNeedsInput,
        TabStatus::Failed => MsgKey::StatusFailed,
        TabStatus::Attention => MsgKey::StatusAttention,
        TabStatus::Idle => MsgKey::StatusDone,
    }
}

/// 会话页签条。超出可用宽度时由原生滚动区与覆盖滚动条承接。
pub fn render_tab_strip<V: WorkbenchHost>(
    tabs: &SessionTabs,
    palette: &Palette,
    i18n: &I18n,
    available_width: f32,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Div {
    let geometry = strip_geometry(tabs, available_width);
    let state = window.use_keyed_state("workbench-tab-scroll-state", cx, |_, _| {
        (
            gpui::ScrollHandle::new(),
            soxu_ui::scrollbar::ScrollbarState::new(),
        )
    });
    let (scroll, scrollbar) = state.read(cx).clone();
    let menu_state = window.use_keyed_state("workbench-tab-menu-state", cx, |_, cx| TabMenuState {
        popup: cx.new(PopupState::new),
        menu: cx.new(|_| MenuState::new()),
        target: None,
        others: Vec::new(),
        popup_sub: None,
    });
    if menu_state.read(cx).popup_sub.is_none() {
        let popup = menu_state.read(cx).popup.clone();
        let popup_sub = cx.observe(&popup, |_, _, cx| cx.notify());
        menu_state.update(cx, |state, _| state.popup_sub = Some(popup_sub));
    }
    let weak = cx.weak_entity();
    let chrome = tab_strip_chrome(palette);
    let active = tabs.active_id().map(str::to_owned);
    let all_ids: Vec<String> = tabs
        .tabs()
        .iter()
        .map(|tab| tab.session_id.clone())
        .collect();
    let menu_visible = {
        let state = menu_state.read(cx);
        let popup = state.popup.read(cx);
        popup.is_open() || popup.is_leaving()
    };
    let target_missing = menu_state
        .read(cx)
        .target
        .as_ref()
        .is_some_and(|target| !all_ids.contains(&target.session_id));
    if target_missing && menu_visible {
        let popup = menu_state.read(cx).popup.clone();
        popup.update(cx, |popup, cx| popup.begin_close(cx));
    } else if !menu_visible {
        menu_state.update(cx, |state, _| {
            state.target = None;
        });
    }
    let typo = soxu_ui::theme::typography::current(cx);
    let render_ctx = TabRenderCtx {
        chrome,
        palette,
        typo: &typo,
        i18n,
        tab_width: geometry.tab_width,
        menu_state: &menu_state,
        weak: &weak,
        all_ids: &all_ids,
    };
    let tab_items: Vec<Div> = tabs
        .tabs()
        .iter()
        .map(|tab| {
            let selected = active.as_deref() == Some(tab.session_id.as_str());
            render_tab(tab, selected, &render_ctx)
        })
        .collect();
    let strip = div()
        .id("workbench-session-tabs")
        .role(gpui::Role::TabList)
        .flex()
        .items_end()
        .gap(px(rhythm::GAP_TIGHT_PX))
        .flex_1()
        .min_w_0()
        .h_full()
        .overflow_x_scroll()
        .track_scroll(&scroll)
        .children(tab_items);
    let mut bar = div()
        .flex()
        .items_center()
        .h(px(TAB_STRIP_HEIGHT_PX))
        .flex_shrink_0()
        .px(px(TAB_STRIP_PADDING_PX));
    if let Some(background) = chrome.strip_background {
        bar = bar.bg(background);
    }
    if let Some(border) = chrome.strip_bottom_border {
        bar = bar.border_b_1().border_color(border);
    }
    let context_menu = render_tab_context_menu(&menu_state, &weak, i18n, cx);
    bar.child(
        div()
            .debug_selector(|| "session-tab-scroll".into())
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(strip)
            .children(
                geometry
                    .scrollable
                    .then(|| soxu_ui::scrollbar::horizontal(&scroll, &scrollbar)),
            ),
    )
    .child(
        div()
            .debug_selector(|| "session-tab-actions".into())
            .flex()
            .items_center()
            .flex_shrink_0()
            .pl(px(TAB_ACTION_GROUP_PADDING_PX))
            .gap(px(6.0))
            .child(
                IconButton::new(
                    "tab-new",
                    IconName::Plus,
                    i18n.msg(MsgKey::ShellTabsNewQuick),
                )
                .on_click(workbench_control(cx, WorkbenchAction::CreateQuickChat)),
            )
            .child(fixed_tab_action(
                "tab-inbox",
                IconName::Inbox,
                i18n.msg(MsgKey::ShellSidebarInbox),
                palette,
                workbench_control(cx, WorkbenchAction::ToggleInbox),
            ))
            .child(fixed_tab_action(
                "tab-history",
                IconName::History,
                i18n.msg(MsgKey::ShellSidebarImportHistory),
                palette,
                workbench_control(cx, WorkbenchAction::ToggleImportHistory),
            )),
    )
    .when_some(context_menu, |bar, menu| bar.child(menu))
}

/// 右侧固定操作组的常显图标键：28×28 独立热区、可访问名称与键盘激活。
///
/// 仅复用既有的 `ToggleInbox` / `ToggleImportHistory` 动作，不新增业务逻辑。
fn fixed_tab_action(
    id: &'static str,
    icon: IconName,
    label: SharedString,
    palette: &Palette,
    action: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let hover_bg = palette.interaction_hover;
    div()
        .id(id)
        .debug_selector(move || id.into())
        .flex_none()
        .size(px(FIXED_ACTION_SIZE_PX))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::RADIUS_XS_PX))
        .key_stop(palette.border_focus_ring)
        .tab_stop(true)
        .a11y_button(label)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg))
        .on_activate(action)
        .child(icon.render(16.0, palette.text_secondary))
}

/// 把间隙和固定操作区预留在滚动槽之外，尺寸分配与实际 Flex 布局一致。
fn strip_geometry(tabs: &SessionTabs, available_width: f32) -> crate::ui::tabs::TabGeometry {
    let gaps = tabs.len().saturating_sub(1) as f32 * rhythm::GAP_TIGHT_PX;
    tabs.geometry(available_width - 2.0 * TAB_STRIP_PADDING_PX - TAB_ACTION_GROUP_PADDING_PX - gaps)
}

fn tab_action(
    id: impl Into<gpui::ElementId>,
    icon: IconName,
    label: SharedString,
    group: SharedString,
    palette: &Palette,
    action: TabClickHandler,
) -> impl IntoElement {
    let hover_bg = palette.interaction_hover;
    div()
        .id(id)
        .opacity(0.0)
        .group_hover(group, |style| style.opacity(1.0))
        .focus_visible(|style| style.opacity(1.0))
        .key_stop(palette.border_focus_ring)
        .tab_stop(true)
        .a11y_button(label)
        .cursor_pointer()
        .on_activate(move |window, cx| action(window, cx))
        .size(px(TAB_ACTION_SIZE_PX))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(radius::RADIUS_XS_PX))
        .hover(move |style| style.bg(hover_bg))
        .child(icon.render(12.0, palette.text_tertiary))
}

fn agent_mark(agent: &str, palette: &Palette) -> impl IntoElement {
    let brand = match agent {
        "claude" => Some(BrandIcon::Claude),
        "codex" => Some(BrandIcon::Codex),
        "pi" => Some(BrandIcon::Pi),
        "agy" | "antigravity" => Some(BrandIcon::Agy),
        "opencode" => Some(BrandIcon::OpenCode),
        "copilot" => Some(BrandIcon::Copilot),
        "qwen" => Some(BrandIcon::Qwen),
        _ => None,
    };
    div()
        .flex_none()
        .children(brand.map(|icon| icon.render_in(16.0, palette)))
}

fn workbench_control<V: WorkbenchHost>(
    cx: &Context<V>,
    action: WorkbenchAction,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let shell = cx.weak_entity();
    move |window, cx| {
        let _ = shell.update(cx, |shell, cx| {
            shell.dispatch_workbench(action.clone(), window, cx)
        });
    }
}

#[cfg(test)]
#[path = "tab_strip_tests.rs"]
mod tests;

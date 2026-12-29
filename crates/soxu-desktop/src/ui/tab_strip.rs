//! 会话页签条渲染：材质感知的轨底/活跃页签样式与键盘可达页签控件。
//!
//! 几何沿用 `pages/01` §三：活跃页签 `34px` 贴合画布、`4px` 页签缝、右侧 `+` 固定。
//! 材质口径：`Solid` 保留不透明 `surface_sidebar` 轨底 + `surface_canvas` 活跃页签；
//! 毛玻璃材质下轨底透明仅留底部 `border_hairline`，活跃页签透明仅加顶部细边，
//! 绝不在半透明纸面 `surface_canvas` 之上二次叠铺同源表面色造成发灰断层。

use gpui::{
    App, Context, Div, Hsla, IntoElement, ParentElement, SharedString, Styled, Window, div,
    prelude::*, px,
};
use soxu_ui::a11y::A11yExt;
use soxu_ui::components::IconButton;
use soxu_ui::keynav::{ActivationExt, KeyStop};
use soxu_ui::{BrandIcon, Icon as IconName, SurfaceMaterial};

use crate::i18n::{I18n, MsgKey};
use crate::theme::gpui_colors::Palette;
use crate::tokens::{radius, spacing, typography};
use crate::ui::state::WorkbenchAction;
use crate::ui::status::{status_color, status_dot};
use crate::ui::tabs::{SessionTabs, TAB_STRIP_HEIGHT_PX, TabStatus};
use crate::ui::views::WorkbenchHost;

/// 活跃页签高度（px）：下沿平贴画布，仅顶部圆角。
const ACTIVE_TAB_HEIGHT_PX: f32 = 34.0;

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

/// 会话页签条。超出可用宽度时由原生滚动区与覆盖滚动条承接。
pub fn render_tab_strip<V: WorkbenchHost>(
    tabs: &SessionTabs,
    palette: &Palette,
    i18n: &I18n,
    available_width: f32,
    window: &mut Window,
    cx: &mut Context<V>,
) -> Div {
    let geometry = tabs.geometry(available_width - spacing::SPACE_2_PX * 2.0);
    let state = window.use_keyed_state("workbench-tab-scroll-state", cx, |_, _| {
        (
            gpui::ScrollHandle::new(),
            soxu_ui::scrollbar::ScrollbarState::new(),
        )
    });
    let (scroll, scrollbar) = state.read(cx).clone();
    let chrome = tab_strip_chrome(palette);
    let active = tabs.active_id();
    let tabs = tabs.tabs().iter().map(|tab| {
        let selected = Some(tab.session_id.as_str()) == active;
        let id = tab.session_id.clone();
        let select = workbench_control(cx, WorkbenchAction::ActivateSession(id.clone()));
        let select = move |window: &mut Window, cx: &mut App| {
            select(window, cx);
            cx.stop_propagation();
        };
        let archive = workbench_control(
            cx,
            WorkbenchAction::SetSessionArchived {
                session_id: id.clone(),
                archived: true,
            },
        );
        let close = workbench_control(cx, WorkbenchAction::CloseTab(id.clone()));
        let group = SharedString::from(format!("tab:{id}"));
        let focus_color = palette.border_focus_ring;
        let hover = palette.interaction_hover;
        let status = match tab.status {
            TabStatus::Running => MsgKey::StatusRunning,
            TabStatus::NeedsInput => MsgKey::StatusNeedsInput,
            TabStatus::Failed => MsgKey::StatusFailed,
            TabStatus::Attention => MsgKey::StatusAttention,
            TabStatus::Idle => MsgKey::StatusDone,
        };
        let mut tab_container = div()
            .group(group.clone())
            .flex()
            .flex_none()
            .items_center()
            .w(px(geometry.tab_width))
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
        tab_container
            .child(
                div()
                    .id(group.clone())
                    .role(gpui::Role::Tab)
                    .aria_selected(selected)
                    .aria_label(format!("{} ({})", tab.title, i18n.msg(status)))
                    .key_stop(focus_color)
                    .tab_stop(true)
                    .on_activate(select)
                    .hover(move |style| style.bg(hover))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(soxu_ui::sp(spacing::SPACE_1_5_PX))
                    .h_full()
                    .min_w_0()
                    .flex_1()
                    .px(soxu_ui::sp(spacing::SPACE_2_PX))
                    .when(selected, |tab| tab.text_color(palette.text_primary))
                    .child(status_dot(status_color(tab.status, palette), true))
                    .child(agent_mark(&tab.agent_id, palette))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(soxu_ui::sp(typography::TEXT_CODE_PX))
                            .child(tab.title.clone()),
                    ),
            )
            .child(tab_action(
                SharedString::from(format!("tab-archive:{id}")),
                IconName::Archive,
                i18n.msg(MsgKey::ShellTabsArchive),
                group.clone(),
                palette,
                archive,
            ))
            .child(tab_action(
                SharedString::from(format!("tab-close:{id}")),
                IconName::X,
                i18n.msg(MsgKey::ShellTabsClose),
                group,
                palette,
                close,
            ))
    });
    let strip = div()
        .id("workbench-session-tabs")
        .role(gpui::Role::TabList)
        .flex()
        .items_end()
        .gap(soxu_ui::sp(spacing::SPACE_1_PX))
        .min_w_0()
        .h_full()
        .when(geometry.scrollable, |strip| {
            strip.overflow_x_scroll().track_scroll(&scroll)
        })
        .children(tabs);
    let mut bar = div()
        .flex()
        .items_center()
        .gap(soxu_ui::sp(spacing::SPACE_2_PX))
        .h(px(TAB_STRIP_HEIGHT_PX))
        .flex_shrink_0()
        .px(soxu_ui::sp(spacing::SPACE_2_PX));
    if let Some(background) = chrome.strip_background {
        bar = bar.bg(background);
    }
    if let Some(border) = chrome.strip_bottom_border {
        bar = bar.border_b_1().border_color(border);
    }
    bar.child(
        div()
            .relative()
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
        IconButton::new(
            "tab-new",
            IconName::Plus,
            i18n.msg(MsgKey::ShellTabsNewQuick),
        )
        .on_click(workbench_control(cx, WorkbenchAction::CreateQuickChat)),
    )
}

fn tab_action(
    id: impl Into<gpui::ElementId>,
    icon: IconName,
    label: SharedString,
    group: SharedString,
    palette: &Palette,
    action: impl Fn(&mut Window, &mut App) + 'static,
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
        .on_activate(action)
        .size(soxu_ui::sp(spacing::SPACE_5_PX))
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
mod tests {
    use super::*;
    use crate::theme::gpui_colors::Palette;

    #[test]
    fn solid_and_mica_alt_tab_strip_branches_follow_material_contract() {
        let solid = Palette::dark();
        assert_eq!(solid.material, SurfaceMaterial::Solid);
        let solid_chrome = tab_strip_chrome(&solid);
        assert_eq!(
            solid_chrome.strip_background,
            Some(solid.surface_sidebar),
            "Solid 保留原不透明轨底"
        );
        assert_eq!(
            solid_chrome.active_tab_background,
            Some(solid.surface_canvas),
            "Solid 活跃页签贴合画布"
        );
        assert_eq!(solid_chrome.strip_bottom_border, None);
        assert_eq!(solid_chrome.active_tab_top_border, None);

        let glass = Palette::dark().with_material(SurfaceMaterial::MicaAlt);
        assert!(glass.surface_canvas.a < 1.0, "毛玻璃画布为半透明纸面");
        let glass_chrome = tab_strip_chrome(&glass);
        assert_eq!(
            glass_chrome.strip_background, None,
            "毛玻璃轨底不得在纸面上叠铺 surface_sidebar"
        );
        assert_eq!(
            glass_chrome.active_tab_background, None,
            "毛玻璃活跃页签不得二次叠铺 surface_canvas"
        );
        assert_eq!(
            glass_chrome.strip_bottom_border,
            Some(glass.border_hairline),
            "透明轨底以底部细线分隔"
        );
        assert_eq!(
            glass_chrome.active_tab_top_border,
            Some(glass.border_subtle),
            "活跃页签仅保留纯顶部细边"
        );
    }
}

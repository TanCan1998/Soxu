//! 双层光影原语：纸面浮岛、浮层弹窗与分段滑块共用的 [`gpui::BoxShadow`] 生成器。
//!
//! 所有偏移、模糊半径与透明度取自 [`super::tokens::material::elevation`]；
//! 颜色只从当前 [`Palette`] 的明暗自适应墨色派生（Dark 阴影取纯黑、高光取白；
//! Light 阴影取近黑、高光取白），不写裸色值。Solid 深色模式按令牌比例收敛，
//! 毛玻璃与浅色模式保持精致层次。

use gpui::{BoxShadow, Hsla};

use super::Palette;
use super::tokens::material::elevation as tokens;

/// 高光墨色：Dark 取纯白（`action_inverse`），Light 取纯白（`action_on_inverse`）。
fn highlight_ink(palette: &Palette) -> Hsla {
    if palette.is_dark {
        palette.action_inverse
    } else {
        palette.action_on_inverse
    }
}

/// 阴影墨色：Dark 取纯黑（`action_on_inverse`），Light 取近黑（`action_inverse`）。
fn shadow_ink(palette: &Palette) -> Hsla {
    if palette.is_dark {
        palette.action_on_inverse
    } else {
        palette.action_inverse
    }
}

fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla {
        a: alpha.clamp(0.0, 1.0),
        ..color
    }
}

/// Solid 深色模式阴影收敛比例（毛玻璃与浅色保持令牌原值）。
fn dark_alpha(palette: &Palette, glass_alpha: f32, solid_alpha_scale: f32) -> f32 {
    if palette.is_dark && palette.material == super::SurfaceMaterial::Solid {
        glass_alpha * solid_alpha_scale
    } else {
        glass_alpha
    }
}

fn top_highlight(palette: &Palette, alpha: f32) -> BoxShadow {
    BoxShadow::new(
        gpui::px(0.0),
        gpui::px(tokens::HIGHLIGHT_OFFSET_PX),
        with_alpha(highlight_ink(palette), alpha),
    )
    .inset()
}

fn soft_shadow(palette: &Palette, offset_y: f32, blur: f32, alpha: f32) -> BoxShadow {
    BoxShadow::new(
        gpui::px(0.0),
        gpui::px(offset_y),
        with_alpha(shadow_ink(palette), alpha),
    )
    .blur_radius(gpui::px(blur))
}

/// 纸面浮岛光影：1px 顶光内描边 + 宽柔底影（y=4, blur=28；Dark 16% / Light 6%）。
pub fn paper_elevation(palette: &Palette) -> Vec<BoxShadow> {
    let shadow_alpha = if palette.is_dark {
        if palette.material == super::SurfaceMaterial::Solid {
            tokens::paper::DARK_ALPHA * tokens::dialog::SOLID_DARK_SCALE
        } else {
            tokens::paper::DARK_ALPHA
        }
    } else {
        tokens::paper::LIGHT_ALPHA
    };
    let highlight_alpha = if palette.is_dark {
        tokens::paper::HIGHLIGHT_DARK_ALPHA
    } else {
        tokens::paper::HIGHLIGHT_LIGHT_ALPHA
    };
    vec![
        top_highlight(palette, highlight_alpha),
        soft_shadow(
            palette,
            tokens::paper::OFFSET_Y_PX,
            tokens::paper::BLUR_PX,
            shadow_alpha,
        ),
    ]
}

/// 单类浮层的阴影参数集（从令牌装配，避免长参数列表）。
struct FloatingSpec {
    ambient_offset_y: f32,
    ambient_blur: f32,
    contact_offset_y: f32,
    contact_blur: f32,
    dark_ambient: f32,
    dark_contact: f32,
    dark_highlight: f32,
    light_ambient: f32,
    light_contact: f32,
    solid_dark_scale: f32,
}

fn floating_elevation(palette: &Palette, spec: FloatingSpec) -> Vec<BoxShadow> {
    if !palette.is_dark {
        // Light 模式无硬黑线：只用柔和接触边 + 短底影，不叠加 inset 高光。
        return vec![
            soft_shadow(
                palette,
                spec.ambient_offset_y,
                spec.ambient_blur,
                spec.light_ambient,
            ),
            soft_shadow(
                palette,
                spec.contact_offset_y,
                spec.contact_blur,
                spec.light_contact,
            ),
        ];
    }
    let ambient = dark_alpha(palette, spec.dark_ambient, spec.solid_dark_scale);
    let contact = dark_alpha(palette, spec.dark_contact, spec.solid_dark_scale);
    vec![
        top_highlight(palette, spec.dark_highlight),
        soft_shadow(palette, spec.ambient_offset_y, spec.ambient_blur, ambient),
        soft_shadow(palette, spec.contact_offset_y, spec.contact_blur, contact),
    ]
}

/// 模态对话框 / 命令面板光影：Dark 1px 顶光 + 环境影 + 接触影；Light 柔和接触 + 短底影。
pub fn dialog_elevation(palette: &Palette) -> Vec<BoxShadow> {
    floating_elevation(
        palette,
        FloatingSpec {
            ambient_offset_y: tokens::dialog::AMBIENT_OFFSET_Y_PX,
            ambient_blur: tokens::dialog::AMBIENT_BLUR_PX,
            contact_offset_y: tokens::dialog::CONTACT_OFFSET_Y_PX,
            contact_blur: tokens::dialog::CONTACT_BLUR_PX,
            dark_ambient: tokens::dialog::DARK_AMBIENT_ALPHA,
            dark_contact: tokens::dialog::DARK_CONTACT_ALPHA,
            dark_highlight: tokens::dialog::DARK_HIGHLIGHT_ALPHA,
            light_ambient: tokens::dialog::LIGHT_AMBIENT_ALPHA,
            light_contact: tokens::dialog::LIGHT_CONTACT_ALPHA,
            solid_dark_scale: tokens::dialog::SOLID_DARK_SCALE,
        },
    )
}

/// 菜单 / 下拉 / Popover 光影。
pub fn menu_elevation(palette: &Palette) -> Vec<BoxShadow> {
    floating_elevation(
        palette,
        FloatingSpec {
            ambient_offset_y: tokens::menu::AMBIENT_OFFSET_Y_PX,
            ambient_blur: tokens::menu::AMBIENT_BLUR_PX,
            contact_offset_y: tokens::menu::CONTACT_OFFSET_Y_PX,
            contact_blur: tokens::menu::CONTACT_BLUR_PX,
            dark_ambient: tokens::menu::DARK_AMBIENT_ALPHA,
            dark_contact: tokens::menu::DARK_CONTACT_ALPHA,
            dark_highlight: tokens::menu::DARK_HIGHLIGHT_ALPHA,
            light_ambient: tokens::menu::LIGHT_AMBIENT_ALPHA,
            light_contact: tokens::menu::LIGHT_CONTACT_ALPHA,
            solid_dark_scale: tokens::menu::SOLID_DARK_SCALE,
        },
    )
}

/// Toast / 轻量悬浮卡光影。
pub fn float_elevation(palette: &Palette) -> Vec<BoxShadow> {
    floating_elevation(
        palette,
        FloatingSpec {
            ambient_offset_y: tokens::float::AMBIENT_OFFSET_Y_PX,
            ambient_blur: tokens::float::AMBIENT_BLUR_PX,
            contact_offset_y: tokens::float::CONTACT_OFFSET_Y_PX,
            contact_blur: tokens::float::CONTACT_BLUR_PX,
            dark_ambient: tokens::float::DARK_AMBIENT_ALPHA,
            dark_contact: tokens::float::DARK_CONTACT_ALPHA,
            dark_highlight: tokens::float::DARK_HIGHLIGHT_ALPHA,
            light_ambient: tokens::float::LIGHT_AMBIENT_ALPHA,
            light_contact: tokens::float::LIGHT_CONTACT_ALPHA,
            solid_dark_scale: tokens::float::SOLID_DARK_SCALE,
        },
    )
}

/// Tooltip 气泡光影（更贴合目标的短影）。
pub fn tooltip_elevation(palette: &Palette) -> Vec<BoxShadow> {
    floating_elevation(
        palette,
        FloatingSpec {
            ambient_offset_y: tokens::tooltip::AMBIENT_OFFSET_Y_PX,
            ambient_blur: tokens::tooltip::AMBIENT_BLUR_PX,
            contact_offset_y: tokens::tooltip::CONTACT_OFFSET_Y_PX,
            contact_blur: tokens::tooltip::CONTACT_BLUR_PX,
            dark_ambient: tokens::tooltip::DARK_AMBIENT_ALPHA,
            dark_contact: tokens::tooltip::DARK_CONTACT_ALPHA,
            dark_highlight: tokens::tooltip::DARK_HIGHLIGHT_ALPHA,
            light_ambient: tokens::tooltip::LIGHT_AMBIENT_ALPHA,
            light_contact: tokens::tooltip::LIGHT_CONTACT_ALPHA,
            solid_dark_scale: tokens::tooltip::SOLID_DARK_SCALE,
        },
    )
}

/// 分段控制器滑块光影（单层极短底影）。
pub fn segment_thumb_elevation(palette: &Palette) -> Vec<BoxShadow> {
    let alpha = if palette.is_dark {
        if palette.material == super::SurfaceMaterial::Solid {
            tokens::segment::SOLID_DARK_ALPHA
        } else {
            tokens::segment::DARK_ALPHA
        }
    } else {
        tokens::segment::LIGHT_ALPHA
    };
    vec![soft_shadow(
        palette,
        tokens::segment::OFFSET_Y_PX,
        tokens::segment::BLUR_PX,
        alpha,
    )]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::material::SurfaceMaterial;

    fn approx(a: f32, b: f32) {
        assert!(
            (a - b).abs() <= 1.0 / 512.0,
            "数值不符：actual={a}, expected={b}"
        );
    }

    fn palette(dark: bool, material: SurfaceMaterial) -> Palette {
        let base = if dark {
            Palette::dark()
        } else {
            Palette::light()
        };
        base.with_material(material)
    }

    #[test]
    fn paper_elevation_is_top_highlight_plus_wide_soft_shadow() {
        let glass_dark = palette(true, SurfaceMaterial::MicaAlt);
        let shadows = paper_elevation(&glass_dark);
        assert_eq!(shadows.len(), 2);
        assert!(shadows[0].inset, "第一层必须是 inset 顶光内描边");
        approx(shadows[0].offset.y.as_f32(), 1.0);
        approx(shadows[0].color.a, 0.12);
        assert!(!shadows[1].inset, "底影必须是外阴影且无黑色外描边");
        approx(shadows[1].offset.y.as_f32(), 4.0);
        approx(shadows[1].blur_radius.as_f32(), 28.0);
        approx(shadows[1].color.a, 0.16);

        let light = paper_elevation(&palette(false, SurfaceMaterial::MicaAlt));
        assert_eq!(light.len(), 2);
        assert!(light[0].inset);
        approx(light[1].color.a, 0.06);
    }

    #[test]
    fn dialog_elevation_has_dark_inset_and_restrained_solid_variant() {
        let glass = dialog_elevation(&palette(true, SurfaceMaterial::Mica));
        assert_eq!(glass.len(), 3);
        assert!(glass[0].inset, "Dark 浮层必须含 1px 顶光内描边");
        approx(glass[0].offset.y.as_f32(), 1.0);
        approx(glass[0].color.a, 0.12);
        approx(glass[1].offset.y.as_f32(), 12.0);
        approx(glass[1].blur_radius.as_f32(), 32.0);
        approx(glass[1].color.a, 0.34);
        approx(glass[2].offset.y.as_f32(), 2.0);
        approx(glass[2].blur_radius.as_f32(), 6.0);
        approx(glass[2].color.a, 0.26);

        let solid = dialog_elevation(&palette(true, SurfaceMaterial::Solid));
        assert!(solid[0].inset);
        approx(solid[1].color.a, 0.34 * 0.72);
        approx(solid[2].color.a, 0.26 * 0.72);

        let light = dialog_elevation(&palette(false, SurfaceMaterial::MicaAlt));
        assert_eq!(light.len(), 2, "Light 浮层不得叠加硬黑描边，只留双层柔影");
        assert!(light.iter().all(|shadow| !shadow.inset));
        approx(light[0].color.a, 0.12);
        approx(light[1].color.a, 0.08);
    }

    #[test]
    fn menu_float_tooltip_keep_their_own_token_scales() {
        let dark = palette(true, SurfaceMaterial::MicaAlt);
        let menu = menu_elevation(&dark);
        assert_eq!(menu.len(), 3);
        assert!(menu[0].inset);
        approx(menu[1].blur_radius.as_f32(), 24.0);
        approx(menu[1].offset.y.as_f32(), 8.0);
        approx(menu[2].offset.y.as_f32(), 1.0);

        let tooltip = tooltip_elevation(&dark);
        assert_eq!(tooltip.len(), 3);
        approx(tooltip[1].blur_radius.as_f32(), 16.0);

        let light = palette(false, SurfaceMaterial::Acrylic);
        for shadows in [
            menu_elevation(&light),
            float_elevation(&light),
            tooltip_elevation(&light),
        ] {
            assert!(!shadows.is_empty());
            assert!(shadows.iter().all(|shadow| !shadow.inset));
        }
    }

    #[test]
    fn segment_thumb_elevation_is_single_tight_shadow() {
        let solid_dark = segment_thumb_elevation(&palette(true, SurfaceMaterial::Solid));
        assert_eq!(solid_dark.len(), 1);
        approx(solid_dark[0].offset.y.as_f32(), 1.0);
        approx(solid_dark[0].blur_radius.as_f32(), 2.0);
        approx(solid_dark[0].color.a, 0.12);

        let glass_dark = segment_thumb_elevation(&palette(true, SurfaceMaterial::MicaAlt));
        approx(glass_dark[0].color.a, 0.18);
        let light = segment_thumb_elevation(&palette(false, SurfaceMaterial::MicaAlt));
        approx(light[0].color.a, 0.08);
    }
}

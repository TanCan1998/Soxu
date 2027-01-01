//! 毛玻璃材质体系：四档表面材质、材质透明度合成与窗口背景外观映射。
//!
//! 数值全部来自 `design-system/soxu/tokens.json` 的 `material` 节（经
//! `scripts/sync-design-tokens.mjs` 编译为 [`super::tokens::material`]）。
//! 本模块只做纯函数推导，不访问平台窗口；宿主通过
//! [`window_background_appearance`] 把材质映射为 `WindowBackgroundAppearance`。

use gpui::{Hsla, Rgba, WindowBackgroundAppearance};

use super::Palette;
use super::palette::solid_hsla;
use super::tokens;

/// 四档窗口表面材质（与协议 `soxu_protocol::SurfaceMaterial` 1:1 对应）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SurfaceMaterial {
    /// 纯净纯黑 / 纯净浅色：不透明纯色画布，零间隙。
    Solid,
    /// Windows 11 Mica（DWMSBT_MAINWINDOW）。
    Mica,
    /// Windows 11 Mica Alt（DWMSBT_TABBEDWINDOW），多标签工作台默认推荐。
    #[default]
    MicaAlt,
    /// Windows Acrylic / macOS 模糊（毛玻璃，纸面自动增厚）。
    Acrylic,
}

impl SurfaceMaterial {
    /// 全部档位，顺序即设置页卡片顺序。
    pub const ALL: [Self; 4] = [Self::Solid, Self::Mica, Self::MicaAlt, Self::Acrylic];

    /// 档位名称的 i18n key。
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Solid => "settings.material.solid",
            Self::Mica => "settings.material.mica",
            Self::MicaAlt => "settings.material.mica_alt",
            Self::Acrylic => "settings.material.acrylic",
        }
    }

    /// 档位说明的 i18n key。
    pub const fn description_key(self) -> &'static str {
        match self {
            Self::Solid => "settings.material.solid_desc",
            Self::Mica => "settings.material.mica_desc",
            Self::MicaAlt => "settings.material.mica_alt_desc",
            Self::Acrylic => "settings.material.acrylic_desc",
        }
    }
}

/// Acrylic 自动增厚合成：`mica_alpha + (1 - mica_alpha) * cover`。
///
/// 保证透明模糊背景下的纸面底色更密实，避免透出壁纸纹理破坏正文对比度。
pub fn over_material(mica_alpha: f32, cover: f32) -> f32 {
    (mica_alpha + (1.0 - mica_alpha) * cover).clamp(0.0, 1.0)
}

/// 把带透明度的前景色合成到不透明底色上，返回 alpha = 1.0 的等效实色。
///
/// 与 [`over_material`] 同思路，只是作用在完整颜色通道：`fg * a + bg * (1 - a)`。
/// 抽屉等浮层叠在主界面之上时，用它在不透明基色上固化毛玻璃材质的半透明面板底色，
/// 避免下层内容透出。`backdrop` 应为不透明基色。
pub fn opaque_over(foreground: Hsla, backdrop: Hsla) -> Hsla {
    let fg = foreground.to_rgb();
    let bg = backdrop.to_rgb();
    let alpha = fg.a.clamp(0.0, 1.0);
    let mix = |front: f32, back: f32| front * alpha + back * (1.0 - alpha);
    Rgba {
        r: mix(fg.r, bg.r),
        g: mix(fg.g, bg.g),
        b: mix(fg.b, bg.b),
        a: 1.0,
    }
    .into()
}

/// 材质 → GPUI 窗口背景外观（Windows 11 DWM 背景）。
///
/// 上游 `gpui-pre 0.3.14` 仅在 Windows 把 `MicaBackdrop` / `MicaAltBackdrop`
/// 映射为 DWM 背景；非 Windows 平台只响应 `Blurred`（macOS 挂
/// `NSVisualEffectView`，Wayland 请求 `ext-background-effect`）。若在非 Windows
/// 返回 Mica 语义，窗口会取消不透明标志却不会开启任何模糊，留下全透明破洞，
/// 因此非 Windows 统一降级为 `Blurred`。
pub fn window_background_appearance(material: SurfaceMaterial) -> WindowBackgroundAppearance {
    match material {
        SurfaceMaterial::Solid => WindowBackgroundAppearance::Opaque,
        #[cfg(target_os = "windows")]
        SurfaceMaterial::Mica => WindowBackgroundAppearance::MicaBackdrop,
        #[cfg(target_os = "windows")]
        SurfaceMaterial::MicaAlt => WindowBackgroundAppearance::MicaAltBackdrop,
        #[cfg(not(target_os = "windows"))]
        SurfaceMaterial::Mica | SurfaceMaterial::MicaAlt => WindowBackgroundAppearance::Blurred,
        SurfaceMaterial::Acrylic => WindowBackgroundAppearance::Blurred,
    }
}

fn with_alpha(color: Hsla, alpha: f32) -> Hsla {
    Hsla {
        a: alpha.clamp(0.0, 1.0),
        ..color
    }
}

/// 毛玻璃模式把次级/三级文字向更高对比度方向移动：
/// 浅色模式向黑混合，深色模式向白混合；比例来自 `material.textCompensation`。
fn deepen_text(color: Hsla, mix: f32, dark: bool) -> Hsla {
    let amount = mix.clamp(0.0, 1.0);
    let rgba = color.to_rgb();
    let shift = |channel: f32| {
        if dark {
            channel + (1.0 - channel) * amount
        } else {
            channel * (1.0 - amount)
        }
    };
    Rgba {
        r: shift(rgba.r),
        g: shift(rgba.g),
        b: shift(rgba.b),
        a: rgba.a,
    }
    .into()
}

/// 当前材质与明暗下的次级/三级文字混色比例（Solid 不补偿，保持原色板零变化）。
fn text_compensation(material: SurfaceMaterial, dark: bool) -> (f32, f32) {
    use tokens::material::text_compensation::{secondary, tertiary};
    let pick = |dark_value: f32, light_value: f32| if dark { dark_value } else { light_value };
    match material {
        SurfaceMaterial::Solid => (0.0, 0.0),
        SurfaceMaterial::Mica => (
            pick(secondary::mica::DARK, secondary::mica::LIGHT),
            pick(tertiary::mica::DARK, tertiary::mica::LIGHT),
        ),
        SurfaceMaterial::MicaAlt => (
            pick(secondary::mica_alt::DARK, secondary::mica_alt::LIGHT),
            pick(tertiary::mica_alt::DARK, tertiary::mica_alt::LIGHT),
        ),
        SurfaceMaterial::Acrylic => (
            pick(secondary::acrylic::DARK, secondary::acrylic::LIGHT),
            pick(tertiary::acrylic::DARK, tertiary::acrylic::LIGHT),
        ),
    }
}

fn frame_alpha(material: SurfaceMaterial, dark: bool) -> f32 {
    let (base, cover) = match material {
        SurfaceMaterial::Solid => return 1.0,
        SurfaceMaterial::Mica => (
            if dark {
                tokens::material::frame::mica::DARK
            } else {
                tokens::material::frame::mica::LIGHT
            },
            0.0,
        ),
        SurfaceMaterial::MicaAlt => (
            if dark {
                tokens::material::frame::mica_alt::DARK
            } else {
                tokens::material::frame::mica_alt::LIGHT
            },
            0.0,
        ),
        SurfaceMaterial::Acrylic => (
            if dark {
                tokens::material::frame::mica::DARK
            } else {
                tokens::material::frame::mica::LIGHT
            },
            tokens::material::frame::ACRYLIC_COVER,
        ),
    };
    over_material(base, cover)
}

fn paper_alpha(material: SurfaceMaterial, dark: bool) -> f32 {
    let (base, cover) = match material {
        SurfaceMaterial::Solid => return 1.0,
        SurfaceMaterial::Mica => (
            if dark {
                tokens::material::paper::mica::DARK
            } else {
                tokens::material::paper::mica::LIGHT
            },
            0.0,
        ),
        SurfaceMaterial::MicaAlt => (
            if dark {
                tokens::material::paper::mica_alt::DARK
            } else {
                tokens::material::paper::mica_alt::LIGHT
            },
            0.0,
        ),
        SurfaceMaterial::Acrylic => (
            if dark {
                tokens::material::paper::mica::DARK
            } else {
                tokens::material::paper::mica::LIGHT
            },
            tokens::material::paper::ACRYLIC_COVER,
        ),
    };
    over_material(base, cover)
}

fn acrylic_cover(material: SurfaceMaterial, cover: f32) -> f32 {
    if material == SurfaceMaterial::Acrylic {
        cover
    } else {
        0.0
    }
}

impl Palette {
    /// 在当前色板上应用毛玻璃材质透明度与高光边。
    ///
    /// - `Solid`：逐通道原样返回（保证既有 Pure Black 视觉零变化）；
    /// - `Mica` / `MicaAlt`：外框与纸面按令牌透明度半透明化，浮层近不透明；
    /// - `Acrylic`：在 Mica 基础上叠 `cover` 自动增厚（纸面 0.42 / 外框 0.22）；
    /// - 毛玻璃模式下边框转为半透明高光边（取主文字色相 + 0.08/0.12/0.18）；
    /// - 次级/三级文字按材质做对比度补偿（浅色加深、深色提亮），保住半透明外框上的 AA。
    pub fn with_material(mut self, material: SurfaceMaterial) -> Self {
        self.material = material;
        if material == SurfaceMaterial::Solid {
            return self;
        }
        let dark = self.is_dark;
        let frame = frame_alpha(material, dark);
        let paper = paper_alpha(material, dark);
        let terminal = over_material(
            tokens::material::terminal::BASE,
            acrylic_cover(material, tokens::material::terminal::ACRYLIC_COVER),
        );
        let floating = over_material(
            tokens::material::overlay::FLOATING,
            acrylic_cover(material, tokens::material::overlay::ACRYLIC_COVER),
        );
        let control = over_material(
            tokens::material::overlay::CONTROL,
            acrylic_cover(material, tokens::material::overlay::ACRYLIC_COVER),
        );

        self.surface_inset = with_alpha(self.surface_inset, paper);
        self.surface_canvas = with_alpha(self.surface_canvas, paper);
        self.surface_sidebar = with_alpha(self.surface_sidebar, frame);
        self.surface_card = with_alpha(self.surface_card, paper);
        self.surface_card_muted = with_alpha(self.surface_card_muted, paper);
        self.surface_raised = with_alpha(self.surface_raised, paper);
        self.surface_composer = with_alpha(self.surface_composer, paper);
        self.surface_floating = with_alpha(self.surface_floating, floating);
        self.surface_control = with_alpha(self.surface_control, control);
        self.surface_terminal = with_alpha(self.surface_terminal, terminal);
        self.surface_header_glass = with_alpha(self.surface_header_glass, frame);

        let (secondary_mix, tertiary_mix) = text_compensation(material, dark);
        self.text_secondary = deepen_text(self.text_secondary, secondary_mix, dark);
        self.text_tertiary = deepen_text(self.text_tertiary, tertiary_mix, dark);

        let ink = self.text_primary;
        self.border_hairline = with_alpha(ink, tokens::material::border::HAIRLINE);
        self.border_subtle = with_alpha(ink, tokens::material::border::SUBTLE);
        self.border_strong = with_alpha(ink, tokens::material::border::STRONG);
        self
    }

    /// 当前明暗对应的不透明画布基色（不含材质透明度），作为不透明浮层的合成底。
    fn opaque_canvas_base(&self) -> Hsla {
        let token = if self.is_dark {
            tokens::color::dark::SURFACE_CANVAS
        } else {
            tokens::color::light::SURFACE_CANVAS
        };
        solid_hsla(token)
    }

    /// 抽屉等浮层面板的完全不透明表面色。
    ///
    /// - `Solid` 材质下 `surface_sidebar` 本就不透明，原样返回，纯色抽屉零变化；
    /// - 毛玻璃材质下 `surface_sidebar` 带透明度，叠在主界面之上会透出下层文字与按钮；
    ///   这里把它合成到当前明暗的不透明画布基色上，得到 alpha = 1.0 的等效实色。
    ///
    /// 仅用于抽屉/浮层形态；宽屏并排停靠的侧栏与右栏纸面浮岛保持原有半透明材质。
    pub fn drawer_surface(self) -> Hsla {
        let surface = self.surface_sidebar;
        if surface.a >= 1.0 {
            return surface;
        }
        opaque_over(surface, self.opaque_canvas_base())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::palette::AccentPreset;

    /// 中灰壁纸（sRGB 0.5）作为最坏背景合成色。
    const WALLPAPER: (f32, f32, f32) = (0.5, 0.5, 0.5);

    fn opaque_rgb(color: Hsla) -> (f32, f32, f32) {
        let rgba = Hsla { a: 1.0, ..color }.to_rgb();
        (rgba.r, rgba.g, rgba.b)
    }

    fn composite_over_wallpaper(color: Hsla) -> (f32, f32, f32) {
        let rgba = color.to_rgb();
        let alpha = rgba.a.clamp(0.0, 1.0);
        (
            rgba.r * alpha + WALLPAPER.0 * (1.0 - alpha),
            rgba.g * alpha + WALLPAPER.1 * (1.0 - alpha),
            rgba.b * alpha + WALLPAPER.2 * (1.0 - alpha),
        )
    }

    fn channel_luminance(channel: f32) -> f32 {
        let c = channel.clamp(0.0, 1.0);
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance((r, g, b): (f32, f32, f32)) -> f32 {
        0.2126 * channel_luminance(r)
            + 0.7152 * channel_luminance(g)
            + 0.0722 * channel_luminance(b)
    }

    fn contrast_ratio(a: (f32, f32, f32), b: (f32, f32, f32)) -> f32 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    fn palette_for(material: SurfaceMaterial, dark: bool) -> Palette {
        let base = if dark {
            Palette::dark()
        } else {
            Palette::light()
        };
        base.with_material(material)
    }

    fn approx(a: f32, b: f32) {
        assert!(
            (a - b).abs() <= 1.0 / 512.0,
            "通道/透明度不符：actual={a}, expected={b}"
        );
    }

    #[test]
    fn over_material_formula_matches_reference_values() {
        approx(over_material(0.52, 0.22), 0.6256);
        approx(over_material(0.38, 0.22), 0.5164);
        approx(over_material(0.78, 0.42), 0.8724);
        approx(over_material(0.82, 0.42), 0.8956);
        assert_eq!(over_material(0.5, 0.0), 0.5);
        assert_eq!(over_material(1.0, 1.0), 1.0);
    }

    #[test]
    fn window_background_appearance_maps_every_material() {
        assert_eq!(
            window_background_appearance(SurfaceMaterial::Solid),
            WindowBackgroundAppearance::Opaque
        );
        #[cfg(target_os = "windows")]
        {
            assert_eq!(
                window_background_appearance(SurfaceMaterial::Mica),
                WindowBackgroundAppearance::MicaBackdrop
            );
            assert_eq!(
                window_background_appearance(SurfaceMaterial::MicaAlt),
                WindowBackgroundAppearance::MicaAltBackdrop
            );
        }
        #[cfg(not(target_os = "windows"))]
        {
            assert_eq!(
                window_background_appearance(SurfaceMaterial::Mica),
                WindowBackgroundAppearance::Blurred,
                "非 Windows 平台 Mica 必须降级为 Blurred，避免透明破洞"
            );
            assert_eq!(
                window_background_appearance(SurfaceMaterial::MicaAlt),
                WindowBackgroundAppearance::Blurred,
                "非 Windows 平台 Mica Alt 必须降级为 Blurred，避免透明破洞"
            );
        }
        assert_eq!(
            window_background_appearance(SurfaceMaterial::Acrylic),
            WindowBackgroundAppearance::Blurred
        );
    }

    #[test]
    fn solid_material_leaves_palette_channels_untouched() {
        assert_eq!(
            Palette::dark().with_material(SurfaceMaterial::Solid),
            Palette::dark()
        );
        assert_eq!(
            Palette::light().with_material(SurfaceMaterial::Solid),
            Palette::light()
        );
        for palette in [Palette::dark(), Palette::light()] {
            let solid = palette.with_material(SurfaceMaterial::Solid);
            assert_eq!(solid.surface_sidebar, palette.surface_sidebar);
            assert_eq!(solid.surface_canvas, palette.surface_canvas);
            assert_eq!(solid.border_subtle, palette.border_subtle);
            approx(solid.surface_sidebar.a, 1.0);
            approx(solid.surface_canvas.a, 1.0);
        }
    }

    #[test]
    fn mica_and_acrylic_apply_token_alpha_per_surface_group() {
        let dark_mica = palette_for(SurfaceMaterial::Mica, true);
        approx(dark_mica.surface_sidebar.a, 0.52);
        approx(dark_mica.surface_canvas.a, 0.78);
        approx(dark_mica.surface_card.a, 0.78);
        approx(dark_mica.surface_floating.a, 0.96);
        approx(dark_mica.surface_control.a, 0.98);
        approx(dark_mica.surface_terminal.a, 0.94);
        approx(dark_mica.border_hairline.a, 0.08);
        approx(dark_mica.border_subtle.a, 0.12);
        approx(dark_mica.border_strong.a, 0.18);

        let light_mica = palette_for(SurfaceMaterial::Mica, false);
        approx(light_mica.surface_sidebar.a, 0.60);
        approx(light_mica.surface_canvas.a, 0.82);
        approx(light_mica.surface_floating.a, 0.96);

        let dark_acrylic = palette_for(SurfaceMaterial::Acrylic, true);
        approx(dark_acrylic.surface_sidebar.a, 0.6256);
        approx(dark_acrylic.surface_canvas.a, 0.8724);
        approx(dark_acrylic.surface_floating.a, 0.9768);
        approx(dark_acrylic.surface_terminal.a, 0.9652);

        let light_acrylic = palette_for(SurfaceMaterial::Acrylic, false);
        approx(light_acrylic.surface_sidebar.a, 0.688);
        approx(light_acrylic.surface_canvas.a, 0.8956);
    }

    #[test]
    fn opaque_over_composites_channels_and_forces_full_alpha() {
        let backdrop = solid_hsla(tokens::color::dark::SURFACE_CANVAS);
        let surface = palette_for(SurfaceMaterial::Mica, true).surface_sidebar;
        let opaque = opaque_over(surface, backdrop);
        approx(opaque.a, 1.0);
        let fg = surface.to_rgb();
        let bg = backdrop.to_rgb();
        let out = opaque.to_rgb();
        approx(out.r, fg.r * fg.a + bg.r * (1.0 - fg.a));
        approx(out.g, fg.g * fg.a + bg.g * (1.0 - fg.a));
        approx(out.b, fg.b * fg.a + bg.b * (1.0 - fg.a));

        // 完全不透明前景原样保留。
        let solid_front = Hsla {
            a: 1.0,
            ..solid_hsla(tokens::color::dark::SURFACE_SIDEBAR)
        };
        let preserved = opaque_over(solid_front, backdrop);
        approx(preserved.a, 1.0);
        let expected = opaque_rgb(solid_front);
        let actual = opaque_rgb(preserved);
        approx(actual.0, expected.0);
        approx(actual.1, expected.1);
        approx(actual.2, expected.2);
    }

    /// 抽屉/浮层在全部毛玻璃材质与明暗下都必须得到完全不透明的等效实色，
    /// 且与 Solid 抽屉表面保持同一明度邻域：深色略向画布收拢、浅色略向亮底收拢。
    #[test]
    fn drawer_surface_is_opaque_for_glass_materials_and_tracks_solid_tone() {
        for dark in [true, false] {
            let solid = palette_for(SurfaceMaterial::Solid, dark);
            let solid_drawer = solid.drawer_surface();
            assert_eq!(
                solid_drawer, solid.surface_sidebar,
                "Solid 抽屉表面必须原样沿用 surface_sidebar"
            );
            assert!(
                (solid_drawer.a - 1.0).abs() <= 1.0 / 512.0,
                "Solid 抽屉表面必须不透明，实际 alpha={}",
                solid_drawer.a
            );
            let reference = opaque_rgb(solid_drawer);
            let reference_lum = relative_luminance(reference);
            for material in [
                SurfaceMaterial::Mica,
                SurfaceMaterial::MicaAlt,
                SurfaceMaterial::Acrylic,
            ] {
                let palette = palette_for(material, dark);
                let drawer = palette.drawer_surface();
                assert!(
                    (drawer.a - 1.0).abs() <= 1.0 / 512.0,
                    "{material:?} dark={dark} 抽屉表面必须完全不透明，实际 alpha={}",
                    drawer.a
                );
                let actual = opaque_rgb(drawer);
                let channel_gap = [
                    (actual.0 - reference.0).abs(),
                    (actual.1 - reference.1).abs(),
                    (actual.2 - reference.2).abs(),
                ];
                assert!(
                    channel_gap.iter().all(|gap| *gap <= 1.0 / 32.0),
                    "{material:?} dark={dark} 抽屉表面应与 Solid 明度邻域一致：actual={actual:?} solid={reference:?}"
                );
                let actual_lum = relative_luminance(actual);
                if dark {
                    assert!(
                        actual_lum <= reference_lum + 1e-6,
                        "{material:?} 深色抽屉表面不应比 Solid 更亮：{actual_lum} vs {reference_lum}"
                    );
                } else {
                    assert!(
                        actual_lum >= reference_lum - 1e-6,
                        "{material:?} 浅色抽屉表面不应比 Solid 更暗：{actual_lum} vs {reference_lum}"
                    );
                }
            }
        }
    }

    #[test]
    fn material_and_accent_compose_without_losing_custom_accent() {
        let ocean_dark = AccentPreset::Ocean.dark();
        let a = Palette::dark()
            .with_accent(ocean_dark)
            .with_material(SurfaceMaterial::MicaAlt);
        let b = Palette::dark()
            .with_material(SurfaceMaterial::MicaAlt)
            .with_accent(ocean_dark);
        assert_eq!(a, b, "材质与强调色派生字段互斥，组合顺序必须等价");
        assert_eq!(a.semantic_accent, ocean_dark);
        approx(a.surface_canvas.a, 0.80);
        assert_eq!(a.material, SurfaceMaterial::MicaAlt);

        // 从 Solid 切到 Acrylic 时强调色与派生色原样保留。
        let with_accent = Palette::dark().with_accent(ocean_dark);
        let glass = with_accent.with_material(SurfaceMaterial::Acrylic);
        assert_eq!(glass.semantic_accent, with_accent.semantic_accent);
        assert_eq!(glass.semantic_accent_soft, with_accent.semantic_accent_soft);
        assert_eq!(
            glass.interaction_selection,
            with_accent.interaction_selection
        );
    }

    /// 8 组 Material × Mode：对中灰壁纸合成后：
    /// - 主文字与次文字在全部 11 个表面（含外框 / 页头玻璃）≥ 4.5:1；
    /// - 三级文字在全部毛玻璃表面（6 组 × 11 表面）同样 ≥ 4.5:1；
    /// - Solid 三级文字保持静谧纸面指定原色板（不改色），其固有基线最低为 Light control 3.95、
    ///   Dark control 4.35，仍按既有 3.5 下限锁定（像素通道不变另由
    ///   `solid_material_leaves_palette_channels_untouched` 精确断言）。
    #[test]
    fn all_material_mode_pairs_keep_wcag_aa_text_contrast_over_mid_gray() {
        for material in SurfaceMaterial::ALL {
            for dark in [true, false] {
                let palette = palette_for(material, dark);
                let primary = opaque_rgb(palette.text_primary);
                let secondary = opaque_rgb(palette.text_secondary);
                let tertiary = opaque_rgb(palette.text_tertiary);
                let surfaces = [
                    ("inset", palette.surface_inset),
                    ("canvas", palette.surface_canvas),
                    ("sidebar", palette.surface_sidebar),
                    ("card", palette.surface_card),
                    ("card_muted", palette.surface_card_muted),
                    ("raised", palette.surface_raised),
                    ("composer", palette.surface_composer),
                    ("floating", palette.surface_floating),
                    ("control", palette.surface_control),
                    ("terminal", palette.surface_terminal),
                    ("header_glass", palette.surface_header_glass),
                ];
                for (name, surface) in surfaces {
                    let composite = composite_over_wallpaper(surface);
                    let primary_ratio = contrast_ratio(primary, composite);
                    assert!(
                        primary_ratio >= 4.5,
                        "{material:?} dark={dark} 表面 {name} 主文字对比度 {primary_ratio:.2} < 4.5"
                    );
                    let secondary_ratio = contrast_ratio(secondary, composite);
                    assert!(
                        secondary_ratio >= 4.5,
                        "{material:?} dark={dark} 表面 {name} 次文字对比度 {secondary_ratio:.2} < 4.5"
                    );
                    let tertiary_ratio = contrast_ratio(tertiary, composite);
                    let tertiary_floor = if material == SurfaceMaterial::Solid {
                        3.5
                    } else {
                        4.5
                    };
                    assert!(
                        tertiary_ratio >= tertiary_floor,
                        "{material:?} dark={dark} 表面 {name} 三级文字对比度 {tertiary_ratio:.2} < {tertiary_floor}"
                    );
                }
            }
        }
    }
}

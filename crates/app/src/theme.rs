//! Centralized spacing, radius, translucent palettes, and Departure Mono font loading.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Stroke, Visuals};

use crate::config::{AccentPreset, GradientTheme, ThemeMode};

/// Base 4px layout grid unit.
pub const BASE_GRID: f32 = 4.0;
/// 4px uniform gap between Essentials tiles and tab rows.
pub const SPACING_ITEM: f32 = 4.0;
/// 8px uniform vertical gap between major sidebar sections.
pub const SPACING_SECTION: f32 = 10.0;
/// 8px corner rounding on tabs, toolbar buttons, and inputs.
pub const CHROME_RADIUS: u8 = 8;
/// 10px corner rounding on modals, popovers, settings cards, and URL bar.
pub const MODAL_RADIUS: u8 = 10;
/// 10px corner rounding on the floating live viewport card (0px in fullscreen).
pub const VIEWPORT_CARD_RADIUS: u8 = 10;
/// 0px sharp corners for fullscreen edge-to-edge mode.
#[allow(dead_code)]
pub const VIEWPORT_RADIUS: u8 = 0;

pub const SIDEBAR_EXPANDED_WIDTH: f32 = 236.0;
pub const SIDEBAR_COLLAPSED_WIDTH: f32 = 54.0;
pub const SIDEBAR_PADDING: f32 = 10.0;

pub const NAV_ROW_HEIGHT: f32 = 28.0;
pub const TAB_STRIP_HEIGHT: f32 = 36.0;
pub const NAV_TOOLBAR_HEIGHT: f32 = 46.0;
pub const URL_PILL_HEIGHT: f32 = 34.0;
pub const BOOKMARKS_BAR_HEIGHT: f32 = 30.0;
#[allow(dead_code)]
pub const ICON_BUTTON_SIZE: f32 = 26.0;
pub const ESSENTIAL_HEIGHT: f32 = 42.0;
pub const TAB_ROW_HEIGHT: f32 = 34.0;
pub const FOOTER_HEIGHT: f32 = 36.0;

/// Responsive layout metrics for `Compact` / `Default` / `Comfortable` density tiers.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct LayoutMetrics {
    pub tab_strip_height: f32,
    pub nav_toolbar_height: f32,
    pub url_pill_height: f32,
    pub bookmarks_bar_height: f32,
    pub tab_row_height: f32,
    pub menu_row_height: f32,
    pub sidebar_collapsed_width: f32,
    pub sidebar_expanded_min_width: f32,
    pub sidebar_padding: f32,
    pub footer_height: f32,
    pub viewport_card_inset: i8,
}

impl LayoutMetrics {
    #[must_use]
    pub const fn for_density(density: crate::config::UiDensity) -> Self {
        match density {
            crate::config::UiDensity::Tight => Self {
                tab_strip_height: 30.0,
                nav_toolbar_height: 36.0,
                url_pill_height: 28.0,
                bookmarks_bar_height: 26.0,
                tab_row_height: 28.0,
                menu_row_height: 24.0,
                sidebar_collapsed_width: 40.0,
                sidebar_expanded_min_width: 152.0,
                sidebar_padding: 6.0,
                footer_height: 30.0,
                viewport_card_inset: 4,
            },
            crate::config::UiDensity::Normal => Self {
                tab_strip_height: TAB_STRIP_HEIGHT,
                nav_toolbar_height: NAV_TOOLBAR_HEIGHT,
                url_pill_height: URL_PILL_HEIGHT,
                bookmarks_bar_height: BOOKMARKS_BAR_HEIGHT,
                tab_row_height: TAB_ROW_HEIGHT,
                menu_row_height: 28.0,
                sidebar_collapsed_width: SIDEBAR_COLLAPSED_WIDTH,
                sidebar_expanded_min_width: 160.0,
                sidebar_padding: SIDEBAR_PADDING,
                footer_height: FOOTER_HEIGHT,
                viewport_card_inset: 8,
            },
            crate::config::UiDensity::Relaxed => Self {
                tab_strip_height: 40.0,
                nav_toolbar_height: 48.0,
                url_pill_height: 36.0,
                bookmarks_bar_height: 34.0,
                tab_row_height: 38.0,
                menu_row_height: 32.0,
                sidebar_collapsed_width: 58.0,
                sidebar_expanded_min_width: 176.0,
                sidebar_padding: 12.0,
                footer_height: 40.0,
                viewport_card_inset: 10,
            },
        }
    }

    #[allow(dead_code)]
    #[must_use]
    pub const fn for_compact(compact: bool) -> Self {
        if compact {
            Self::for_density(crate::config::UiDensity::Tight)
        } else {
            Self::for_density(crate::config::UiDensity::Normal)
        }
    }
}

/// Color palette for a given `ThemeMode` (translucent ~75% alpha dark chrome for compositor blur).
#[derive(Copy, Clone, Debug)]
pub struct Palette {
    pub is_dark: bool,
    /// Premultiplied RGBA clear color for the `wgpu` swapchain backbuffer.
    pub clear_rgba: [f32; 4],
    pub sidebar_bg: Color32,
    pub viewport_bg: Color32,
    pub popover_bg: Color32,
    pub surface_elevated: Color32,
    pub surface_hover: Color32,
    pub surface_active: Color32,
    pub border: Color32,
    pub border_contrast: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_discarded: Color32,
    pub accent: Color32,
    pub danger: Color32,
}

impl Palette {
    /// Returns the palette for `mode` and `accent`.
    #[must_use]
    pub fn for_mode(mode: ThemeMode, accent_preset: AccentPreset) -> Self {
        Self::for_mode_with_custom(mode, accent_preset, "#5E9BFF")
    }

    /// Returns the palette for `mode`, `accent`, and optional custom hex color.
    #[must_use]
    pub fn for_mode_with_custom(
        mode: ThemeMode,
        accent_preset: AccentPreset,
        custom_hex: &str,
    ) -> Self {
        let is_dark = mode != ThemeMode::Light;
        let [ar, ag, ab] = accent_preset.rgb(is_dark, custom_hex);
        let accent = Color32::from_rgb(ar, ag, ab);
        match mode {
            ThemeMode::PureBlack => Self {
                is_dark: true,
                clear_rgba: [0.06, 0.05, 0.06, 0.94],
                sidebar_bg: Color32::TRANSPARENT,
                viewport_bg: Color32::TRANSPARENT,
                popover_bg: Color32::from_rgba_unmultiplied(0x1C, 0x1A, 0x1E, 245),
                surface_elevated: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 24),
                surface_hover: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 32),
                surface_active: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 40),
                border: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 22),
                border_contrast: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 48),
                text_primary: Color32::from_rgba_unmultiplied(0xF6, 0xF4, 0xF2, 242),
                text_secondary: Color32::from_rgba_unmultiplied(0xE2, 0xDC, 0xD8, 200),
                text_discarded: Color32::from_rgba_unmultiplied(0xC8, 0xC2, 0xBE, 155),
                accent,
                danger: Color32::from_rgb(0xFF, 0x5C, 0x5C),
            },
            ThemeMode::Dark => Self {
                is_dark: true,
                clear_rgba: [0.08, 0.08, 0.10, 0.94],
                sidebar_bg: Color32::TRANSPARENT,
                viewport_bg: Color32::TRANSPARENT,
                popover_bg: Color32::from_rgba_unmultiplied(0x20, 0x1E, 0x24, 245),
                surface_elevated: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 24),
                surface_hover: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 32),
                surface_active: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 40),
                border: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 22),
                border_contrast: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 48),
                text_primary: Color32::from_rgba_unmultiplied(0xF6, 0xF4, 0xF2, 242),
                text_secondary: Color32::from_rgba_unmultiplied(0xE2, 0xDC, 0xD8, 200),
                text_discarded: Color32::from_rgba_unmultiplied(0xC8, 0xC2, 0xBE, 155),
                accent,
                danger: Color32::from_rgb(0xFF, 0x5C, 0x5C),
            },
            ThemeMode::Light => Self {
                is_dark: false,
                clear_rgba: [245.0 / 255.0, 245.0 / 255.0, 247.0 / 255.0, 1.0],
                sidebar_bg: Color32::from_rgb(0xF5, 0xF5, 0xF7),
                viewport_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                popover_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                surface_elevated: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                surface_hover: Color32::from_rgb(0xEA, 0xEA, 0xEF),
                surface_active: Color32::from_rgb(0xE0, 0xE0, 0xE6),
                border: Color32::from_rgb(0xDC, 0xDC, 0xE2),
                border_contrast: Color32::from_rgb(0xC4, 0xC4, 0xCC),
                text_primary: Color32::from_rgb(0x18, 0x18, 0x1B),
                text_secondary: Color32::from_rgb(0x62, 0x62, 0x6B),
                text_discarded: Color32::from_rgb(0x8E, 0x8E, 0x98),
                accent,
                danger: Color32::from_rgb(0xDC, 0x26, 0x26),
            },
        }
    }

    /// Returns the effective palette for `config`, applying any loaded Firefox Color theme from `ctx`
    /// or harmonizing menu/popover surfaces and default accent with the active `GradientTheme`.
    #[must_use]
    pub fn for_ctx(ctx: &egui::Context, config: &crate::config::UiConfig) -> Self {
        let base =
            Self::for_mode_with_custom(config.theme, config.accent, &config.custom_accent_hex)
                .with_blur(config.window_blur)
                .with_opacity(config.chrome_opacity_pct);
        if let Some(fx) = ctx.data(|d| {
            d.get_temp::<std::sync::Arc<crate::fx_theme::FxTheme>>(egui::Id::unique(
                "active_fx_theme",
            ))
        }) {
            // Allow the Firefox Color / header overlay to layer cleanly over Dynamic/Adaptive
            // gradients and built-in themes when adaptive_gradient is enabled.
            if !config.adaptive_gradient {
                return fx.apply_to_palette(base);
            }
        }
        if config.adaptive_gradient {
            if let Some(rgb) =
                ctx.data(|d| d.get_temp::<[u8; 3]>(egui::Id::unique("adaptive_current_rgb")))
            {
                let mut pal = base;
                let alpha = pal.popover_bg.a();
                pal.popover_bg = Color32::from_rgba_unmultiplied(
                    rgb[0].saturating_add(10),
                    rgb[1].saturating_add(10),
                    rgb[2].saturating_add(12),
                    alpha,
                );
                if config.accent == AccentPreset::Blue {
                    let (h, s, _) = rgb_to_hsl(rgb[0], rgb[1], rgb[2]);
                    let (ar, ag, ab) = hsl_to_rgb(h, (s * 1.45).clamp(0.38, 0.78), 0.68);
                    pal.accent = Color32::from_rgb(ar, ag, ab);
                }
                return pal;
            }
        }
        if base.is_dark {
            return base.with_gradient(config.gradient_theme, config.accent);
        }
        base
    }

    /// Tints popover menus and (when using `AccentPreset::Default`) the accent color
    /// to harmonize with the active Zen `GradientTheme`.
    #[must_use]
    pub fn with_gradient(mut self, gradient: GradientTheme, preset: AccentPreset) -> Self {
        let (pop, acc) = match gradient {
            GradientTheme::WarmDusk => ([0x2B, 0x20, 0x1D], [0xE8, 0x9B, 0x6E]),
            GradientTheme::SlateLavender => ([0x3C, 0x37, 0x48], [0xB8, 0xA8, 0xEA]),
            GradientTheme::NordFrost => ([0x21, 0x29, 0x36], [0x7C, 0xB0, 0xF0]),
            GradientTheme::Moss => ([0x20, 0x2B, 0x25], [0x7E, 0xC9, 0xA6]),
            GradientTheme::Rosewood => ([0x2E, 0x1E, 0x26], [0xE5, 0x94, 0xAE]),
            GradientTheme::Obsidian => ([0x18, 0x19, 0x1F], [0x6E, 0xA8, 0xFE]),
            GradientTheme::None => return self,
        };
        let alpha = self.popover_bg.a();
        self.popover_bg = Color32::from_rgba_unmultiplied(pop[0], pop[1], pop[2], alpha);
        if preset == AccentPreset::Blue {
            self.accent = Color32::from_rgb(acc[0], acc[1], acc[2]);
        }
        self
    }

    /// Applies user-configured chrome opacity (`50..=100%`) while keeping text/icons crisp.
    #[must_use]
    pub fn with_opacity(mut self, opacity_pct: u8) -> Self {
        let pct = opacity_pct.clamp(50, 100) as f32 / 100.0;
        self.clear_rgba[3] = (self.clear_rgba[3] * pct).clamp(0.45, 1.0);
        let pop_a = (self.popover_bg.a() as f32 * pct)
            .clamp(165.0, 255.0)
            .round() as u8;
        self.popover_bg = Color32::from_rgba_unmultiplied(
            self.popover_bg.r(),
            self.popover_bg.g(),
            self.popover_bg.b(),
            pop_a,
        );
        self
    }

    /// Returns an opaque variant when `enabled` is `false`, or preserves translucency when `true`.
    #[must_use]
    pub fn with_blur(mut self, enabled: bool) -> Self {
        if enabled || !self.is_dark {
            return self;
        }
        let a = self.clear_rgba[3].max(0.001);
        let r = (self.clear_rgba[0] / a).clamp(0.0, 1.0);
        let g = (self.clear_rgba[1] / a).clamp(0.0, 1.0);
        let b = (self.clear_rgba[2] / a).clamp(0.0, 1.0);
        self.clear_rgba = [r, g, b, 1.0];
        let base = Color32::from_rgb(
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8,
        );
        self.sidebar_bg = base;
        self.viewport_bg = base;
        self.popover_bg = Color32::from_rgb(
            self.popover_bg.r(),
            self.popover_bg.g(),
            self.popover_bg.b(),
        );
        self.surface_elevated = Color32::from_rgb(
            self.surface_elevated.r(),
            self.surface_elevated.g(),
            self.surface_elevated.b(),
        );
        self.surface_hover = Color32::from_rgb(
            self.surface_hover.r(),
            self.surface_hover.g(),
            self.surface_hover.b(),
        );
        self.surface_active = Color32::from_rgb(
            self.surface_active.r(),
            self.surface_active.g(),
            self.surface_active.b(),
        );
        self
    }
}

/// Converts an RGB color (`0..=255`) to HSL (`h` in `0..360`, `s`/`l` in `0..=1`).
#[allow(dead_code)]
#[must_use]
pub fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let l = (max + min) * 0.5;
    if (max - min).abs() < 1e-5 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if (max - rf).abs() < 1e-5 {
        ((gf - bf) / d + if gf < bf { 6.0 } else { 0.0 }) * 60.0
    } else if (max - gf).abs() < 1e-5 {
        ((bf - rf) / d + 2.0) * 60.0
    } else {
        ((rf - gf) / d + 4.0) * 60.0
    };
    (h, s, l)
}

/// Clamps a sampled page RGB color into a legible chrome background range for dark/light mode.
#[allow(dead_code)]
#[must_use]
pub fn clamp_adaptive_rgb(rgb: [u8; 3], is_dark: bool) -> [f32; 3] {
    let (h, s, l) = rgb_to_hsl(rgb[0], rgb[1], rgb[2]);
    let cs = s.min(0.46);
    let cl = if is_dark {
        (0.11 + l * 0.19).clamp(0.11, 0.27)
    } else {
        (0.84 + l * 0.10).clamp(0.84, 0.94)
    };
    let (r, g, b) = hsl_to_rgb(h, cs, cl);
    [r as f32, g as f32, b as f32]
}

/// Paints a smooth 3×3 adaptive gradient mesh using interpolated RGB floats.
pub fn paint_adaptive_gradient(ctx: &egui::Context, grid_rgb: &[[f32; 3]; 9], alpha_override: u8) {
    let rect = ctx.content_rect();
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let xs = [rect.left(), rect.center().x, rect.right()];
    let ys = [rect.top(), rect.center().y, rect.bottom()];
    let mut mesh = egui::Mesh::default();
    for (row, &y) in ys.iter().enumerate() {
        for (col, &x) in xs.iter().enumerate() {
            let rgb = grid_rgb[row * 3 + col];
            mesh.colored_vertex(
                egui::pos2(x, y),
                Color32::from_rgba_unmultiplied(
                    rgb[0].clamp(0.0, 255.0).round() as u8,
                    rgb[1].clamp(0.0, 255.0).round() as u8,
                    rgb[2].clamp(0.0, 255.0).round() as u8,
                    alpha_override,
                ),
            );
        }
    }
    for row in 0..2u32 {
        for col in 0..2u32 {
            let i = row * 3 + col;
            mesh.add_triangle(i, i + 1, i + 4);
            mesh.add_triangle(i, i + 4, i + 3);
        }
    }
    ctx.layer_painter(egui::LayerId::background()).add(mesh);
}

/// Converts an HSL color (`h` in `0..360`, `s`/`l` in `0..=1`) to RGB.
#[must_use]
pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h.rem_euclid(2.0) - 1.0).abs());
    let (r1, g1, b1) = if h < 1.0 {
        (c, x, 0.0)
    } else if h < 2.0 {
        (x, c, 0.0)
    } else if h < 3.0 {
        (0.0, c, x)
    } else if h < 4.0 {
        (0.0, x, c)
    } else if h < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = l - c * 0.5;
    (
        ((r1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((g1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
        ((b1 + m).clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

/// Maps a normalized pad coordinate `(u, v)` in `0..=1` to a dot preview color.
#[must_use]
pub fn dot_preview_color(u: f32, v: f32) -> Color32 {
    let dx = u - 0.5;
    let dy = v - 0.5;
    let angle = dy.atan2(dx).to_degrees() + 180.0;
    let dist = (dx * dx + dy * dy).sqrt().mul_add(2.0, 0.0).clamp(0.0, 1.0);
    let sat = (0.35 + dist * 0.58).clamp(0.0, 1.0);
    let light = (0.68 - dist * 0.10).clamp(0.45, 0.78);
    let (r, g, b) = hsl_to_rgb(angle, sat, light);
    Color32::from_rgb(r, g, b)
}

/// Maps a normalized pad coordinate `(u, v)` to a chrome gradient background color scaled by intensity.
#[must_use]
pub fn dot_chrome_color(u: f32, v: f32, intensity_pct: u8, is_dark: bool, alpha: u8) -> Color32 {
    let dx = u - 0.5;
    let dy = v - 0.5;
    let angle = dy.atan2(dx).to_degrees() + 180.0;
    let dist = (dx * dx + dy * dy).sqrt().mul_add(2.0, 0.0).clamp(0.0, 1.0);
    let t = (intensity_pct as f32 / 100.0).clamp(0.0, 1.0);
    let sat = (0.10 + dist * 0.48) * (0.25 + t * 0.75);
    let light = if is_dark {
        0.10 + t * 0.24 - dist * 0.04
    } else {
        0.92 - t * 0.18
    };
    let (r, g, b) = hsl_to_rgb(angle, sat, light);
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

/// Paints either the user's custom multi-dot gradient mesh or the preset 3×3 `GradientTheme` mesh.
pub fn paint_zen_gradient_with_custom(
    ctx: &egui::Context,
    gradient: GradientTheme,
    custom: &crate::config::CustomGradient,
    is_dark: bool,
    alpha_override: u8,
) {
    if custom.enabled && !custom.dots.is_empty() {
        let rect = ctx.content_rect();
        if rect.width() < 2.0 || rect.height() < 2.0 {
            return;
        }
        const GRID_N: usize = 5;
        type GradCacheKey = (Vec<[u16; 2]>, u16, u8, bool, u8);
        let cache_id = egui::Id::unique("shizu_custom_grad_cache");
        let cached_colors = ctx
            .data(|d| d.get_temp::<(GradCacheKey, [Color32; GRID_N * GRID_N])>(cache_id))
            .filter(|(k, _)| {
                k.0 == custom.dots
                    && k.1 == custom.angle_deg
                    && k.2 == custom.intensity_pct
                    && k.3 == is_dark
                    && k.4 == alpha_override
            })
            .map(|(_, c)| c);

        let colors = cached_colors.unwrap_or_else(|| {
            let rad = (custom.angle_deg as f32).to_radians();
            let (sin_a, cos_a) = rad.sin_cos();

            let dot_colors: Vec<(f32, f32, [f32; 3])> = custom
                .dots
                .iter()
                .map(|&[ix, iy]| {
                    let u = (ix as f32 / 1000.0).clamp(0.0, 1.0);
                    let v = (iy as f32 / 1000.0).clamp(0.0, 1.0);
                    let col = dot_chrome_color(u, v, custom.intensity_pct, is_dark, alpha_override);
                    let rx = (u - 0.5) * cos_a - (v - 0.5) * sin_a + 0.5;
                    let ry = (u - 0.5) * sin_a + (v - 0.5) * cos_a + 0.5;
                    (rx, ry, [col.r() as f32, col.g() as f32, col.b() as f32])
                })
                .collect();

            let mut arr = [Color32::TRANSPARENT; GRID_N * GRID_N];
            for row in 0..GRID_N {
                let gy = row as f32 / (GRID_N - 1) as f32;
                for col in 0..GRID_N {
                    let gx = col as f32 / (GRID_N - 1) as f32;
                    let mut wsum = 0.0f32;
                    let mut rgb = [0.0f32; 3];
                    for &(du, dv, dc) in &dot_colors {
                        let dx = gx - du;
                        let dy = gy - dv;
                        let w = 1.0 / (dx * dx + dy * dy + 0.08);
                        wsum += w;
                        rgb[0] += dc[0] * w;
                        rgb[1] += dc[1] * w;
                        rgb[2] += dc[2] * w;
                    }
                    arr[row * GRID_N + col] = Color32::from_rgba_unmultiplied(
                        (rgb[0] / wsum).clamp(0.0, 255.0).round() as u8,
                        (rgb[1] / wsum).clamp(0.0, 255.0).round() as u8,
                        (rgb[2] / wsum).clamp(0.0, 255.0).round() as u8,
                        alpha_override,
                    );
                }
            }
            let key = (
                custom.dots.clone(),
                custom.angle_deg,
                custom.intensity_pct,
                is_dark,
                alpha_override,
            );
            ctx.data_mut(|d| d.insert_temp(cache_id, (key, arr)));
            arr
        });

        let mut mesh = egui::Mesh::default();
        for row in 0..GRID_N {
            let y = rect.top() + (row as f32 / (GRID_N - 1) as f32) * rect.height();
            for col in 0..GRID_N {
                let x = rect.left() + (col as f32 / (GRID_N - 1) as f32) * rect.width();
                mesh.colored_vertex(egui::pos2(x, y), colors[row * GRID_N + col]);
            }
        }
        for row in 0..(GRID_N - 1) as u32 {
            for col in 0..(GRID_N - 1) as u32 {
                let i = row * GRID_N as u32 + col;
                mesh.add_triangle(i, i + 1, i + 1 + GRID_N as u32);
                mesh.add_triangle(i, i + 1 + GRID_N as u32, i + GRID_N as u32);
            }
        }
        ctx.layer_painter(egui::LayerId::background()).add(mesh);
        return;
    }

    paint_zen_gradient(ctx, gradient, alpha_override);
}

/// Paints a silky Zen-style 3×3 vertex-colored gradient mesh across the full window.
/// Zero texture allocation, zero blur dependency, and zero idle CPU/GPU cost.
pub fn paint_zen_gradient(ctx: &egui::Context, gradient: GradientTheme, alpha_override: u8) {
    if gradient == GradientTheme::None {
        return;
    }
    let rect = ctx.content_rect();
    if rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let c = |r: u8, g: u8, b: u8| Color32::from_rgba_unmultiplied(r, g, b, alpha_override);
    let grid: [[Color32; 3]; 3] = match gradient {
        GradientTheme::WarmDusk => [
            [
                c(0x4F, 0x45, 0x4C),
                c(0x52, 0x50, 0x62),
                c(0x47, 0x49, 0x5C),
            ],
            [
                c(0x5B, 0x3C, 0x30),
                c(0x70, 0x4A, 0x37),
                c(0x4F, 0x3E, 0x39),
            ],
            [
                c(0x31, 0x22, 0x21),
                c(0x3F, 0x2F, 0x2A),
                c(0x28, 0x24, 0x27),
            ],
        ],
        GradientTheme::SlateLavender => [
            [
                c(0x76, 0x6E, 0x88),
                c(0x6D, 0x68, 0x80),
                c(0x66, 0x62, 0x7A),
            ],
            [
                c(0x6A, 0x64, 0x7A),
                c(0x78, 0x71, 0x89),
                c(0x62, 0x5D, 0x73),
            ],
            [
                c(0x55, 0x50, 0x65),
                c(0x5C, 0x56, 0x6B),
                c(0x4D, 0x48, 0x5B),
            ],
        ],
        GradientTheme::NordFrost => [
            [
                c(0x3F, 0x4D, 0x63),
                c(0x33, 0x3F, 0x52),
                c(0x27, 0x32, 0x43),
            ],
            [
                c(0x2E, 0x39, 0x4A),
                c(0x37, 0x45, 0x5A),
                c(0x23, 0x2D, 0x3C),
            ],
            [
                c(0x1D, 0x24, 0x30),
                c(0x24, 0x2D, 0x3B),
                c(0x18, 0x1E, 0x28),
            ],
        ],
        GradientTheme::Moss => [
            [
                c(0x42, 0x53, 0x49),
                c(0x35, 0x45, 0x3D),
                c(0x2A, 0x37, 0x31),
            ],
            [
                c(0x31, 0x40, 0x38),
                c(0x3B, 0x4B, 0x42),
                c(0x26, 0x32, 0x2C),
            ],
            [
                c(0x1E, 0x27, 0x23),
                c(0x25, 0x30, 0x2B),
                c(0x19, 0x21, 0x1D),
            ],
        ],
        GradientTheme::Rosewood => [
            [
                c(0x62, 0x42, 0x4D),
                c(0x50, 0x37, 0x43),
                c(0x3E, 0x2D, 0x38),
            ],
            [
                c(0x4C, 0x30, 0x3B),
                c(0x5A, 0x3A, 0x45),
                c(0x36, 0x25, 0x2E),
            ],
            [
                c(0x29, 0x1B, 0x21),
                c(0x32, 0x22, 0x29),
                c(0x22, 0x17, 0x1D),
            ],
        ],
        GradientTheme::Obsidian => [
            [
                c(0x26, 0x27, 0x30),
                c(0x1F, 0x20, 0x27),
                c(0x19, 0x1A, 0x20),
            ],
            [
                c(0x1C, 0x1D, 0x24),
                c(0x22, 0x23, 0x2B),
                c(0x16, 0x17, 0x1C),
            ],
            [
                c(0x11, 0x12, 0x16),
                c(0x14, 0x15, 0x1A),
                c(0x0E, 0x0F, 0x13),
            ],
        ],
        GradientTheme::None => unreachable!(),
    };

    let xs = [rect.left(), rect.center().x, rect.right()];
    let ys = [rect.top(), rect.center().y, rect.bottom()];
    let mut mesh = egui::Mesh::default();
    for (row, &y) in ys.iter().enumerate() {
        for (col, &x) in xs.iter().enumerate() {
            mesh.colored_vertex(egui::pos2(x, y), grid[row][col]);
        }
    }
    for row in 0..2u32 {
        for col in 0..2u32 {
            let i = row * 3 + col;
            mesh.add_triangle(i, i + 1, i + 4);
            mesh.add_triangle(i, i + 4, i + 3);
        }
    }

    let painter = ctx.layer_painter(egui::LayerId::background());
    painter.add(mesh);
}

/// Applies `egui` visuals for `mode` and `accent` with 90ms finite transitions.
pub fn apply_theme(ctx: &egui::Context, mode: ThemeMode, accent: AccentPreset) {
    let p = Palette::for_mode(mode, accent);
    let mut visuals = if p.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    let radius = CornerRadius::same(CHROME_RADIUS);
    visuals.window_corner_radius = radius;
    visuals.menu_corner_radius = radius;
    visuals.window_fill = p.popover_bg;
    visuals.panel_fill = p.sidebar_bg;
    visuals.extreme_bg_color = p.surface_elevated;
    visuals.faint_bg_color = p.surface_hover;
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.override_text_color = Some(p.text_primary);

    visuals.widgets.noninteractive.bg_fill = p.sidebar_bg;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = radius;

    visuals.widgets.inactive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.corner_radius = radius;

    visuals.widgets.hovered.bg_fill = p.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = p.surface_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.hovered.corner_radius = radius;

    visuals.widgets.active.bg_fill = p.surface_active;
    visuals.widgets.active.weak_bg_fill = p.surface_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.border_contrast);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.active.corner_radius = radius;

    visuals.selection.bg_fill = p.surface_active;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);

    let egui_theme = if p.is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(egui_theme);
    ctx.style_mut_of(egui_theme, |style| {
        style.visuals = visuals;
        style.animation_time = 0.13;
        style.spacing.item_spacing = egui::vec2(BASE_GRID, BASE_GRID);
        let mut scroll = egui::style::ScrollStyle::floating();
        scroll.floating_width = 3.0;
        scroll.floating_allocated_width = 0.0;
        scroll.bar_outer_margin = 2.0;
        scroll.dormant_background_opacity = 0.0;
        scroll.dormant_handle_opacity = 0.0;
        scroll.active_handle_opacity = 0.45;
        scroll.interact_handle_opacity = 0.78;
        style.spacing.scroll = scroll;
    });
}

/// Scales a corner radius proportionally from `base_rounding` (`0..=16px`), clamped safely.
#[allow(dead_code)]
#[must_use]
pub fn scaled_radius(base_rounding: u8, factor: f32) -> u8 {
    ((base_rounding.clamp(0, 16) as f32) * factor)
        .round()
        .clamp(0.0, 16.0) as u8
}

/// Applies the user's UI font family and size (`11..=16px`) live to `egui::Context`.
pub fn apply_ui_font_scale(
    ctx: &egui::Context,
    family: crate::config::UiFontFamily,
    font_size_px: u8,
) {
    let base = font_size_px.clamp(11, 16) as f32;
    let fam = match family {
        crate::config::UiFontFamily::DepartureMono | crate::config::UiFontFamily::Monospace => {
            FontFamily::Monospace
        }
        crate::config::UiFontFamily::SystemDefault | crate::config::UiFontFamily::SansSerif => {
            FontFamily::Proportional
        }
    };
    ctx.all_styles_mut(|style| {
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::new(base, fam.clone()));
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::new((base - 0.5).max(10.5), fam.clone()),
        );
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::new((base - 2.0).max(9.5), fam.clone()),
        );
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::new(base + 5.0, fam.clone()),
        );
    });
}

/// Pure testable step helper for the omnibox accent-colored loading bar.
/// Returns `(next_progress, next_opacity, still_animating)`.
#[must_use]
pub fn step_loading_bar(
    current_progress: f32,
    target_progress: f32,
    is_loading: bool,
    current_opacity: f32,
    dt_secs: f32,
) -> (f32, f32, bool) {
    let dt = dt_secs.clamp(0.0, 0.1);
    if is_loading {
        let tgt = target_progress.clamp(0.18, 0.92);
        let prog_alpha = (dt / 0.12).clamp(0.0, 1.0);
        let next_prog = (current_progress + (tgt - current_progress) * prog_alpha).clamp(0.0, 1.0);
        let next_op = (current_opacity + dt / 0.10).clamp(0.0, 1.0);
        let animating = (tgt - next_prog).abs() > 0.004 || next_op < 0.995;
        (next_prog, next_op, animating)
    } else if current_opacity > 0.005 {
        let prog_alpha = (dt / 0.10).clamp(0.0, 1.0);
        let next_prog = (current_progress + (1.0 - current_progress) * prog_alpha).clamp(0.0, 1.0);
        let next_op = (current_opacity - dt / 0.16).clamp(0.0, 1.0);
        let settled = next_op <= 0.005;
        (
            if settled { 0.0 } else { next_prog },
            if settled { 0.0 } else { next_op },
            !settled,
        )
    } else {
        (0.0, 0.0, false)
    }
}

/// Cubic ease-out (`0.0..=1.0` -> `0.0..=1.0`).
#[must_use]
pub fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

/// Linearly interpolates between two `Color32` values (`t` clamped to `0.0..=1.0`).
#[must_use]
pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    Color32::from_rgba_unmultiplied(
        (a.r() as f32 * inv + b.r() as f32 * t).round() as u8,
        (a.g() as f32 * inv + b.g() as f32 * t).round() as u8,
        (a.b() as f32 * inv + b.b() as f32 * t).round() as u8,
        (a.a() as f32 * inv + b.a() as f32 * t).round() as u8,
    )
}

/// Loads the OS default UI sans-serif and monospace fonts first (via GNOME `gsettings` / `fc-match`),
/// safely skipping variable CFF2 `.otf` fonts unsupported by `egui`, with static `.ttf` fallbacks.
pub fn load_fonts(ctx: &egui::Context) {
    let _ = load_fonts_for_family(ctx, crate::config::UiFontFamily::SystemDefault);
}

/// Rebuilds `egui::FontDefinitions` for the selected `UiFontFamily` while preserving
/// the vendored `Phosphor.ttf` icon font and fallback fonts. Returns a short warning string
/// when a requested font cannot be located on disk (falls back safely without panicking).
pub fn load_fonts_for_family(
    ctx: &egui::Context,
    family: crate::config::UiFontFamily,
) -> Option<String> {
    let fallback_sans = read_first_existing(&[
        "crates/app/assets/fonts/Inter-Regular.ttf",
        "assets/fonts/Inter-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/google-noto-vf/NotoSans[wght].ttf",
        "/usr/share/fonts/inter/InterVariable.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
        "C:\\Windows\\Fonts\\arial.ttf",
    ]);

    let fallback_mono = read_first_existing(&[
        "crates/app/assets/fonts/JetBrainsMono-Regular.ttf",
        "assets/fonts/JetBrainsMono-Regular.ttf",
        "/usr/share/fonts/liberation-mono-fonts/LiberationMono-Regular.ttf",
        "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
        "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono.ttf",
        "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/google-noto-vf/NotoSansMono[wght].ttf",
        "C:\\Windows\\Fonts\\consola.ttf",
    ]);

    let os_sans =
        read_gnome_interface_font("font-name").or_else(|| read_fc_match_font("sans-serif"));
    let os_mono = read_gnome_interface_font("monospace-font-name")
        .or_else(|| read_fc_match_font("monospace"));
    let departure = find_departure_mono_bytes();

    let mut warning: Option<String> = None;
    let primary_sans = match family {
        crate::config::UiFontFamily::SystemDefault => os_sans
            .clone()
            .or_else(|| fallback_sans.clone())
            .or_else(|| departure.clone()),
        crate::config::UiFontFamily::SansSerif => read_fc_match_font("sans-serif")
            .or_else(|| fallback_sans.clone())
            .or_else(|| departure.clone()),
        crate::config::UiFontFamily::Monospace => {
            let m = os_mono.clone().or_else(|| fallback_mono.clone());
            if m.is_none() {
                warning = Some("Monospace font not found; using fallback font.".to_owned());
            }
            m.or_else(|| departure.clone())
                .or_else(|| fallback_sans.clone())
        }
        crate::config::UiFontFamily::DepartureMono => {
            let d = departure
                .clone()
                .or_else(|| read_fc_match_font("Departure Mono"));
            if d.is_none() {
                warning = Some("Departure Mono not found on disk; using fallback font.".to_owned());
            }
            d.or_else(|| os_mono.clone())
                .or_else(|| fallback_mono.clone())
                .or_else(|| fallback_sans.clone())
        }
    };
    let primary_mono = os_mono.or(fallback_mono).or(departure);

    load_font_bytes(ctx, primary_sans, primary_mono);
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::unique("ui_font_warning"), warning.clone());
    });
    warning
}

/// Registers explicit sans and mono font byte slices with `egui` (`default_fonts` off).
pub fn load_font_bytes(ctx: &egui::Context, sans: Option<Vec<u8>>, mono: Option<Vec<u8>>) {
    let mut defs = FontDefinitions::empty();

    if let Some(bytes) = sans {
        defs.font_data
            .insert("ui_sans".to_owned(), Arc::new(FontData::from_owned(bytes)));
        defs.families
            .entry(FontFamily::Proportional)
            .or_default()
            .push("ui_sans".to_owned());
    }

    if let Some(bytes) = mono {
        defs.font_data
            .insert("ui_mono".to_owned(), Arc::new(FontData::from_owned(bytes)));
        defs.families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("ui_mono".to_owned());
        if !defs.font_data.contains_key("ui_sans") {
            defs.families
                .entry(FontFamily::Proportional)
                .or_default()
                .push("ui_mono".to_owned());
        }
    } else if defs.font_data.contains_key("ui_sans") {
        defs.families
            .entry(FontFamily::Monospace)
            .or_default()
            .push("ui_sans".to_owned());
    }

    // Register vendored static Phosphor.ttf in its own dedicated family.
    let phosphor_bytes = include_bytes!("../assets/fonts/Phosphor.ttf").to_vec();
    defs.font_data.insert(
        crate::ui::icons::PHOSPHOR_FAMILY.to_owned(),
        Arc::new(FontData::from_owned(phosphor_bytes)),
    );
    defs.families
        .entry(FontFamily::Name(crate::ui::icons::PHOSPHOR_FAMILY.into()))
        .or_default()
        .push(crate::ui::icons::PHOSPHOR_FAMILY.to_owned());

    ctx.set_fonts(defs);
}

fn find_departure_mono_bytes() -> Option<Vec<u8>> {
    let mut search_roots = vec![
        PathBuf::from("crates/app/assets/fonts"),
        PathBuf::from("assets/fonts"),
        PathBuf::from("/usr/share/fonts"),
        PathBuf::from("C:\\Windows\\Fonts"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        search_roots.insert(2, PathBuf::from(home).join(".local/share/fonts"));
    }
    if let Some(local_app_data) = std::env::var_os("LOCALAPPDATA") {
        search_roots.push(PathBuf::from(local_app_data).join("Microsoft/Windows/Fonts"));
    }

    // Prefer Nerd Font variant first, then standard DepartureMono Regular.
    for prefer_nerd in [true, false] {
        for root in &search_roots {
            if let Some(path) = find_font_recursive(root, 3, prefer_nerd) {
                if let Ok(bytes) = std::fs::read(path) {
                    return Some(bytes);
                }
            }
        }
    }
    None
}

fn find_font_recursive(dir: &Path, depth: u8, prefer_nerd: bool) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth > 0 {
                if let Some(found) = find_font_recursive(&path, depth - 1, prefer_nerd) {
                    return Some(found);
                }
            }
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let is_font = lower.ends_with(".otf") || lower.ends_with(".ttf");
        if !is_font || !lower.contains("departuremono") {
            continue;
        }
        if prefer_nerd && !lower.contains("nerd") {
            continue;
        }
        return Some(path);
    }
    None
}

fn read_first_existing(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|p| std::fs::read(p).ok())
}

/// Returns `true` if `bytes` is a variable CFF2 OpenType font (`OTTO` + `fvar`),
/// which `egui 0.38.1` renders as `.notdef` tofu boxes.
fn is_unsupported_variable_cff2(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[0..4] == b"OTTO" && bytes.windows(4).take(64).any(|w| w == b"fvar")
}

#[cfg(unix)]
fn read_gnome_interface_font(key: &str) -> Option<Vec<u8>> {
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", key])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let raw = String::from_utf8(output.stdout).ok()?;
    let trimmed = raw.trim().trim_matches('\'');
    // Strip trailing point size (e.g. "Noto Sans 11" -> "Noto Sans")
    let family = trimmed
        .rsplit_once(' ')
        .and_then(|(name, size)| {
            if size.chars().all(|c| c.is_ascii_digit() || c == '.') {
                Some(name.trim())
            } else {
                None
            }
        })
        .unwrap_or(trimmed);
    if family.is_empty() {
        return None;
    }
    read_fc_match_font(family)
}

#[cfg(not(unix))]
fn read_gnome_interface_font(_key: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(unix)]
fn read_fc_match_font(pattern: &str) -> Option<Vec<u8>> {
    let output = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", pattern])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let path = String::from_utf8(output.stdout).ok()?;
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return None;
    }
    let bytes = std::fs::read(trimmed).ok()?;
    if is_unsupported_variable_cff2(&bytes) {
        return None;
    }
    Some(bytes)
}

#[cfg(not(unix))]
fn read_fc_match_font(_pattern: &str) -> Option<Vec<u8>> {
    None
}

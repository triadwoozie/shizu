//! Firefox Color / WebExtension `theme.zip` and `manifest.json` parser & palette mapper.
//! Zero extra crate dependencies: parses STORED ZIP entries in pure Rust and falls back
//! to `unzip -p` for DEFLATE-compressed archives on Unix.

use std::path::Path;

use egui::Color32;
use serde::{Deserialize, Serialize};

use crate::theme::Palette;

/// Parsed Firefox Color / WebExtension theme tokens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FxTheme {
    pub name: String,
    pub frame: Option<[u8; 4]>,
    pub toolbar: Option<[u8; 4]>,
    pub toolbar_text: Option<[u8; 4]>,
    pub tab_background_text: Option<[u8; 4]>,
    pub toolbar_field: Option<[u8; 4]>,
    pub toolbar_field_text: Option<[u8; 4]>,
    pub tab_line: Option<[u8; 4]>,
    pub tab_loading: Option<[u8; 4]>,
    pub popup: Option<[u8; 4]>,
    pub popup_text: Option<[u8; 4]>,
    pub sidebar: Option<[u8; 4]>,
    pub sidebar_text: Option<[u8; 4]>,
    #[serde(skip)]
    pub header_image: Option<Vec<u8>>,
}

#[derive(Deserialize)]
struct FxManifest {
    #[serde(default)]
    name: String,
    #[serde(default)]
    theme: FxThemeBlock,
}

#[derive(Default, Deserialize)]
struct FxThemeBlock {
    #[serde(default)]
    colors: FxColors,
    #[serde(default)]
    images: FxImages,
}

#[derive(Default, Deserialize)]
struct FxImages {
    theme_frame: Option<String>,
    header_url: Option<String>,
}

#[derive(Default, Deserialize)]
struct FxColors {
    frame: Option<String>,
    toolbar: Option<String>,
    toolbar_text: Option<String>,
    tab_background_text: Option<String>,
    toolbar_field: Option<String>,
    toolbar_field_text: Option<String>,
    tab_line: Option<String>,
    tab_loading: Option<String>,
    popup: Option<String>,
    popup_text: Option<String>,
    sidebar: Option<String>,
    sidebar_text: Option<String>,
}

impl FxTheme {
    /// Loads a Firefox Color theme from a `.zip`/`.xpi` archive or raw `manifest.json`.
    pub fn load_from_path(path: &Path) -> Result<Self, String> {
        let bytes =
            std::fs::read(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;
        let is_json = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"));
        let json_bytes = if is_json {
            bytes.clone()
        } else {
            extract_zip_entry(path, &bytes, "manifest.json")?
        };
        let text = String::from_utf8(json_bytes)
            .map_err(|e| format!("manifest.json is not valid UTF-8: {e}"))?;
        let mut theme = Self::parse_manifest_json(&text)?;
        if let Ok(manifest) = serde_json::from_str::<FxManifest>(&text) {
            if let Some(img_name) = manifest
                .theme
                .images
                .theme_frame
                .or(manifest.theme.images.header_url)
            {
                if is_json {
                    if let Some(parent) = path.parent() {
                        theme.header_image = std::fs::read(parent.join(&img_name)).ok();
                    }
                } else {
                    theme.header_image = extract_zip_entry(path, &bytes, &img_name).ok();
                }
            }
        }
        Ok(theme)
    }

    /// Parses a Firefox WebExtension `manifest.json` string.
    pub fn parse_manifest_json(json: &str) -> Result<Self, String> {
        let manifest: FxManifest =
            serde_json::from_str(json).map_err(|e| format!("invalid theme manifest JSON: {e}"))?;
        let c = manifest.theme.colors;
        Ok(Self {
            name: if manifest.name.trim().is_empty() {
                "Firefox Color Theme".to_owned()
            } else {
                manifest.name
            },
            frame: c.frame.as_deref().and_then(parse_css_color),
            toolbar: c.toolbar.as_deref().and_then(parse_css_color),
            toolbar_text: c.toolbar_text.as_deref().and_then(parse_css_color),
            tab_background_text: c.tab_background_text.as_deref().and_then(parse_css_color),
            toolbar_field: c.toolbar_field.as_deref().and_then(parse_css_color),
            toolbar_field_text: c.toolbar_field_text.as_deref().and_then(parse_css_color),
            tab_line: c.tab_line.as_deref().and_then(parse_css_color),
            tab_loading: c.tab_loading.as_deref().and_then(parse_css_color),
            popup: c.popup.as_deref().and_then(parse_css_color),
            popup_text: c.popup_text.as_deref().and_then(parse_css_color),
            sidebar: c.sidebar.as_deref().and_then(parse_css_color),
            sidebar_text: c.sidebar_text.as_deref().and_then(parse_css_color),
            header_image: None,
        })
    }

    /// Loads or retrieves the cached GPU texture for this theme's topbar header overlay image.
    pub fn header_texture(&self, ctx: &egui::Context) -> Option<egui::TextureHandle> {
        let raw = self.header_image.as_ref()?;
        let key = egui::Id::unique(("fx_header_tex", self.name.as_str()));
        if let Some(tex) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(key)) {
            return Some(tex);
        }
        let img = image::load_from_memory(raw).ok()?.into_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let color_img = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        let tex = ctx.load_texture(
            format!("fx_header_{}", self.name),
            color_img,
            egui::TextureOptions::LINEAR,
        );
        ctx.data_mut(|d| d.insert_temp(key, tex.clone()));
        Some(tex)
    }

    /// Returns whether this theme's frame/toolbar reads as dark.
    #[must_use]
    pub fn is_dark(&self) -> bool {
        let sample = self.frame.or(self.toolbar).unwrap_or([24, 24, 28, 255]);
        let luma =
            0.2126 * sample[0] as f32 + 0.7152 * sample[1] as f32 + 0.0722 * sample[2] as f32;
        luma < 140.0
    }

    /// Applies this Firefox Color theme directly onto a base Shizu `Palette`.
    #[must_use]
    pub fn apply_to_palette(&self, mut p: Palette) -> Palette {
        let to_c32 = |[r, g, b, a]: [u8; 4]| Color32::from_rgba_unmultiplied(r, g, b, a);
        let lift = |[r, g, b, a]: [u8; 4], delta: i16| {
            Color32::from_rgba_unmultiplied(
                (r as i16 + delta).clamp(0, 255) as u8,
                (g as i16 + delta).clamp(0, 255) as u8,
                (b as i16 + delta).clamp(0, 255) as u8,
                a,
            )
        };

        p.is_dark = self.is_dark();

        if let Some(frame) = self.frame {
            let a = frame[3] as f32 / 255.0;
            p.clear_rgba = [
                (frame[0] as f32 / 255.0) * a,
                (frame[1] as f32 / 255.0) * a,
                (frame[2] as f32 / 255.0) * a,
                a,
            ];
            p.viewport_bg = to_c32(frame);
        }

        if let Some(toolbar) = self.toolbar {
            p.sidebar_bg = to_c32(toolbar);
            p.surface_hover = lift(toolbar, if p.is_dark { 18 } else { -16 });
            p.surface_active = lift(toolbar, if p.is_dark { 28 } else { -26 });
        }

        if let Some(sidebar) = self.sidebar {
            p.sidebar_bg = to_c32(sidebar);
        }

        if let Some(field) = self.toolbar_field {
            p.surface_elevated = to_c32(field);
        }

        if let Some(fg) = self
            .toolbar_text
            .or(self.toolbar_field_text)
            .or(self.sidebar_text)
        {
            p.text_primary = to_c32(fg);
        }

        if let Some(sec) = self.tab_background_text {
            p.text_secondary = Color32::from_rgba_unmultiplied(sec[0], sec[1], sec[2], 210);
            p.text_discarded = Color32::from_rgba_unmultiplied(sec[0], sec[1], sec[2], 145);
        }

        if let Some(accent) = self.tab_line.or(self.tab_loading) {
            p.accent = to_c32(accent);
            p.border_contrast =
                Color32::from_rgba_unmultiplied(accent[0], accent[1], accent[2], 130);
        }

        if let Some(popup) = self.popup {
            p.popover_bg = to_c32(popup);
        }

        p.border = if p.is_dark {
            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 20)
        } else {
            Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 24)
        };

        p
    }
}

/// Extracts a named entry from a ZIP archive (handles STORED method 0 directly in Rust,
/// falling back to `unzip -p` on Unix for DEFLATE archives).
fn extract_zip_entry(path: &Path, data: &[u8], entry_name: &str) -> Result<Vec<u8>, String> {
    let mut off = 0usize;
    while off + 30 <= data.len() {
        let sig = u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]);
        if sig != 0x0403_4b50 {
            break;
        }
        let method = u16::from_le_bytes([data[off + 8], data[off + 9]]);
        let comp_size = u32::from_le_bytes([
            data[off + 18],
            data[off + 19],
            data[off + 20],
            data[off + 21],
        ]) as usize;
        let name_len = u16::from_le_bytes([data[off + 26], data[off + 27]]) as usize;
        let extra_len = u16::from_le_bytes([data[off + 28], data[off + 29]]) as usize;
        let name_start = off + 30;
        let name_end = name_start + name_len;
        let data_start = name_end + extra_len;
        let data_end = data_start.saturating_add(comp_size);
        if data_end > data.len() {
            break;
        }
        let name = String::from_utf8_lossy(&data[name_start..name_end]);
        if name.eq_ignore_ascii_case(entry_name) && method == 0 {
            return Ok(data[data_start..data_end].to_vec());
        }
        off = data_end;
    }

    #[cfg(unix)]
    {
        let out = std::process::Command::new("unzip")
            .args(["-p", "--"])
            .arg(path)
            .arg(entry_name)
            .output()
            .map_err(|e| format!("failed to invoke unzip for {}: {e}", path.display()))?;
        if out.status.success() && !out.stdout.is_empty() {
            return Ok(out.stdout);
        }
    }

    Err(format!("{entry_name} not found in {}", path.display()))
}

/// Parses CSS colors: `rgb(r, g, b)`, `rgba(r, g, b, a)`, `#rgb`, `#rrggbb`, `#rrggbbaa`.
#[must_use]
pub fn parse_css_color(input: &str) -> Option<[u8; 4]> {
    let s = input.trim();
    if let Some(hex) = s.strip_prefix('#') {
        return match hex.len() {
            3 => {
                let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                Some([r, g, b, 255])
            }
            6 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                Some([r, g, b, 255])
            }
            8 => {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                Some([r, g, b, a])
            }
            _ => None,
        };
    }

    let inner = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))?
        .strip_suffix(')')?;
    let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
    if parts.len() < 3 {
        return None;
    }
    let r = parts[0].parse::<f32>().ok()?.round().clamp(0.0, 255.0) as u8;
    let g = parts[1].parse::<f32>().ok()?.round().clamp(0.0, 255.0) as u8;
    let b = parts[2].parse::<f32>().ok()?.round().clamp(0.0, 255.0) as u8;
    let a = if parts.len() >= 4 {
        (parts[3].parse::<f32>().ok()?.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        255
    };
    Some([r, g, b, a])
}

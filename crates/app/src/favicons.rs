//! Background favicon fetcher and disk cache (`16×16` RGBA).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::imageops::FilterType;

const ICON_SIZE: u32 = 16;
const RGBA_BYTES: usize = (ICON_SIZE * ICON_SIZE * 4) as usize;
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024;
const NEGATIVE_CACHE_TTL: Duration = Duration::from_secs(15 * 60);

enum FaviconEntry {
    Loaded(TextureHandle),
    InFlight,
    Failed(Instant),
}

/// Manages disk-cached and GPU-uploaded `16×16` favicons keyed by host.
pub struct FaviconCache {
    dir: PathBuf,
    entries: HashMap<String, FaviconEntry>,
    pending: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
}

impl Default for FaviconCache {
    fn default() -> Self {
        Self::new()
    }
}

impl FaviconCache {
    #[must_use]
    pub fn new() -> Self {
        let dir = favicons_dir();
        let _ = std::fs::create_dir_all(&dir);
        Self {
            dir,
            entries: HashMap::new(),
            pending: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Uploads any newly fetched favicons into `egui` textures.
    pub fn drain_pending(&mut self, ctx: &Context) {
        let ready: Vec<(String, Vec<u8>)> = {
            let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *guard)
        };
        for (host, rgba) in ready {
            if rgba.len() == RGBA_BYTES {
                let img = ColorImage::from_rgba_unmultiplied(
                    [ICON_SIZE as usize, ICON_SIZE as usize],
                    &rgba,
                );
                let tex = ctx.load_texture(format!("fav_{host}"), img, TextureOptions::LINEAR);
                self.entries.insert(host, FaviconEntry::Loaded(tex));
            } else {
                // Negative-cache failed/404 favicons so we never retry every frame.
                self.entries.insert(host, FaviconEntry::Failed(Instant::now()));
            }
        }
    }

    /// Normalizes a page host for favicon cache keying (lowercased, stripping leading `www.`).
    #[must_use]
    pub fn normalize_favicon_host(host: &str) -> String {
        let lower = host.trim().to_ascii_lowercase();
        lower.strip_prefix("www.").unwrap_or(&lower).to_owned()
    }

    /// Orders candidate favicon URLs from `on_favicon_urlchange`, preferring raster formats
    /// (`.png`, `.ico`, `.webp`, `.jpg`, `.jpeg`) ahead of `.svg` or unknown extensions.
    #[cfg_attr(not(feature = "cef"), allow(dead_code))]
    #[must_use]
    pub fn select_ordered_icon_urls(icon_urls: &[String]) -> Vec<String> {
        let rank = |u: &str| -> u8 {
            let path = u
                .split(['?', '#'])
                .next()
                .unwrap_or(u)
                .to_ascii_lowercase();
            if path.ends_with(".png") {
                0
            } else if path.ends_with(".ico") {
                1
            } else if path.ends_with(".webp") {
                2
            } else if path.ends_with(".jpg") || path.ends_with(".jpeg") {
                3
            } else if path.ends_with(".svg") {
                5
            } else {
                4
            }
        };
        let mut out: Vec<String> = icon_urls
            .iter()
            .map(|s| s.trim())
            .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
            .map(str::to_owned)
            .collect();
        out.sort_by_key(|u| rank(u));
        out
    }

    /// Stores a decoded RGBA bitmap (e.g. from CEF `host.download_image`) keyed by the normalized
    /// **page host** (never the icon's CDN host), persisting a `16×16` RGBA cache file on disk.
    #[cfg_attr(not(feature = "cef"), allow(dead_code))]
    pub fn store_rgba(
        &mut self,
        ctx: &Context,
        page_host: &str,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        let norm_host = Self::normalize_favicon_host(page_host);
        if norm_host.is_empty() || width == 0 || height == 0 {
            return;
        }
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if rgba.len() < expected || expected == 0 {
            return;
        }
        let rgba16 = if width == ICON_SIZE && height == ICON_SIZE {
            rgba[..RGBA_BYTES].to_vec()
        } else {
            let Some(img) = image::RgbaImage::from_raw(width, height, rgba[..expected].to_vec())
            else {
                return;
            };
            image::imageops::resize(&img, ICON_SIZE, ICON_SIZE, FilterType::Triangle).into_raw()
        };
        let cache_path = self.dir.join(format!("{}.rgba", sanitize_host(&norm_host)));
        let _ = std::fs::write(&cache_path, &rgba16);
        let img = ColorImage::from_rgba_unmultiplied(
            [ICON_SIZE as usize, ICON_SIZE as usize],
            &rgba16,
        );
        let tex = ctx.load_texture(format!("fav_{norm_host}"), img, TextureOptions::LINEAR);
        self.entries.insert(norm_host, FaviconEntry::Loaded(tex));
    }

    /// Validates that `favicon_url` belongs to `host` (or a subdomain/parent) so unrelated
    /// cross-site icons never leak into HTTP fallback probing.
    #[must_use]
    pub fn is_valid_favicon_url(host: &str, favicon_url: &str) -> bool {
        let norm_host = Self::normalize_favicon_host(host);
        if norm_host.is_empty() {
            return false;
        }
        adblock_engine::extract_host(favicon_url).is_some_and(|fh| {
            let fh = Self::normalize_favicon_host(&fh);
            fh == norm_host
                || fh.ends_with(&format!(".{norm_host}"))
                || norm_host.ends_with(&format!(".{fh}"))
        })
    }

    /// Returns a cached texture for `host`, loading from disk or fetching in the background if needed.
    /// Falls back to probing `https://{host}/favicon.ico` when `favicon_url` is `None`.
    pub fn get_or_fetch(
        &mut self,
        ctx: &Context,
        host: &str,
        favicon_url: Option<&str>,
    ) -> Option<TextureHandle> {
        let norm_host = Self::normalize_favicon_host(host);
        if norm_host.is_empty() {
            return None;
        }
        if let Some(entry) = self.entries.get(&norm_host) {
            match entry {
                FaviconEntry::Loaded(tex) => return Some(tex.clone()),
                FaviconEntry::InFlight => return None,
                FaviconEntry::Failed(at) if at.elapsed() < NEGATIVE_CACHE_TTL => return None,
                FaviconEntry::Failed(_) => {}
            }
        }

        let cache_path = self.dir.join(format!("{}.rgba", sanitize_host(&norm_host)));
        if let Ok(bytes) = std::fs::read(&cache_path) {
            if bytes.len() == RGBA_BYTES {
                let img = ColorImage::from_rgba_unmultiplied(
                    [ICON_SIZE as usize, ICON_SIZE as usize],
                    &bytes,
                );
                let tex = ctx.load_texture(format!("fav_{norm_host}"), img, TextureOptions::LINEAR);
                self.entries
                    .insert(norm_host, FaviconEntry::Loaded(tex.clone()));
                return Some(tex);
            }
        }

        let fallback_ico = format!("https://{norm_host}/favicon.ico");
        let valid_fav_url = favicon_url.filter(|u| Self::is_valid_favicon_url(&norm_host, u));
        let url = valid_fav_url.unwrap_or(&fallback_ico).to_owned();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            self.entries
                .insert(norm_host, FaviconEntry::Failed(Instant::now()));
            return None;
        }
        self.entries.insert(norm_host.clone(), FaviconEntry::InFlight);

        let host_owned = norm_host;
        let pending = Arc::clone(&self.pending);
        let ctx_clone = ctx.clone();

        std::thread::spawn(move || {
            let rgba = fetch_and_decode_favicon(&url).unwrap_or_default();
            if rgba.len() == RGBA_BYTES {
                let _ = std::fs::write(&cache_path, &rgba);
            }
            if let Ok(mut guard) = pending.lock() {
                guard.push((host_owned, rgba));
            }
            ctx_clone.request_repaint();
        });

        None
    }

    /// Clears both in-memory textures and on-disk `.rgba` favicon cache files.
    pub fn clear_cache(&mut self) {
        self.entries.clear();
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                if entry.path().extension().is_some_and(|e| e == "rgba") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }
}

fn favicons_dir() -> PathBuf {
    crate::storage::profile_data_dir().join("favicons")
}

pub fn sanitize_host(host: &str) -> String {
    host.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn fetch_and_decode_favicon(url: &str) -> Option<Vec<u8>> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .new_agent();
    let resp = agent.get(url).call().ok()?;
    let mut bytes = Vec::new();
    use std::io::Read;
    resp.into_body()
        .into_reader()
        .take(MAX_DOWNLOAD_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    decode_to_rgba16(&bytes)
}

fn decode_to_rgba16(bytes: &[u8]) -> Option<Vec<u8>> {
    // 1. Direct PNG
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
        return decode_png_to_rgba16(bytes);
    }

    // 2. ICO container (pick largest embedded PNG or 32-bit BGRA DIB)
    if bytes.len() >= 6 && bytes[0..4] == [0, 0, 1, 0] {
        let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
        let mut best: Option<(u32, &[u8])> = None;
        for i in 0..count.min(16) {
            let off = 6 + i * 16;
            if off + 16 > bytes.len() {
                break;
            }
            let w = if bytes[off] == 0 { 256 } else { bytes[off] as u32 };
            let size = u32::from_le_bytes(bytes[off + 8..off + 12].try_into().ok()?) as usize;
            let data_off = u32::from_le_bytes(bytes[off + 12..off + 16].try_into().ok()?) as usize;
            if data_off + size <= bytes.len() {
                let slice = &bytes[data_off..data_off + size];
                if best.is_none_or(|(bw, _)| w > bw) {
                    best = Some((w, slice));
                }
            }
        }
        if let Some((_, slice)) = best {
            if slice.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
                return decode_png_to_rgba16(slice);
            }
            if let Some(rgba) = decode_ico_bmp_dib(slice) {
                return Some(rgba);
            }
        }
    }

    None
}

fn decode_png_to_rgba16(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let resized = img.resize_exact(ICON_SIZE, ICON_SIZE, FilterType::Triangle);
    Some(resized.to_rgba8().into_raw())
}

fn decode_ico_bmp_dib(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let header_size = u32::from_le_bytes(dib[0..4].try_into().ok()?) as usize;
    let width = i32::from_le_bytes(dib[4..8].try_into().ok()?);
    let height_2x = i32::from_le_bytes(dib[8..12].try_into().ok()?);
    let bpp = u16::from_le_bytes(dib[14..16].try_into().ok()?);
    let height = height_2x / 2;
    if width <= 0 || height <= 0 || width > 256 || height > 256 || bpp != 32 {
        return None;
    }
    let w = width as u32;
    let h = height as u32;
    let pixel_bytes = (w * h * 4) as usize;
    if header_size + pixel_bytes > dib.len() {
        return None;
    }
    let pixels = &dib[header_size..header_size + pixel_bytes];
    let mut rgba = vec![0u8; pixel_bytes];
    // DIB rows are bottom-to-top in BGRA order.
    for y in 0..h {
        let src_y = h - 1 - y;
        for x in 0..w {
            let s = ((src_y * w + x) * 4) as usize;
            let d = ((y * w + x) * 4) as usize;
            rgba[d] = pixels[s + 2];
            rgba[d + 1] = pixels[s + 1];
            rgba[d + 2] = pixels[s];
            rgba[d + 3] = pixels[s + 3];
        }
    }
    let img = image::RgbaImage::from_raw(w, h, rgba)?;
    let resized = image::imageops::resize(&img, ICON_SIZE, ICON_SIZE, FilterType::Triangle);
    Some(resized.into_raw())
}

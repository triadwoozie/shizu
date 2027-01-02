//! Per-tab CEF Off-Screen Rendering (OSR) host, persistent profile, input, and adblock integration.
//!
//! Uses direct `Bgra8Unorm` `wgpu::Queue::write_texture` with `dirty_rects` partial updates
//! (zero CPU BGRA->RGBA swizzle). A future `on_accelerated_paint` DMA-BUF hook via
//! `cef::osr_texture_import::SharedTextureHandle` can plug into `OsrRenderHandler` once
//! Wayland+Vulkan external-memory interop is enabled.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::storage::{downloads_dir, unique_download_path, DownloadEntry, DownloadState};
use adblock_engine::AdblockEngine;
use cef::args::Args;
use cef::*;
use core::TabId;
use egui::CursorIcon;
use egui_winit::winit::event_loop::EventLoopProxy;
use egui_winit::winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use egui_winit::winit::platform::scancode::PhysicalKeyExtScancode;

/// Custom wake-up event sent from CEF's UI thread to `winit` (reactive, zero polling).
#[derive(Clone, Debug)]
pub enum AppEvent {
    CefDirty,
    IpcWake,
}

/// Pixel-clamped dirty rectangle from CEF `on_paint`.
#[derive(Copy, Clone, Debug)]
pub struct DirtyRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Coalesces `dirty_rects` to avoid submitting dozens of tiny `write_texture` commands.
/// Returns an empty `Vec` to signal a single full-frame upload when rects are empty
/// or cover more than ~60% of the viewport area.
#[must_use]
pub fn coalesce_dirty_rects(rects: &[DirtyRect], w: u32, h: u32) -> Vec<DirtyRect> {
    if rects.is_empty() || w == 0 || h == 0 {
        return Vec::new();
    }
    let total_area = (w as u64).saturating_mul(h as u64);
    let mut dirty_area: u64 = 0;
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;
    for r in rects {
        if r.width == 0 || r.height == 0 {
            continue;
        }
        dirty_area = dirty_area.saturating_add((r.width as u64).saturating_mul(r.height as u64));
        min_x = min_x.min(r.x);
        min_y = min_y.min(r.y);
        max_x = max_x.max(r.x.saturating_add(r.width).min(w));
        max_y = max_y.max(r.y.saturating_add(r.height).min(h));
    }
    if dirty_area == 0 || max_x <= min_x || max_y <= min_y {
        return Vec::new();
    }
    if dirty_area.saturating_mul(10) > total_area.saturating_mul(6) {
        return Vec::new();
    }
    if rects.len() > 6 {
        let bbox = DirtyRect {
            x: min_x,
            y: min_y,
            width: max_x - min_x,
            height: max_y - min_y,
        };
        let bbox_area = (bbox.width as u64).saturating_mul(bbox.height as u64);
        if bbox_area.saturating_mul(10) > total_area.saturating_mul(6) {
            return Vec::new();
        }
        return vec![bbox];
    }
    rects.to_vec()
}

/// Raw BGRA frame delivered by CEF `OnPaint` along with dirty sub-rectangles.
#[derive(Clone)]
pub struct OsrFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub dirty_rects: Vec<DirtyRect>,
}

/// Match counts reported by CEF `FindHandler::on_find_result`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct FindResult {
    pub active_match: i32,
    pub total_matches: i32,
}

/// Context menu target info captured from CEF `ContextMenuHandler`.
#[derive(Clone, Debug, Default)]
pub struct ContextMenuInfo {
    pub x: i32,
    pub y: i32,
    pub link_url: String,
    pub src_url: String,
    pub selection_text: String,
    pub is_editable: bool,
    pub page_url: String,
}

/// Pending permission request queued for the UI prompt popover.
#[derive(Clone, Debug)]
pub struct PendingPermissionRequest {
    pub id: u64,
    pub origin: String,
    pub perm_key: String,
    pub label: String,
}

/// Pending JavaScript dialog queued for the UI modal.
#[derive(Clone, Debug)]
pub struct PendingJsDialog {
    pub id: u64,
    pub origin: String,
    pub kind: String,
    pub message: String,
    pub default_prompt: String,
}

enum PendingPermCallback {
    Media {
        callback: MediaAccessCallback,
        requested_mask: u32,
    },
    Prompt(PermissionPromptCallback),
}

/// Per-tab updates drained from CEF on `RedrawRequested`.
pub struct CefTabUpdate {
    pub tab_id: TabId,
    pub frame: Option<OsrFrame>,
    #[cfg(target_os = "linux")]
    pub dmabuf: Option<crate::dmabuf::DmabufFrame>,
    pub title: Option<String>,
    pub url: Option<String>,
    pub is_loading: Option<bool>,
    pub cursor: Option<CursorIcon>,
    pub blocked_count: Option<u32>,
    pub offline_error: Option<String>,
    pub find_result: Option<FindResult>,
    pub context_menu: Option<ContextMenuInfo>,
    pub favicon_url: Option<String>,
    pub pointer_lock: Option<bool>,
    pub fullscreen: Option<bool>,
    pub playing_audio: Option<bool>,
    pub translate_texts: Option<Vec<String>>,
}

#[derive(Default)]
struct TabBrowser {
    browser: Option<Browser>,
    cached_frame: Option<OsrFrame>,
    #[cfg(target_os = "linux")]
    pending_dmabuf: Option<crate::dmabuf::DmabufFrame>,
    frame_dirty: bool,
    pending_title: Option<String>,
    pending_url: Option<String>,
    pending_favicon_url: Option<String>,
    is_loading: Option<bool>,
    cursor: CursorIcon,
    cursor_dirty: bool,
    blocked_count: u32,
    blocked_dirty: bool,
    offline_error: Option<String>,
    pending_find: Option<FindResult>,
    staged_context_menu: Option<ContextMenuInfo>,
    pending_context_menu: Option<ContextMenuInfo>,
    pending_pointer_lock: Option<bool>,
    pending_fullscreen: Option<bool>,
    pending_playing_audio: Option<bool>,
    pending_translate_texts: Option<Vec<String>>,
}

#[derive(Default)]
struct CefShared {
    active_tab: Option<TabId>,
    secondary_tab: Option<TabId>,
    tabs: HashMap<TabId, TabBrowser>,
    pending_downloads: Vec<DownloadEntry>,
    parallel_downloads: crate::downloads::ParallelDownloadManager,
    download_callbacks: HashMap<u32, DownloadItemCallback>,
    pending_popups: Vec<(String, bool)>,
    pending_crashes: Vec<(TabId, String)>,
    pending_favicon_bitmaps: Vec<(String, u32, u32, Vec<u8>)>,
    pending_permissions: Vec<PendingPermissionRequest>,
    dismissed_permissions: Vec<u64>,
    permission_callbacks: HashMap<u64, PendingPermCallback>,
    pending_jsdialogs: Vec<PendingJsDialog>,
    jsdialog_callbacks: HashMap<u64, JsdialogCallback>,
    cert_error_callbacks: HashMap<u64, Callback>,
    auth_callbacks: HashMap<u64, AuthCallback>,
    pending_external_protocols: Vec<String>,
    pending_webstore_installs: Vec<String>,
    pending_internal_navs: Vec<(TabId, String)>,
    ext_popup_browser: Option<Browser>,
    ext_popup_activation: Option<(std::time::Instant, bool)>,
    ext_popup_bounds: Option<(i32, i32, i32, i32)>,
    sampled_grid: Option<[[u8; 3]; 9]>,
    last_sample_at: Option<std::time::Instant>,
    target_fps: i32,
    dmabuf_enabled: bool,
    next_prompt_id: u64,
    view_width: u32,
    view_height: u32,
    scale_factor: f32,
    cached_download_dir: String,
    cached_ask_where_to_save: bool,
    cached_site_permissions: HashMap<String, HashMap<String, crate::config::PermissionDecision>>,
    cached_site_shields: HashMap<String, crate::config::SiteShields>,
}

impl CefShared {
    fn is_active(&self, tab_id: TabId) -> bool {
        self.active_tab == Some(tab_id)
    }

    fn site_permission(
        &self,
        origin: &str,
        perm_key: &str,
    ) -> Option<crate::config::PermissionDecision> {
        self.cached_site_permissions
            .get(origin)
            .and_then(|m| m.get(perm_key).copied())
    }
}

fn shizu_perf_log() -> bool {
    static PERF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *PERF.get_or_init(|| std::env::var("SHIZU_PERF_LOG").as_deref() == Ok("1"))
}

#[derive(Clone)]
struct SharedState {
    inner: Arc<Mutex<CefShared>>,
    proxy: EventLoopProxy<AppEvent>,
}

impl SharedState {
    fn notify_if_active(&self, tab_id: TabId) {
        if self.inner.lock().unwrap().is_active(tab_id) {
            let _ = self.proxy.send_event(AppEvent::CefDirty);
        }
    }
}

wrap_app! {
    struct BrowserCefApp;

    impl App {
        fn on_before_command_line_processing(
            &self,
            _process_type: Option<&CefString>,
            command_line: Option<&mut CommandLine>,
        ) {
            if let Some(cmd) = command_line {
                let cfg = crate::storage::load_settings();
                if cfg.strict_site_isolation {
                    cmd.append_switch(Some(&CefString::from("site-per-process")));
                } else {
                    cmd.append_switch(Some(&CefString::from("process-per-site")));
                    cmd.append_switch_with_value(
                        Some(&CefString::from("renderer-process-limit")),
                        Some(&CefString::from("4")),
                    );
                }
                let force_tor = std::env::args().any(|a| a == "--tor");
                let proxy_mode = if force_tor {
                    crate::config::ProxyMode::Tor
                } else {
                    cfg.proxy_mode
                };
                if proxy_mode == crate::config::ProxyMode::Tor
                    && !crate::config::is_tor_daemon_listening()
                {
                    eprintln!(
                        "[shizu proxy] Local Tor daemon not detected on 127.0.0.1:9050"
                    );
                }
                for (sw, val) in crate::config::format_proxy_cli_args(proxy_mode, &cfg.proxy_address)
                {
                    cmd.append_switch_with_value(
                        Some(&CefString::from(sw.as_str())),
                        Some(&CefString::from(val.as_str())),
                    );
                }
                for sw in [
                    "disable-background-networking",
                    "disable-breakpad",
                    "disable-domain-reliability",
                    "disable-sync",
                    "metrics-recording-only",
                    "no-pings",
                ] {
                    cmd.append_switch(Some(&CefString::from(sw)));
                }
                cmd.append_switch_with_value(
                    Some(&CefString::from("autoplay-policy")),
                    Some(&CefString::from("no-user-gesture-required")),
                );
                let enabled_exts: Vec<&str> = cfg
                    .unpacked_extensions
                    .iter()
                    .filter(|p| !cfg.disabled_extensions.contains(*p))
                    .map(String::as_str)
                    .collect();
                if !enabled_exts.is_empty() {
                    let joined = enabled_exts.join(",");
                    cmd.append_switch_with_value(
                        Some(&CefString::from("load-extension")),
                        Some(&CefString::from(joined.as_str())),
                    );
                }
                let force_vulkan = std::env::var("SHIZU_VULKAN").as_deref() == Ok("1");
                let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
                let is_wayland_session =
                    std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
                let use_x11_for_vulkan = force_vulkan
                    && cfg.experimental_webgpu
                    && cfg.ozone_platform == crate::config::OzonePlatform::Auto
                    && is_wayland_session
                    && has_x11;
                match cfg.ozone_platform {
                    crate::config::OzonePlatform::Auto if use_x11_for_vulkan => {
                        // Explicit SHIZU_VULKAN=1 opt-in: use X11/XWayland for Vulkan interop.
                        cmd.append_switch_with_value(
                            Some(&CefString::from("ozone-platform")),
                            Some(&CefString::from("x11")),
                        );
                    }
                    crate::config::OzonePlatform::Auto if is_wayland_session => {
                        // Prefer native Wayland + EGL/OpenGL (matches Firefox WebRender; avoids
                        // XWayland overhead and GL<->Vulkan interop stalls on AMD/Mesa).
                        cmd.append_switch_with_value(
                            Some(&CefString::from("ozone-platform")),
                            Some(&CefString::from("wayland")),
                        );
                    }
                    crate::config::OzonePlatform::Auto => {}
                    crate::config::OzonePlatform::X11 => {
                        cmd.append_switch_with_value(
                            Some(&CefString::from("ozone-platform")),
                            Some(&CefString::from("x11")),
                        );
                    }
                    crate::config::OzonePlatform::Wayland => {
                        cmd.append_switch_with_value(
                            Some(&CefString::from("ozone-platform")),
                            Some(&CefString::from("wayland")),
                        );
                    }
                }
                #[cfg(target_os = "linux")]
                let mut features = String::from(
                    "AcceleratedVideoDecodeLinuxGL,AcceleratedVideoDecodeLinuxZeroCopyGL,OverlayScrollbar",
                );
                #[cfg(not(target_os = "linux"))]
                let mut features = String::new();
                let push_feature = |s: &mut String, f: &str| {
                    if !s.is_empty() {
                        s.push(',');
                    }
                    s.push_str(f);
                };
                let allow_vulkan = force_vulkan
                    && cfg.experimental_webgpu
                    && (cfg.ozone_platform == crate::config::OzonePlatform::X11
                        || use_x11_for_vulkan
                        || !is_wayland_session);
                if cfg.experimental_webgpu && allow_vulkan {
                    cmd.append_switch(Some(&CefString::from("enable-unsafe-webgpu")));
                    push_feature(&mut features, "Vulkan");
                    cmd.append_switch(Some(&CefString::from("ignore-gpu-blocklist")));
                    if std::env::var("SHIZU_DMABUF").as_deref() == Ok("1") {
                        cmd.append_switch(Some(&CefString::from(
                            "enable-native-gpu-memory-buffers",
                        )));
                    }
                    if std::env::var("SHIZU_ANGLE_VULKAN").as_deref() == Ok("1") {
                        push_feature(&mut features, "DefaultANGLEVulkan,VulkanFromANGLE");
                        cmd.append_switch_with_value(
                            Some(&CefString::from("use-angle")),
                            Some(&CefString::from("vulkan")),
                        );
                    }
                }
                if cfg.hardware_accel {
                    cmd.append_switch(Some(&CefString::from("ignore-gpu-blocklist")));
                    cmd.append_switch(Some(&CefString::from("enable-gpu-rasterization")));
                    cmd.append_switch(Some(&CefString::from("enable-zero-copy")));
                    cmd.append_switch(Some(&CefString::from("enable-accelerated-2d-canvas")));
                    cmd.append_switch(Some(&CefString::from(
                        "enable-gpu-memory-buffer-video-frames",
                    )));
                    #[cfg(target_os = "linux")]
                    if !allow_vulkan {
                        cmd.append_switch_with_value(
                            Some(&CefString::from("use-gl")),
                            Some(&CefString::from("angle")),
                        );
                        cmd.append_switch_with_value(
                            Some(&CefString::from("use-angle")),
                            Some(&CefString::from("gl-egl")),
                        );
                    }
                } else {
                    cmd.append_switch(Some(&CefString::from("disable-gpu")));
                }
                if cfg.theme != crate::config::ThemeMode::Light {
                    cmd.append_switch(Some(&CefString::from("force-dark-mode")));
                    push_feature(&mut features, "WebUIDarkMode");
                }
                if !features.is_empty() {
                    cmd.append_switch_with_value(
                        Some(&CefString::from("enable-features")),
                        Some(&CefString::from(features.as_str())),
                    );
                }
                if std::env::var("SHIZU_CRASH_DEBUG").as_deref() == Ok("1") {
                    cmd.append_switch_with_value(
                        Some(&CefString::from("enable-logging")),
                        Some(&CefString::from("stderr")),
                    );
                    cmd.append_switch_with_value(
                        Some(&CefString::from("v")),
                        Some(&CefString::from("1")),
                    );
                }
                if _process_type.is_none() {
                    let dmabuf = std::env::var("SHIZU_DMABUF").as_deref() == Ok("1");
                    eprintln!(
                        "[shizu-gpu] hardware_accel={} webgpu={} vulkan={} dmabuf={} ozone={:?} features={}",
                        cfg.hardware_accel,
                        cfg.experimental_webgpu,
                        allow_vulkan,
                        dmabuf,
                        cfg.ozone_platform,
                        features
                    );
                }
            }
        }
    }
}

wrap_render_handler! {
    struct OsrRenderHandler {
        tab_id: TabId,
        shared: SharedState,
    }

    impl RenderHandler {
        fn view_rect(&self, _browser: Option<&mut Browser>, rect: Option<&mut Rect>) {
            if let Some(rect) = rect {
                let guard = self.shared.inner.lock().unwrap();
                let scale = guard.scale_factor.max(1.0);
                rect.x = 0;
                rect.y = 0;
                rect.width = ((guard.view_width as f32 / scale).round() as i32).max(1);
                rect.height = ((guard.view_height as f32 / scale).round() as i32).max(1);
            }
        }

        fn screen_info(
            &self,
            _browser: Option<&mut Browser>,
            screen_info: Option<&mut ScreenInfo>,
        ) -> i32 {
            if let Some(info) = screen_info {
                let guard = self.shared.inner.lock().unwrap();
                info.device_scale_factor = guard.scale_factor.max(1.0);
                return 1;
            }
            0
        }

        fn on_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            dirty_rects: Option<&[Rect]>,
            buffer: *const u8,
            width: i32,
            height: i32,
        ) {
            if type_ != PaintElementType::VIEW || buffer.is_null() || width <= 0 || height <= 0 {
                return;
            }
            if shizu_perf_log() {
                static SW_COUNT: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(0);
                let n = SW_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                if n == 1 || n % 30 == 0 {
                    eprintln!("[shizu-cef] on_paint #{n} ({width}x{height})");
                }
            }
            let w = width as u32;
            let h = height as u32;
            let Some(byte_len) = (w as usize)
                .checked_mul(h as usize)
                .and_then(|px| px.checked_mul(4))
            else {
                return;
            };
            if buffer.is_null() || byte_len == 0 {
                return;
            }
            // SAFETY: CEF guarantees `buffer` points to at least `width * height * 4` valid BGRA bytes for the duration of `on_paint`.
            let slice = unsafe { std::slice::from_raw_parts(buffer, byte_len) };

            let mut clamped_rects: Vec<DirtyRect> = dirty_rects
                .unwrap_or(&[])
                .iter()
                .filter_map(|r| {
                    let x0 = r.x.max(0) as u32;
                    let y0 = r.y.max(0) as u32;
                    let x1 = (r.x + r.width).max(0) as u32;
                    let y1 = (r.y + r.height).max(0) as u32;
                    let cx0 = x0.min(w);
                    let cy0 = y0.min(h);
                    let cx1 = x1.min(w);
                    let cy1 = y1.min(h);
                    if cx1 > cx0 && cy1 > cy0 {
                        Some(DirtyRect {
                            x: cx0,
                            y: cy0,
                            width: cx1 - cx0,
                            height: cy1 - cy0,
                        })
                    } else {
                        None
                    }
                })
                .collect();

            let is_active = {
                let mut guard = self.shared.inner.lock().unwrap();
                if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                    // Coalesce dirty rects so >60% coverage or many small rects collapse into
                    // a single bounding rect or full-frame upload (avoids write_texture spikes).
                    let merged_rects = if tb.frame_dirty {
                        match &tb.cached_frame {
                            Some(prev)
                                if prev.width == w
                                    && prev.height == h
                                    && !prev.dirty_rects.is_empty()
                                    && !clamped_rects.is_empty() =>
                            {
                                let mut combined = prev.dirty_rects.clone();
                                combined.append(&mut clamped_rects);
                                coalesce_dirty_rects(&combined, w, h)
                            }
                            _ => Vec::new(),
                        }
                    } else {
                        coalesce_dirty_rects(&clamped_rects, w, h)
                    };

                    if let Some(frame) = &mut tb.cached_frame {
                        let same_size =
                            frame.width == w && frame.height == h && frame.bgra.len() == slice.len();
                        let dirty_area: u64 = merged_rects
                            .iter()
                            .map(|r| (r.width as u64) * (r.height as u64))
                            .sum();
                        let total_area = (w as u64) * (h as u64);
                        let copy_partial = same_size
                            && !merged_rects.is_empty()
                            && !tb.frame_dirty
                            && dirty_area * 2 < total_area;

                        if copy_partial {
                            let row_bytes = (w as usize) * 4;
                            for r in &merged_rects {
                                let x_off = (r.x as usize) * 4;
                                let span = (r.width as usize) * 4;
                                for dy in 0..r.height as usize {
                                    let row_start = (r.y as usize + dy) * row_bytes + x_off;
                                    let row_end = row_start + span;
                                    if row_end <= slice.len() {
                                        frame.bgra[row_start..row_end]
                                            .copy_from_slice(&slice[row_start..row_end]);
                                    }
                                }
                            }
                        } else {
                            frame.width = w;
                            frame.height = h;
                            frame.bgra.clear();
                            frame.bgra.extend_from_slice(slice);
                        }
                        frame.dirty_rects = merged_rects;
                    } else {
                        tb.cached_frame = Some(OsrFrame {
                            width: w,
                            height: h,
                            bgra: slice.to_vec(),
                            dirty_rects: merged_rects,
                        });
                    }
                    tb.frame_dirty = true;
                }
                let active = guard.is_active(self.tab_id);
                let should_sample = active
                    && guard
                        .last_sample_at
                        .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(280));
                if should_sample {
                    guard.last_sample_at = Some(std::time::Instant::now());
                }
                (active, should_sample)
            };

            if is_active.1 {
                let grid = sample_bgra_grid_3x3(slice, w, h);
                self.shared.inner.lock().unwrap().sampled_grid = Some(grid);
            }
            if is_active.0 {
                let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
            }
        }

        #[cfg(target_os = "linux")]
        fn on_accelerated_paint(
            &self,
            _browser: Option<&mut Browser>,
            type_: PaintElementType,
            _dirty_rects: Option<&[Rect]>,
            info: Option<&AcceleratedPaintInfo>,
        ) {
            if type_ != PaintElementType::VIEW {
                return;
            }
            let Some(info) = info else {
                return;
            };
            if shizu_perf_log() {
                static ACC_COUNT: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(0);
                let n = ACC_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                if n <= 5 || n % 30 == 0 {
                    eprintln!(
                        "[shizu-cef] on_accelerated_paint #{n} fmt={:?} planes={} {}x{}",
                        info.format,
                        info.plane_count,
                        info.extra.coded_size.width,
                        info.extra.coded_size.height
                    );
                }
                static ACC_SEC_START: std::sync::OnceLock<std::time::Instant> =
                    std::sync::OnceLock::new();
                static ACC_SEC_FRAMES: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(0);
                static ACC_SEC_LAST_MS: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(0);
                let ems = ACC_SEC_START
                    .get_or_init(std::time::Instant::now)
                    .elapsed()
                    .as_millis() as u64;
                let fc = ACC_SEC_FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
                let pm = ACC_SEC_LAST_MS.load(std::sync::atomic::Ordering::Relaxed);
                if ems.saturating_sub(pm) >= 1000
                    && ACC_SEC_LAST_MS
                        .compare_exchange(
                            pm,
                            ems,
                            std::sync::atomic::Ordering::Relaxed,
                            std::sync::atomic::Ordering::Relaxed,
                        )
                        .is_ok()
                {
                    ACC_SEC_FRAMES.store(0, std::sync::atomic::Ordering::Relaxed);
                    eprintln!(
                        "[shizu-cef-fps] on_accelerated_paint={:.1} fps",
                        fc as f64 / ((ems - pm).max(1) as f64 / 1000.0)
                    );
                }
            }
            if info.plane_count < 1 || info.format != ColorType::BGRA_8888 {
                return;
            }
            let plane = &info.planes[0];
            let w = info.extra.coded_size.width.max(0) as u32;
            let h = info.extra.coded_size.height.max(0) as u32;
            static LOGGED_ONCE: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if !LOGGED_ONCE.swap(true, std::sync::atomic::Ordering::Relaxed) {
                eprintln!(
                    "[shizu] first DMA-BUF frame: {w}x{h} planes={} stride={} offset={} modifier=0x{:016x}",
                    info.plane_count, plane.stride, plane.offset, info.modifier
                );
            }
            let Some(dmabuf) = crate::dmabuf::DmabufFrame::dup_from_raw(
                plane.fd,
                w,
                h,
                plane.stride,
                plane.offset,
                info.modifier,
            ) else {
                return;
            };
            let is_active = {
                let mut guard = self.shared.inner.lock().unwrap();
                if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                    tb.pending_dmabuf = Some(dmabuf);
                }
                guard.is_active(self.tab_id)
            };
            if is_active {
                let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
            }
        }
    }
}

wrap_display_handler! {
    struct OsrDisplayHandler {
        tab_id: TabId,
        shared: SharedState,
    }

    impl DisplayHandler {
        fn on_title_change(&self, _browser: Option<&mut Browser>, title: Option<&CefString>) {
            if let Some(title) = title {
                let text = title.to_string();
                if !text.is_empty() {
                    {
                        let mut guard = self.shared.inner.lock().unwrap();
                        if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                            tb.pending_title = Some(text);
                        }
                    }
                    self.shared.notify_if_active(self.tab_id);
                }
            }
        }

        fn on_address_change(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            url: Option<&CefString>,
        ) {
            if frame.as_ref().is_some_and(|f| f.is_main() != 0) {
                if let Some(url) = url {
                    {
                        let mut guard = self.shared.inner.lock().unwrap();
                        if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                            tb.pending_url = Some(url.to_string());
                        }
                    }
                    self.shared.notify_if_active(self.tab_id);
                }
            }
        }

        fn on_favicon_urlchange(
            &self,
            browser: Option<&mut Browser>,
            icon_urls: Option<&mut cef::CefStringList>,
        ) {
            let Some(list) = icon_urls else {
                return;
            };
            let list_ptr: *mut cef_dll_sys::_cef_string_list_t = list.into();
            let urls: Vec<String> = unsafe {
                let Some(raw) = list_ptr.as_mut() else {
                    return;
                };
                let count = cef_dll_sys::cef_string_list_size(raw);
                let mut collected = Vec::with_capacity(count);
                for i in 0..count {
                    let mut val: cef_dll_sys::cef_string_t = std::mem::zeroed();
                    if cef_dll_sys::cef_string_list_value(raw, i, &mut val) > 0 {
                        let s = CefString::from(std::ptr::from_ref(&val)).to_string();
                        if !s.is_empty() {
                            collected.push(s);
                        }
                    }
                }
                collected
            };
            let ordered = crate::favicons::FaviconCache::select_ordered_icon_urls(&urls);
            let Some(best_url) = ordered.first() else {
                return;
            };

            // Store the best candidate URL on the tab for reference.
            {
                let mut guard = self.shared.inner.lock().unwrap();
                if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                    tb.pending_favicon_url = Some(best_url.clone());
                }
            }

            // Use Chromium's built-in image downloader & rasterizer (handles SVG/WebP/PNG/ICO/CDN)
            // and cache the resulting bitmap under the normalized PAGE host, never the CDN host.
            if let Some(b) = browser {
                let page_url = b
                    .main_frame()
                    .map(|f| CefString::from(&f.url()).to_string())
                    .unwrap_or_default();
                let page_host = adblock_engine::extract_host(&page_url)
                    .map(|h| crate::favicons::FaviconCache::normalize_favicon_host(&h))
                    .unwrap_or_default();
                if !page_host.is_empty() {
                    if let Some(host) = b.host() {
                        let mut cb = FaviconDownloadCallback::new(
                            self.shared.clone(),
                            page_host,
                            self.tab_id,
                        );
                        let cef_url = CefString::from(best_url.as_str());
                        host.download_image(Some(&cef_url), 1, 32, 0, Some(&mut cb));
                    }
                }
            }
            self.shared.notify_if_active(self.tab_id);
        }

        fn on_console_message(
            &self,
            _browser: Option<&mut Browser>,
            _level: LogSeverity,
            message: Option<&CefString>,
            _source: Option<&CefString>,
            _line: i32,
        ) -> i32 {
            if let Some(msg) = message {
                let text = msg.to_string();
                if let Some(rest) = text.strip_prefix("__NIRI_BROWSER_POINTER_LOCK__:") {
                    let locked = rest.trim() == "1";
                    {
                        let mut guard = self.shared.inner.lock().unwrap();
                        if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                            tb.pending_pointer_lock = Some(locked);
                        }
                    }
                    self.shared.notify_if_active(self.tab_id);
                    return 1;
                }
                if let Some(rest) = text.strip_prefix("__SHIZU_MEDIA__:") {
                    let playing = rest.trim() == "1";
                    {
                        let mut guard = self.shared.inner.lock().unwrap();
                        if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                            tb.pending_playing_audio = Some(playing);
                        }
                    }
                    self.shared.notify_if_active(self.tab_id);
                    return 1;
                }
                if let Some(texts) = crate::translate::parse_dom_extract_message(&text) {
                    {
                        let mut guard = self.shared.inner.lock().unwrap();
                        if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                            tb.pending_translate_texts = Some(texts);
                        }
                    }
                    self.shared.notify_if_active(self.tab_id);
                    return 1;
                }
            }
            0
        }

        fn on_cursor_change(
            &self,
            _browser: Option<&mut Browser>,
            _cursor: ::std::os::raw::c_ulong,
            type_: CursorType,
            _custom_cursor_info: Option<&CursorInfo>,
        ) -> i32 {
            let icon = map_cef_cursor(type_);
            {
                let mut guard = self.shared.inner.lock().unwrap();
                if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                    tb.cursor = icon;
                    tb.cursor_dirty = true;
                }
            }
            self.shared.notify_if_active(self.tab_id);
            1
        }

        fn on_fullscreen_mode_change(&self, _browser: Option<&mut Browser>, fullscreen: i32) {
            {
                let mut guard = self.shared.inner.lock().unwrap();
                if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                    tb.pending_fullscreen = Some(fullscreen != 0);
                }
            }
            self.shared.notify_if_active(self.tab_id);
        }
    }
}

wrap_load_handler! {
    struct OsrLoadHandler {
        tab_id: TabId,
        shared: SharedState,
        adblock: Arc<AdblockEngine>,
    }

    impl LoadHandler {
        fn on_loading_state_change(
            &self,
            _browser: Option<&mut Browser>,
            is_loading: i32,
            _can_go_back: i32,
            _can_go_forward: i32,
        ) {
            {
                let mut guard = self.shared.inner.lock().unwrap();
                if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                    tb.is_loading = Some(is_loading != 0);
                }
            }
            self.shared.notify_if_active(self.tab_id);
        }

        fn on_load_start(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _transition_type: TransitionType,
        ) {
            if let Some(f) = frame {
                if f.is_main() != 0 {
                    let url = CefString::from(&f.url()).to_string();
                    inject_adblock_and_shims(&self.adblock, f, &url);
                }
            }
        }

        fn on_load_end(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _http_status_code: i32,
        ) {
            let Some(frame) = frame else {
                return;
            };
            if frame.is_main() == 0 {
                return;
            }
            let url = CefString::from(&frame.url()).to_string();
            inject_adblock_and_shims(&self.adblock, frame, &url);
            // Inject minimal autohiding overlay scrollbar CSS (Chromium Linux ignores OverlayScrollbar flag).
            let sb_js = "(function(){if(document.getElementById('__shizu_sb'))return;var s=document.createElement('style');s.id='__shizu_sb';s.textContent='::-webkit-scrollbar{width:6px;height:6px;background:transparent!important}::-webkit-scrollbar-track{background:transparent!important}::-webkit-scrollbar-button{display:none!important;width:0!important;height:0!important}::-webkit-scrollbar-corner{background:transparent!important}::-webkit-scrollbar-thumb{background:transparent;border-radius:99px}html:hover ::-webkit-scrollbar-thumb,body:hover ::-webkit-scrollbar-thumb{background:rgba(145,145,160,0.38)}::-webkit-scrollbar-thumb:hover{background:rgba(185,185,200,0.68)}';(document.head||document.documentElement).appendChild(s);})();";
            frame.execute_java_script(Some(&CefString::from(sb_js)), None, 0);
            // Lightweight media-playing observer so the sidebar Media Controller lights up automatically without hijacking audio output.
            let media_js = "(function(){if(window.__shizuMediaObs)return;window.__shizuMediaObs=1;var last=-1;function check(){var els=document.querySelectorAll('video,audio');var p=0;for(var i=0;i<els.length;i++){var e=els[i];if(!e.paused&&!e.ended&&e.readyState>2){p=1;break;}}if(p!==last){last=p;console.log('__SHIZU_MEDIA__:'+p);}}['play','pause','ended','emptied','playing','waiting'].forEach(function(ev){document.addEventListener(ev,check,true);});setInterval(check,1500);check();})();";
            frame.execute_java_script(Some(&CefString::from(media_js)), None, 0);
        }

        fn on_load_error(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            error_code: Errorcode,
            error_text: Option<&CefString>,
            failed_url: Option<&CefString>,
        ) {
            if frame.is_none_or(|f| f.is_main() == 0) || error_code == Errorcode::ABORTED {
                return;
            }
            let code_name = if error_code == Errorcode::INTERNET_DISCONNECTED {
                "ERR_INTERNET_DISCONNECTED"
            } else if error_code == Errorcode::NAME_NOT_RESOLVED {
                "ERR_NAME_NOT_RESOLVED"
            } else if error_code == Errorcode::CONNECTION_REFUSED {
                "ERR_CONNECTION_REFUSED"
            } else if error_code == Errorcode::CONNECTION_FAILED {
                "ERR_CONNECTION_FAILED"
            } else if error_code == Errorcode::ADDRESS_UNREACHABLE {
                "ERR_ADDRESS_UNREACHABLE"
            } else if error_code == Errorcode::CONNECTION_TIMED_OUT {
                "ERR_CONNECTION_TIMED_OUT"
            } else if error_code == Errorcode::NETWORK_CHANGED {
                "ERR_NETWORK_CHANGED"
            } else if error_code == Errorcode::NETWORK_IO_SUSPENDED {
                "ERR_NETWORK_IO_SUSPENDED"
            } else if error_code == Errorcode::INVALID_URL {
                "ERR_INVALID_URL"
            } else {
                return;
            };
            let url_str = failed_url.map(|s| s.to_string()).unwrap_or_default();
            let msg = format!("{code_name}|{url_str}");
            {
                let mut guard = self.shared.inner.lock().unwrap();
                if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                    tb.offline_error = Some(msg);
                }
            }
            self.shared.notify_if_active(self.tab_id);
        }
    }
}

fn inject_adblock_and_shims(adblock: &Arc<AdblockEngine>, frame: &mut Frame, url: &str) {
    if url.is_empty() || !(url.starts_with("http://") || url.starts_with("https://")) {
        return;
    }

    let pl_shim = r#"(function(){if(window.__nbPlShim)return;window.__nbPlShim=1;let lockedEl=null;try{Object.defineProperty(document,'pointerLockElement',{configurable:true,get:function(){return lockedEl;}});}catch(_){}const origReq=Element.prototype.requestPointerLock;Element.prototype.requestPointerLock=function(){lockedEl=this;console.debug('__NIRI_BROWSER_POINTER_LOCK__:1');document.dispatchEvent(new Event('pointerlockchange'));if(origReq){try{const r=origReq.apply(this,arguments);if(r&&typeof r.catch==='function')r.catch(()=>{});return r;}catch(_){}}return Promise.resolve();};const origExit=document.exitPointerLock?document.exitPointerLock.bind(document):null;document.exitPointerLock=function(){if(lockedEl!==null){lockedEl=null;console.debug('__NIRI_BROWSER_POINTER_LOCK__:0');document.dispatchEvent(new Event('pointerlockchange'));}if(origExit){try{origExit();}catch(_){}}};window.__nbDispatchLockedMove=function(dx,dy){const target=lockedEl||document;const ev=new MouseEvent('mousemove',{bubbles:true,cancelable:true,view:window,movementX:dx,movementY:dy});try{Object.defineProperty(ev,'movementX',{value:dx});Object.defineProperty(ev,'movementY',{value:dy});}catch(_){}target.dispatchEvent(ev);};})();"#;
    let pl_code = CefString::from(pl_shim);
    let pl_url = CefString::from("browser://pointer-lock-shim");
    frame.execute_java_script(Some(&pl_code), Some(&pl_url), 1);

    if !adblock.is_enabled() {
        return;
    }

    // Inject YouTube JSON ad-pruner (strips adPlacements/playerAds/adSlots before player sees them),
    // outer-card :has() CSS collapsing (prevents empty grid holes), and fast skip fallback.
    if (url.contains("youtube.com/") || url.contains("youtu.be/"))
        && !adblock.is_allowlisted("youtube.com")
    {
        let yt_script = r#"(function(){
if(window.__shizuYtAdblock)return;window.__shizuYtAdblock=1;
function pruneAds(obj){
  if(!obj||typeof obj!=='object')return obj;
  try{
    if('adPlacements' in obj)delete obj.adPlacements;
    if('playerAds' in obj)delete obj.playerAds;
    if('adSlots' in obj)delete obj.adSlots;
    if('adBreakHeartbeatParams' in obj)delete obj.adBreakHeartbeatParams;
    if(obj.playerResponse&&typeof obj.playerResponse==='object')pruneAds(obj.playerResponse);
  }catch(_){}
  return obj;
}
// 1. Intercept JSON.parse (catches inline <script>, fetch.json(), and XHR JSON responses at zero overhead)
try{
  const origParse=JSON.parse;
  JSON.parse=function(text){
    const res=origParse.apply(this,arguments);
    if(typeof text==='string'&&text.length>64&&(text.indexOf('adPlacements')!==-1||text.indexOf('playerAds')!==-1||text.indexOf('adSlots')!==-1||text.indexOf('playerResponse')!==-1)){
      pruneAds(res);
    }
    return res;
  };
}catch(_){}
// 2. Intercept window.ytInitialPlayerResponse assignment
try{
  let _initResp=pruneAds(window.ytInitialPlayerResponse);
  Object.defineProperty(window,'ytInitialPlayerResponse',{
    configurable:true,
    get:function(){return _initResp;},
    set:function(v){_initResp=pruneAds(v);}
  });
}catch(_){}
// 3. Intercept window.fetch for /youtubei/v1/player and /next
try{
  const origFetch=window.fetch;
  if(typeof origFetch==='function'){
    window.fetch=function(input,init){
      const urlStr=typeof input==='string'?input:(input&&input.url?input.url:'');
      const p=origFetch.apply(this,arguments);
      if(urlStr.indexOf('/youtubei/v1/player')!==-1||urlStr.indexOf('/youtubei/v1/next')!==-1){
        return p.then(function(resp){
          const clone=resp.clone();
          return clone.json().then(function(data){
            pruneAds(data);
            return new Response(JSON.stringify(data),{status:resp.status,statusText:resp.statusText,headers:resp.headers});
          }).catch(function(){return resp;});
        });
      }
      return p;
    };
  }
}catch(_){}
function injectCss(){
  if(document.getElementById('__shizu_yt_css'))return;
  var st=document.createElement('style');st.id='__shizu_yt_css';
  st.textContent=[
    'ytd-rich-item-renderer:has(ytd-ad-slot-renderer)',
    'ytd-rich-item-renderer:has(ad-slot-renderer)',
    'ytd-rich-item-renderer:has(ytd-display-ad-renderer)',
    'ytd-rich-item-renderer:has(ytd-promoted-sparkles-web-renderer)',
    'ytd-rich-item-renderer:has(ytd-promoted-video-renderer)',
    'ytd-rich-item-renderer:has(ytd-ad-inline-playback-meta-block-renderer)',
    'ytd-rich-item-renderer:has(ytd-in-feed-ad-layout-renderer)',
    'ytd-rich-item-renderer:has(ad-badge-view-model)',
    'ytd-rich-item-renderer:has(feed-nudge-renderer)',
    'ytd-rich-item-renderer:has([aria-label="Sponsored"])',
    'ytd-rich-item-renderer:has(> #content:empty)',
    'ytd-rich-item-renderer:empty',
    'ytd-rich-item-renderer[is-ad]',
    'ytd-rich-section-renderer:has(ytd-ad-slot-renderer)',
    'ytd-rich-section-renderer:has(ad-slot-renderer)',
    'ytd-rich-section-renderer:has(ytd-banner-promo-renderer)',
    'ytd-rich-section-renderer:has(ytd-statement-banner-renderer)',
    'ytd-rich-section-renderer:has(ytd-brand-video-shelf-renderer)',
    'ytd-rich-section-renderer:has(ytd-inline-survey-renderer)',
    'ytd-video-renderer:has(ytd-ad-slot-renderer)',
    'ytd-compact-video-renderer:has(ytd-ad-slot-renderer)',
    'ytd-ad-slot-renderer',
    'ad-slot-renderer',
    'ytd-in-feed-ad-layout-renderer',
    'ytd-banner-promo-renderer',
    'ytd-statement-banner-renderer',
    '#player-ads',
    '#masthead-ad',
    '.ytp-ad-overlay-container',
    '.ytp-ad-message-container',
    'ytd-promoted-sparkles-web-renderer',
    'ytd-display-ad-renderer',
    'tp-yt-paper-dialog:has(ytd-enforcement-message-view-model)'
  ].join(',')+'{display:none!important;width:0!important;min-width:0!important;height:0!important;margin:0!important;padding:0!important;flex:0 0 0!important;}';
  (document.head||document.documentElement).appendChild(st);
}
function cleanFeedAds(){
  try{
    injectCss();
    var nodes=document.querySelectorAll(
      'ytd-rich-item-renderer:has(ytd-ad-slot-renderer,ad-slot-renderer,ytd-display-ad-renderer,ytd-promoted-sparkles-web-renderer,ytd-promoted-video-renderer,ytd-ad-inline-playback-meta-block-renderer,ytd-in-feed-ad-layout-renderer,ad-badge-view-model,feed-nudge-renderer,[aria-label="Sponsored"]),ytd-rich-item-renderer[is-ad],ytd-rich-section-renderer:has(ytd-ad-slot-renderer,ad-slot-renderer,ytd-banner-promo-renderer,ytd-statement-banner-renderer,ytd-brand-video-shelf-renderer,ytd-inline-survey-renderer)'
    );
    for(var i=0;i<nodes.length;i++){nodes[i].remove();}
    var hasGhost=!!document.querySelector('ytd-ghost-grid-renderer');
    if(!hasGhost){
      var cards=document.querySelectorAll('ytd-rich-item-renderer');
      var toRemove=[];
      for(var j=0;j<cards.length;j++){
        var c=cards[j];
        if(c.childElementCount>0 && !c.querySelector('ytd-rich-grid-media,ytd-rich-grid-slim-media,yt-lockup-view-model,ytd-reel-item-renderer,ytd-video-renderer,a#thumbnail,img#img')){
          toRemove.push(c);
        }
      }
      for(var k=0;k<toRemove.length;k++){toRemove[k].remove();}
    }
  }catch(_){}
}
// Fast, ~0.01ms ad skipper (never scans the full feed DOM)
function fastSkipAd(){
  var p=document.querySelector('.html5-video-player');
  if(!p)return;
  var skipBtn=document.querySelector('.ytp-skip-ad-button,.ytp-ad-skip-button,.ytp-ad-skip-button-modern');
  if(skipBtn){try{skipBtn.click();}catch(_){}}
  if(p.classList.contains('ad-showing')||p.classList.contains('ad-interrupting')){
    var v=p.querySelector('video');
    if(v){
      try{
        v.muted=true;
        v.playbackRate=16;
        if(isFinite(v.duration)&&v.duration>0){
          v.currentTime=v.duration;
        }
        v.dispatchEvent(new Event('ended'));
      }catch(_){}
    }
  }
}
var __cleanTimer=0;
function scheduleClean(){
  fastSkipAd();
  if(__cleanTimer)return;
  __cleanTimer=setTimeout(function(){__cleanTimer=0;cleanFeedAds();},650);
}
injectCss();
if(document.documentElement){
  new MutationObserver(scheduleClean).observe(document.documentElement,{childList:true,subtree:true,attributes:true,attributeFilter:['class']});
}
setInterval(fastSkipAd,500);
setInterval(cleanFeedAds,3000);
})();"#;
        let yt_code = CefString::from(yt_script);
        let yt_url = CefString::from("adblock://youtube");
        frame.execute_java_script(Some(&yt_code), Some(&yt_url), 1);
    }

    if url.contains("instagram.com/") {
        let ig_script = r#"(function(){
if(window.__shizuIgMediaHelper)return;
window.__shizuIgMediaHelper=true;
function attachFallback(v){
  if(!v||v.__shizuMpvHooked)return;
  v.__shizuMpvHooked=true;
  v.addEventListener('error',function(){
    var err=v.error;
    if(!err||(err.code!==3&&err.code!==4))return;
    var src=v.currentSrc||v.src||'';
    var target=(!src||src.indexOf('blob:')===0)?window.location.href:src;
    if(!target||target.indexOf('http')!==0)return;
    var host=v.parentElement;
    if(!host||host.querySelector('.__shizu_mpv_btn'))return;
    var btn=document.createElement('button');
    btn.type='button';
    btn.className='__shizu_mpv_btn';
    btn.textContent='Open video in mpv (H.264/AAC)';
    btn.style.cssText='position:absolute;bottom:14px;right:14px;z-index:999999;padding:6px 10px;border-radius:6px;border:1px solid rgba(255,255,255,0.2);background:rgba(16,16,20,0.88);color:#f4f4f6;font:12px/1.2 system-ui,sans-serif;cursor:pointer;';
    btn.addEventListener('click',function(e){
      e.preventDefault();e.stopPropagation();
      window.location.href='shizu://mpv-play?url='+encodeURIComponent(target);
    });
    if(getComputedStyle(host).position==='static')host.style.position='relative';
    host.appendChild(btn);
  });
}
function scanVideos(){
  var vids=document.querySelectorAll('video');
  for(var i=0;i<vids.length;i++)attachFallback(vids[i]);
}
scanVideos();
new MutationObserver(scanVideos).observe(document.documentElement,{childList:true,subtree:true});
})();"#;
        let ig_code = CefString::from(ig_script);
        let ig_url = CefString::from("shizu://ig-media-helper");
        frame.execute_java_script(Some(&ig_code), Some(&ig_url), 1);
    }

    if url.starts_with("https://chromewebstore.google.com")
        || url.starts_with("https://chrome.google.com/webstore")
    {
        let cws_script = r#"(function(){
if(window.__shizuCwsInstalled)return;
window.__shizuCwsInstalled=true;
function extractExtId(){
  var parts=location.pathname.split('/').filter(Boolean);
  for(var i=parts.length-1;i>=0;i--){
    if(/^[a-p]{32}$/i.test(parts[i]))return parts[i].toLowerCase();
  }
  return null;
}
function ensureBanner(){
  var id=extractExtId();
  var bar=document.getElementById('__shizu_cws_bar');
  if(!id){if(bar)bar.remove();return;}
  if(bar&&bar.dataset.extId===id)return;
  if(!bar){
    bar=document.createElement('div');
    bar.id='__shizu_cws_bar';
    bar.style.cssText='position:fixed;top:12px;right:16px;z-index:2147483647;display:flex;align-items:center;gap:10px;padding:10px 14px;border-radius:10px;background:rgba(24,24,28,0.96);color:#f4f4f6;border:1px solid rgba(255,255,255,0.16);box-shadow:0 8px 24px rgba(0,0,0,0.45);font:13px/1.3 system-ui,sans-serif;';
    var txt=document.createElement('span');
    txt.textContent='Shizu Extensions:';
    var btn=document.createElement('button');
    btn.type='button';
    btn.textContent='Install via Shizu Extensions';
    btn.style.cssText='cursor:pointer;padding:6px 12px;border-radius:6px;border:0;background:#5e9bff;color:#0b0d12;font-weight:600;font-size:12.5px;';
    btn.addEventListener('click',function(){
      var cur=extractExtId();
      if(cur)window.location.href='shizu://install-ext/'+cur;
    });
    bar.appendChild(txt);
    bar.appendChild(btn);
    (document.body||document.documentElement).appendChild(bar);
  }
  bar.dataset.extId=id;
}
document.addEventListener('click',function(e){
  var t=e.target&&e.target.closest?e.target.closest('button,[role="button"]'):null;
  if(!t)return;
  var label=(t.innerText||t.textContent||'').trim().toLowerCase();
  if(label.indexOf('add to chrome')!==-1||label.indexOf('remove from chrome')!==-1){
    var id=extractExtId();
    if(id){
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      window.location.href='shizu://install-ext/'+id;
    }
  }
},true);
setInterval(ensureBanner,700);
ensureBanner();
})();"#;
        let cws_code = CefString::from(cws_script);
        let cws_url = CefString::from("shizu://cws-helper");
        frame.execute_java_script(Some(&cws_code), Some(&cws_url), 1);
    }

    let cosmetic = adblock.url_cosmetic_resources(url);
    if !cosmetic.injected_script.is_empty() {
        let script_url = CefString::from("adblock://scriptlet");
        let code = CefString::from(cosmetic.injected_script.as_str());
        frame.execute_java_script(Some(&code), Some(&script_url), 1);
    }
    if cosmetic.hide_selectors.is_empty() {
        return;
    }

    const PREFIX: &str = "(function(){var s=document.getElementById('__adblock_cosmetic');if(!s){s=document.createElement('style');s.id='__adblock_cosmetic';(document.head||document.documentElement).appendChild(s);}s.textContent='";
    const SUFFIX: &str = "{display:none!important;}';})();";
    let mut script = String::with_capacity(PREFIX.len() + SUFFIX.len() + 2048);
    script.push_str(PREFIX);
    for (idx, sel) in cosmetic.hide_selectors.into_iter().take(1500).enumerate() {
        if idx > 0 {
            script.push(',');
        }
        for ch in sel.chars() {
            match ch {
                '\\' => script.push_str("\\\\"),
                '\'' => script.push_str("\\'"),
                '\n' => script.push_str("\\n"),
                '\r' => {}
                _ => script.push(ch),
            }
        }
    }
    script.push_str(SUFFIX);
    let code = CefString::from(script.as_str());
    let script_url = CefString::from("adblock://cosmetic");
    frame.execute_java_script(Some(&code), Some(&script_url), 1);
}

wrap_life_span_handler! {
    struct OsrLifeSpanHandler {
        tab_id: TabId,
        shared: SharedState,
    }

    impl LifeSpanHandler {
        fn on_before_popup(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _popup_id: i32,
            target_url: Option<&CefString>,
            _target_frame_name: Option<&CefString>,
            _target_disposition: WindowOpenDisposition,
            _user_gesture: i32,
            _popup_features: Option<&PopupFeatures>,
            _window_info: Option<&mut WindowInfo>,
            _client: Option<&mut Option<Client>>,
            _settings: Option<&mut BrowserSettings>,
            _extra_info: Option<&mut Option<DictionaryValue>>,
            _no_javascript_access: Option<&mut i32>,
        ) -> i32 {
            // Route CRX / chrome://extensions / shizu://install-ext links internally.
            // Allow genuine NEW_POPUP windows (window.open, Google OAuth, YouTube popouts)
            // to open as standalone Chrome-style popups so window.opener stays intact.
            if let Some(url) = target_url.map(|s| s.to_string()) {
                let trimmed = url.trim();
                let lower = trimmed.to_ascii_lowercase();
                if lower.starts_with("shizu://install-ext/")
                    || lower.contains("clients2.google.com/service/update2/crx")
                    || lower.ends_with(".crx")
                {
                    if let Some(id) = crate::config::extract_webstore_extension_id(trimmed) {
                        self.shared
                            .inner
                            .lock()
                            .unwrap()
                            .pending_webstore_installs
                            .push(id);
                    } else {
                        self.shared
                            .inner
                            .lock()
                            .unwrap()
                            .pending_popups
                            .push(("browser://extensions".to_owned(), true));
                    }
                    let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                    return 1;
                }
                if lower.starts_with("chrome://extensions") {
                    self.shared
                        .inner
                        .lock()
                        .unwrap()
                        .pending_popups
                        .push(("browser://extensions".to_owned(), true));
                    let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                    return 1;
                }
                if _target_disposition == WindowOpenDisposition::NEW_POPUP
                    && !trimmed.is_empty()
                {
                    let (req_w, req_h) = _popup_features
                        .map(|pf| {
                            let w = if pf.width_set != 0 && pf.width > 0 {
                                pf.width.clamp(320, 1400)
                            } else {
                                520
                            };
                            let h = if pf.height_set != 0 && pf.height > 0 {
                                pf.height.clamp(320, 1000)
                            } else {
                                680
                            };
                            (w, h)
                        })
                        .unwrap_or((520, 680));
                    if let Some(wi) = _window_info {
                        wi.windowless_rendering_enabled = 0;
                        wi.shared_texture_enabled = 0;
                        wi.runtime_style = RuntimeStyle::ALLOY;
                        wi.bounds = cef::Rect {
                            x: wi.bounds.x,
                            y: wi.bounds.y,
                            width: req_w,
                            height: req_h,
                        };
                        wi.window_name = CefString::from("Shizu Popup");
                    }
                    if let Some(settings) = _settings {
                        settings.windowless_frame_rate = 60;
                    }
                    // Replace client with a dedicated non-OSR popup client so the windowed
                    // popup never inherits OsrRenderHandler or overwrites self.tab_id's browser.
                    if let Some(client_out) = _client {
                        *client_out = Some(StandalonePopupClient::new(
                            StandalonePopupLifeSpanHandler::new(),
                        ));
                    }
                    if std::env::var_os("SHIZU_DEBUG_POPUP").is_some() {
                        eprintln!(
                            "[shizu] on_before_popup: NEW_POPUP url={trimmed} style=ALLOY size=({req_w}x{req_h})"
                        );
                    }
                    return 0;
                }
                if !trimmed.is_empty() && trimmed != "about:blank" {
                    let activate =
                        _target_disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB;
                    self.shared
                        .inner
                        .lock()
                        .unwrap()
                        .pending_popups
                        .push((url, activate));
                    let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                }
            }
            1
        }

        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(browser) = browser {
                let is_active = {
                    let mut guard = self.shared.inner.lock().unwrap();
                    let active = guard.is_active(self.tab_id);
                    if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                        tb.browser = Some(browser.clone());
                    }
                    active
                };
                if !is_active {
                    if let Some(host) = browser.host() {
                        host.was_hidden(1);
                    }
                }
            }
        }
    }
}

wrap_resource_request_handler! {
    struct OsrResourceRequestHandler {
        tab_id: TabId,
        shared: SharedState,
        adblock: Arc<AdblockEngine>,
    }

    impl ResourceRequestHandler {
        fn on_before_resource_load(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            _callback: Option<&mut Callback>,
        ) -> ReturnValue {
            let Some(req) = request else {
                return ReturnValue::CONTINUE;
            };
            let rt = req.resource_type();
            if rt == ResourceType::MAIN_FRAME {
                {
                    let mut guard = self.shared.inner.lock().unwrap();
                    if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                        tb.blocked_count = 0;
                        tb.blocked_dirty = true;
                    }
                }
                self.shared.notify_if_active(self.tab_id);
            }

            let url = CefString::from(&req.url()).to_string();
            let lower_url = url.to_ascii_lowercase();
            // Never run adblock/request hooks on extension pages or resources.
            if lower_url.starts_with("chrome-extension://") {
                return ReturnValue::CONTINUE;
            }
            if rt == ResourceType::MEDIA
                && (lower_url.contains("cdninstagram.com")
                    || lower_url.contains("fbcdn.net")
                    || lower_url.contains("instagram.com"))
            {
                return ReturnValue::CONTINUE;
            }
            let mut source_url = CefString::from(&req.first_party_for_cookies()).to_string();
            if !(source_url.starts_with("http://") || source_url.starts_with("https://")) {
                if let Some(f) = _frame.as_deref() {
                    let frame_url = CefString::from(&f.url()).to_string();
                    if frame_url.starts_with("http://") || frame_url.starts_with("https://") {
                        source_url = frame_url;
                    }
                }
            }
            if !(source_url.starts_with("http://") || source_url.starts_with("https://")) {
                let ref_url = CefString::from(&req.referrer_url()).to_string();
                if ref_url.starts_with("http://") || ref_url.starts_with("https://") {
                    source_url = ref_url;
                }
            }
            let method = CefString::from(&req.method()).to_string();
            let rtype = resource_type_str(rt);

            let source_host = extract_host_lower(&source_url);
            let req_host = extract_host_lower(&url);
            let is_third_party = source_host
                .as_deref()
                .zip(req_host.as_deref())
                .is_some_and(|(s, r)| s != r && !r.ends_with(&format!(".{s}")));

            let shields = source_host
                .as_deref()
                .and_then(|h| {
                    self.shared
                        .inner
                        .lock()
                        .unwrap()
                        .cached_site_shields
                        .get(h)
                        .cloned()
                })
                .unwrap_or_default();

            if !shields.enabled {
                return ReturnValue::CONTINUE;
            }

            if shields.block_third_party_cookies && is_third_party {
                req.set_header_by_name(
                    Some(&CefString::from("Cookie")),
                    Some(&CefString::from("")),
                    1,
                );
            }

            let record_block = || {
                {
                    let mut guard = self.shared.inner.lock().unwrap();
                    if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                        tb.blocked_count = tb.blocked_count.saturating_add(1);
                        tb.blocked_dirty = true;
                    }
                }
                self.shared.notify_if_active(self.tab_id);
                ReturnValue::CANCEL
            };

            if shields.block_scripts && rt == ResourceType::SCRIPT {
                return record_block();
            }

            if shields.block_fingerprinting && is_third_party && is_fingerprinting_request(&lower_url)
            {
                return record_block();
            }

            if shields.trackers_mode == crate::config::TrackerBlockMode::Allow {
                return ReturnValue::CONTINUE;
            }

            if shields.trackers_mode == crate::config::TrackerBlockMode::Aggressive
                && is_third_party
                && rt == ResourceType::PING
            {
                return record_block();
            }

            if self
                .adblock
                .should_block_bool(&url, &source_url, rtype, &method)
            {
                record_block()
            } else {
                ReturnValue::CONTINUE
            }
        }
    }
}

wrap_request_handler! {
    struct OsrRequestHandler {
        tab_id: TabId,
        shared: SharedState,
        adblock: Arc<AdblockEngine>,
    }

    impl RequestHandler {
        fn on_before_browse(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            request: Option<&mut Request>,
            user_gesture: i32,
            is_redirect: i32,
        ) -> i32 {
            if let Some(req) = request {
                let url = CefString::from(&req.url()).to_string();
                let lower = url.to_ascii_lowercase();
                if lower.starts_with("shizu://mpv-play?url=") {
                    if user_gesture != 0 && is_redirect == 0 {
                        let encoded = &url["shizu://mpv-play?url=".len()..];
                        let decoded = percent_decode(encoded);
                        if let Some(target) = resolve_mpv_target_url(&decoded, "")
                            .and_then(|t| crate::ipc::validate_ipc_url(&t))
                        {
                            self.shared
                                .inner
                                .lock()
                                .unwrap()
                                .pending_external_protocols
                                .push(target);
                            let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                        }
                    }
                    return 1;
                }
                if lower.starts_with("shizu://install-ext/") {
                    if user_gesture != 0 && is_redirect == 0 {
                        if let Some(id) = crate::config::extract_webstore_extension_id(&url) {
                            self.shared
                                .inner
                                .lock()
                                .unwrap()
                                .pending_webstore_installs
                                .push(id);
                            let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                        }
                    }
                    return 1;
                }
                if lower.starts_with("chrome://extensions") {
                    self.shared
                        .inner
                        .lock()
                        .unwrap()
                        .pending_internal_navs
                        .push((self.tab_id, "browser://extensions".to_owned()));
                    let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                    return 1;
                }
                if lower.contains("clients2.google.com/service/update2/crx")
                    || lower.ends_with(".crx")
                {
                    if let Some(id) = crate::config::extract_webstore_extension_id(&url) {
                        self.shared
                            .inner
                            .lock()
                            .unwrap()
                            .pending_webstore_installs
                            .push(id);
                        let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                    }
                    return 1;
                }
                if crate::config::is_external_protocol_url(&url) {
                    self.shared
                        .inner
                        .lock()
                        .unwrap()
                        .pending_external_protocols
                        .push(url);
                    let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                    return 1;
                }
            }
            0
        }

        fn on_open_urlfrom_tab(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            target_url: Option<&CefString>,
            target_disposition: WindowOpenDisposition,
            _user_gesture: i32,
        ) -> i32 {
            let Some(url) = target_url.map(|s| s.to_string()) else {
                return 0;
            };
            let trimmed = url.trim();
            if trimmed.is_empty() || trimmed == "about:blank" {
                return 0;
            }
            match target_disposition {
                WindowOpenDisposition::NEW_BACKGROUND_TAB
                | WindowOpenDisposition::NEW_FOREGROUND_TAB
                | WindowOpenDisposition::NEW_WINDOW => {
                    let activate =
                        target_disposition != WindowOpenDisposition::NEW_BACKGROUND_TAB;
                    self.shared
                        .inner
                        .lock()
                        .unwrap()
                        .pending_popups
                        .push((url, activate));
                    let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                    1
                }
                _ => 0,
            }
        }

        fn on_render_process_terminated(
            &self,
            browser: Option<&mut Browser>,
            status: TerminationStatus,
            error_code: i32,
            error_string: Option<&CefString>,
        ) {
            let status_label = match status {
                TerminationStatus::ABNORMAL_TERMINATION => "ABNORMAL_TERMINATION",
                TerminationStatus::PROCESS_WAS_KILLED => "PROCESS_WAS_KILLED",
                TerminationStatus::PROCESS_CRASHED => "PROCESS_CRASHED",
                TerminationStatus::PROCESS_OOM => "PROCESS_OOM",
                TerminationStatus::LAUNCH_FAILED => "LAUNCH_FAILED",
                _ => "UNKNOWN_TERMINATION",
            };
            let url = browser
                .and_then(|b| b.main_frame())
                .map(|f| CefString::from(&f.url()).to_string())
                .unwrap_or_default();
            let err_msg = error_string
                .map(|s| s.to_string())
                .unwrap_or_default();
            let reason = format!(
                "Renderer terminated ({status_label}, code {error_code}){}{}",
                if err_msg.is_empty() { "" } else { ": " },
                err_msg
            );
            let line = format!("[shizu-crash] tab={:?} url={url} {reason}\n", self.tab_id);
            eprint!("{line}");
            let log_path = crate::storage::profile_data_dir().join("crash.log");
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_path)
            {
                use std::io::Write;
                let _ = f.write_all(line.as_bytes());
            }
            {
                let mut guard = self.shared.inner.lock().unwrap();
                guard.pending_crashes.push((self.tab_id, reason));
            }
            self.shared.notify_if_active(self.tab_id);
        }

        fn resource_request_handler(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _request: Option<&mut Request>,
            _is_navigation: i32,
            _is_download: i32,
            _request_initiator: Option<&CefString>,
            _disable_default_handling: Option<&mut i32>,
        ) -> Option<ResourceRequestHandler> {
            Some(OsrResourceRequestHandler::new(
                self.tab_id,
                self.shared.clone(),
                Arc::clone(&self.adblock),
            ))
        }
    }
}

wrap_find_handler! {
    struct OsrFindHandler {
        tab_id: TabId,
        shared: SharedState,
    }

    impl FindHandler {
        fn on_find_result(
            &self,
            _browser: Option<&mut Browser>,
            _identifier: i32,
            count: i32,
            _selection_rect: Option<&Rect>,
            active_match_ordinal: i32,
            _final_update: i32,
        ) {
            {
                let mut guard = self.shared.inner.lock().unwrap();
                if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                    tb.pending_find = Some(FindResult {
                        active_match: active_match_ordinal.max(0),
                        total_matches: count.max(0),
                    });
                }
            }
            self.shared.notify_if_active(self.tab_id);
        }
    }
}

wrap_context_menu_handler! {
    struct OsrContextMenuHandler {
        tab_id: TabId,
        shared: SharedState,
    }

    impl ContextMenuHandler {
        fn on_before_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
        ) {
            if let Some(model) = model {
                model.clear();
                // Keep at least one item in MenuModel so CEF Alloy guarantees calling `run_context_menu`.
                model.add_item(1, Some(&CefString::from("Shizu")));
            }
            if let Some(p) = params {
                let info = ContextMenuInfo {
                    x: p.xcoord(),
                    y: p.ycoord(),
                    link_url: CefString::from(&p.link_url()).to_string(),
                    src_url: CefString::from(&p.source_url()).to_string(),
                    selection_text: CefString::from(&p.selection_text()).to_string(),
                    is_editable: p.is_editable() != 0,
                    page_url: CefString::from(&p.page_url()).to_string(),
                };
                let mut guard = self.shared.inner.lock().unwrap();
                if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                    tb.staged_context_menu = Some(info);
                }
            }
        }

        fn run_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            _params: Option<&mut ContextMenuParams>,
            _model: Option<&mut MenuModel>,
            callback: Option<&mut RunContextMenuCallback>,
        ) -> i32 {
            if let Some(cb) = callback {
                cb.cancel();
            }
            {
                let mut guard = self.shared.inner.lock().unwrap();
                if let Some(tb) = guard.tabs.get_mut(&self.tab_id) {
                    tb.pending_context_menu = tb.staged_context_menu.take();
                }
            }
            self.shared.notify_if_active(self.tab_id);
            1
        }
    }
}

wrap_download_handler! {
    struct OsrDownloadHandler {
        shared: SharedState,
    }

    impl DownloadHandler {
        fn can_download(
            &self,
            _browser: Option<&mut Browser>,
            url: Option<&CefString>,
            _request_method: Option<&CefString>,
        ) -> i32 {
            if let Some(u) = url.map(|s| s.to_string()) {
                let lower = u.to_ascii_lowercase();
                if lower.contains("clients2.google.com/service/update2/crx")
                    || lower.ends_with(".crx")
                {
                    if let Some(id) = crate::config::extract_webstore_extension_id(&u) {
                        self.shared
                            .inner
                            .lock()
                            .unwrap()
                            .pending_webstore_installs
                            .push(id);
                        let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                    }
                    return 0;
                }
            }
            1
        }

        fn on_before_download(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            suggested_name: Option<&CefString>,
            callback: Option<&mut BeforeDownloadCallback>,
        ) -> i32 {
            let custom_dir = self
                .shared
                .inner
                .lock()
                .unwrap()
                .cached_download_dir
                .clone();
            let dir = if custom_dir.trim().is_empty() {
                downloads_dir()
            } else {
                std::path::PathBuf::from(custom_dir.trim())
            };
            let _ = std::fs::create_dir_all(&dir);
            let suggested = suggested_name
                .map(|s| s.to_string())
                .unwrap_or_else(|| "download.bin".to_owned());
            let target_path = unique_download_path(&dir, &suggested);
            let path_str = target_path.to_string_lossy().into_owned();

            let mut dl_meta: Option<(u32, String, String, u64)> = None;
            if let Some(item) = download_item {
                let id = item.id();
                let url = CefString::from(&item.url()).to_string();
                let ts = crate::storage::now_unix_secs();
                let filename = target_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&suggested)
                    .to_owned();
                let entry = DownloadEntry {
                    id,
                    filename: filename.clone(),
                    url: url.clone(),
                    path: target_path.clone(),
                    received_bytes: item.received_bytes(),
                    total_bytes: item.total_bytes(),
                    speed_bps: item.current_speed(),
                    is_paused: false,
                    state: DownloadState::InProgress,
                    timestamp_unix: ts,
                };
                self.shared.inner.lock().unwrap().pending_downloads.push(entry);
                let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
                dl_meta = Some((id, url, filename, ts));
            }

            if let Some(cb) = callback {
                let (ask_where_to_save, parallel_mgr) = {
                    let g = self.shared.inner.lock().unwrap();
                    (g.cached_ask_where_to_save, g.parallel_downloads.clone())
                };
                let parallel_enabled = !ask_where_to_save
                    && crate::storage::load_settings().parallel_downloads
                    && dl_meta
                        .as_ref()
                        .is_some_and(|(_, u, _, _)| u.starts_with("http://") || u.starts_with("https://"));
                if ask_where_to_save {
                    let cb_clone = cb.clone();
                    std::thread::spawn(move || {
                        if let Some(chosen) = pick_save_file_native(&path_str) {
                            let cef_path = CefString::from(chosen.as_str());
                            cb_clone.cont(Some(&cef_path), 0);
                        }
                    });
                } else if parallel_enabled {
                    let cb_clone = cb.clone();
                    let proxy = self.shared.proxy.clone();
                    let target_for_par = target_path.clone();
                    let (id, url, filename, ts) = dl_meta.expect("checked is_some_and");
                    std::thread::spawn(move || {
                        if let Some(probe) = crate::downloads::probe_parallel_range(&url) {
                            let cb_fb = cb_clone.clone();
                            let path_fb = path_str.clone();
                            let proxy_fb = proxy.clone();
                            parallel_mgr.start_download(
                                id,
                                url,
                                filename,
                                target_for_par,
                                probe,
                                ts,
                                move || {
                                    let cef_path = CefString::from(path_fb.as_str());
                                    cb_fb.cont(Some(&cef_path), 0);
                                    let _ = proxy_fb.send_event(AppEvent::CefDirty);
                                },
                            );
                            let _ = proxy.send_event(AppEvent::CefDirty);
                        } else {
                            let cef_path = CefString::from(path_str.as_str());
                            cb_clone.cont(Some(&cef_path), 0);
                        }
                    });
                } else {
                    let cef_path = CefString::from(path_str.as_str());
                    cb.cont(Some(&cef_path), 0);
                }
                return 1;
            }
            0
        }

        fn on_download_updated(
            &self,
            _browser: Option<&mut Browser>,
            download_item: Option<&mut DownloadItem>,
            callback: Option<&mut DownloadItemCallback>,
        ) {
            let Some(item) = download_item else {
                return;
            };
            let id = item.id();
            let full_path = PathBuf::from(CefString::from(&item.full_path()).to_string());
            let filename = full_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("download")
                .to_owned();
            let is_complete = item.is_complete() != 0;
            let is_canceled = item.is_canceled() != 0 || item.is_interrupted() != 0;
            let is_paused = !is_complete && !is_canceled && item.is_in_progress() == 0;
            let state = if is_complete {
                DownloadState::Completed
            } else if is_canceled {
                DownloadState::Canceled
            } else {
                DownloadState::InProgress
            };
            let entry = DownloadEntry {
                id,
                filename,
                url: CefString::from(&item.url()).to_string(),
                path: full_path,
                received_bytes: item.received_bytes(),
                total_bytes: item.total_bytes(),
                speed_bps: item.current_speed(),
                is_paused,
                state,
                timestamp_unix: crate::storage::now_unix_secs(),
            };
            {
                let mut guard = self.shared.inner.lock().unwrap();
                if state == DownloadState::InProgress {
                    if let Some(cb) = callback {
                        guard.download_callbacks.insert(id, cb.clone());
                    }
                } else {
                    guard.download_callbacks.remove(&id);
                }
                guard.pending_downloads.push(entry);
            }
            let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
        }
    }
}

wrap_dialog_handler! {
    struct OsrDialogHandler;

    impl DialogHandler {
        fn on_file_dialog(
            &self,
            _browser: Option<&mut Browser>,
            mode: FileDialogMode,
            title: Option<&CefString>,
            default_file_path: Option<&CefString>,
            _accept_filters: Option<&mut CefStringList>,
            _accept_extensions: Option<&mut CefStringList>,
            _accept_descriptions: Option<&mut CefStringList>,
            callback: Option<&mut FileDialogCallback>,
        ) -> i32 {
            let Some(cb) = callback else {
                return 0;
            };
            let cb_clone = cb.clone();
            let title_str = title.map(|s| s.to_string()).unwrap_or_default();
            let default_path = default_file_path.map(|s| s.to_string()).unwrap_or_default();
            let raw_mode = *mode.as_ref();

            std::thread::spawn(move || {
                let paths = pick_files_native(raw_mode, &title_str, &default_path);
                if paths.is_empty() {
                    cb_clone.cancel();
                } else {
                    let mut list = CefStringList::new();
                    for p in &paths {
                        list.append(p.as_str());
                    }
                    cb_clone.cont(Some(&mut list));
                }
            });
            1
        }
    }
}

wrap_permission_handler! {
    struct OsrPermissionHandler {
        shared: SharedState,
    }

    impl PermissionHandler {
        fn on_request_media_access_permission(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut MediaAccessCallback>,
        ) -> i32 {
            let Some(cb) = callback else {
                return 0;
            };
            let origin = requesting_origin
                .map(|s| s.to_string())
                .unwrap_or_else(|| "this site".to_owned());
            let (perm_key, label) = describe_media_permissions(requested_permissions);

            let cached_dec = self
                .shared
                .inner
                .lock()
                .unwrap()
                .site_permission(&origin, &perm_key);
            if let Some(decision) = cached_dec {
                match decision {
                    crate::config::PermissionDecision::Allow => cb.cont(requested_permissions),
                    crate::config::PermissionDecision::Block => cb.cancel(),
                }
                return 1;
            }

            let id = {
                let mut guard = self.shared.inner.lock().unwrap();
                guard.next_prompt_id = guard.next_prompt_id.wrapping_add(1).max(1);
                let id = guard.next_prompt_id;
                guard.permission_callbacks.insert(
                    id,
                    PendingPermCallback::Media {
                        callback: cb.clone(),
                        requested_mask: requested_permissions,
                    },
                );
                guard.pending_permissions.push(PendingPermissionRequest {
                    id,
                    origin,
                    perm_key,
                    label,
                });
                id
            };
            let _ = id;
            let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
            1
        }

        fn on_show_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            prompt_id: u64,
            requesting_origin: Option<&CefString>,
            requested_permissions: u32,
            callback: Option<&mut PermissionPromptCallback>,
        ) -> i32 {
            let Some(cb) = callback else {
                return 0;
            };
            let origin = requesting_origin
                .map(|s| s.to_string())
                .unwrap_or_else(|| "this site".to_owned());
            let (perm_key, label) = describe_prompt_permissions(requested_permissions);

            let cached_dec = self
                .shared
                .inner
                .lock()
                .unwrap()
                .site_permission(&origin, &perm_key);
            if let Some(decision) = cached_dec {
                let res = match decision {
                    crate::config::PermissionDecision::Allow => PermissionRequestResult::ACCEPT,
                    crate::config::PermissionDecision::Block => PermissionRequestResult::DENY,
                };
                cb.cont(res);
                return 1;
            }

            // Auto-grant clipboard access on active tab when the user hasn't explicitly blocked it
            // so web-page Copy buttons (e.g. Gemini's Copy button) work seamlessly in Alloy OSR.
            if (requested_permissions & sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_CLIPBOARD as u32) != 0 {
                cb.cont(PermissionRequestResult::ACCEPT);
                return 1;
            }

            {
                let mut guard = self.shared.inner.lock().unwrap();
                guard
                    .permission_callbacks
                    .insert(prompt_id, PendingPermCallback::Prompt(cb.clone()));
                guard.pending_permissions.push(PendingPermissionRequest {
                    id: prompt_id,
                    origin,
                    perm_key,
                    label,
                });
            }
            let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
            1
        }

        fn on_dismiss_permission_prompt(
            &self,
            _browser: Option<&mut Browser>,
            prompt_id: u64,
            _result: PermissionRequestResult,
        ) {
            let mut guard = self.shared.inner.lock().unwrap();
            guard.permission_callbacks.remove(&prompt_id);
            guard.dismissed_permissions.push(prompt_id);
            let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
        }
    }
}

wrap_jsdialog_handler! {
    struct OsrJsdialogHandler {
        shared: SharedState,
    }

    impl JsdialogHandler {
        fn on_jsdialog(
            &self,
            _browser: Option<&mut Browser>,
            origin_url: Option<&CefString>,
            dialog_type: JsdialogType,
            message_text: Option<&CefString>,
            default_prompt_text: Option<&CefString>,
            callback: Option<&mut JsdialogCallback>,
            _suppress_message: Option<&mut i32>,
        ) -> i32 {
            let Some(cb) = callback else {
                return 0;
            };
            let kind = if dialog_type == JsdialogType::CONFIRM {
                "confirm"
            } else if dialog_type == JsdialogType::PROMPT {
                "prompt"
            } else {
                "alert"
            };
            let mut guard = self.shared.inner.lock().unwrap();
            guard.next_prompt_id = guard.next_prompt_id.wrapping_add(1).max(1);
            let id = guard.next_prompt_id;
            guard.jsdialog_callbacks.insert(id, cb.clone());
            guard.pending_jsdialogs.push(PendingJsDialog {
                id,
                origin: origin_url.map(|s| s.to_string()).unwrap_or_default(),
                kind: kind.to_owned(),
                message: message_text.map(|s| s.to_string()).unwrap_or_default(),
                default_prompt: default_prompt_text.map(|s| s.to_string()).unwrap_or_default(),
            });
            let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
            1
        }

        fn on_before_unload_dialog(
            &self,
            _browser: Option<&mut Browser>,
            message_text: Option<&CefString>,
            _is_reload: i32,
            callback: Option<&mut JsdialogCallback>,
        ) -> i32 {
            let Some(cb) = callback else {
                return 0;
            };
            let mut guard = self.shared.inner.lock().unwrap();
            guard.next_prompt_id = guard.next_prompt_id.wrapping_add(1).max(1);
            let id = guard.next_prompt_id;
            guard.jsdialog_callbacks.insert(id, cb.clone());
            guard.pending_jsdialogs.push(PendingJsDialog {
                id,
                origin: String::new(),
                kind: "beforeunload".to_owned(),
                message: message_text
                    .map(|s| s.to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "Leave this page? Changes you made may not be saved.".to_owned()),
                default_prompt: String::new(),
            });
            let _ = self.shared.proxy.send_event(AppEvent::CefDirty);
            1
        }
    }
}

wrap_life_span_handler! {
    struct ExtPopupLifeSpanHandler {
        shared: SharedState,
    }

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser {
                let bounds = {
                    let mut g = self.shared.inner.lock().unwrap();
                    g.ext_popup_browser = Some(b.clone());
                    g.ext_popup_bounds
                };
                if std::env::var_os("SHIZU_DEBUG_EXT_POPUP").is_some() {
                    eprintln!("[shizu] ext_popup on_after_created: id={}", b.identifier());
                }
                #[cfg(target_os = "linux")]
                if let (Some(host), Some((x, y, w, h))) = (b.host(), bounds) {
                    let xid = host.window_handle() as u64;
                    apply_x11_popup_hints(xid, x, y, w, h);
                }
                #[cfg(not(target_os = "linux"))]
                let _ = bounds;
            }
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser {
                if std::env::var_os("SHIZU_DEBUG_EXT_POPUP").is_some() {
                    eprintln!("[shizu] ext_popup on_before_close: id={}", b.identifier());
                }
                let mut g = self.shared.inner.lock().unwrap();
                let is_same = g
                    .ext_popup_browser
                    .as_ref()
                    .is_some_and(|p| p.identifier() == b.identifier());
                if is_same {
                    g.ext_popup_browser = None;
                    g.ext_popup_activation = None;
                    g.ext_popup_bounds = None;
                }
            }
        }
    }
}

/// Applies cross-compositor X11 popup hints (`_NET_WM_WINDOW_TYPE`, `_MOTIF_WM_HINTS`,
/// `WM_CLASS`, `WM_NAME`, `WM_NORMAL_HINTS`, and `XMoveResizeWindow`) via `libX11.so.6`.
/// Safely no-ops on pure Wayland or if the display/window handle is unavailable.
#[cfg(target_os = "linux")]
fn apply_x11_popup_hints(xid: u64, x: i32, y: i32, w: i32, h: i32) {
    use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};

    if xid == 0 {
        return;
    }
    let display = cef::get_xdisplay() as *mut c_void;
    if display.is_null() {
        return;
    }

    type FnInternAtom = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong;
    type FnChangeProperty = unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        c_ulong,
        c_ulong,
        c_int,
        c_int,
        *const c_uchar,
        c_int,
    ) -> c_int;
    type FnMoveResizeWindow =
        unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int, c_uint, c_uint) -> c_int;
    type FnFlush = unsafe extern "C" fn(*mut c_void) -> c_int;

    #[repr(C)]
    struct MotifWmHints {
        flags: c_ulong,
        functions: c_ulong,
        decorations: c_ulong,
        input_mode: c_long,
        status: c_ulong,
    }

    #[repr(C)]
    struct XSizeHints {
        flags: c_long,
        x: c_int,
        y: c_int,
        width: c_int,
        height: c_int,
        min_width: c_int,
        min_height: c_int,
        max_width: c_int,
        max_height: c_int,
        width_inc: c_int,
        height_inc: c_int,
        min_aspect: [c_int; 2],
        max_aspect: [c_int; 2],
        base_width: c_int,
        base_height: c_int,
        win_gravity: c_int,
    }

    const XA_ATOM: c_ulong = 4;
    const XA_STRING: c_ulong = 31;
    const XA_WM_CLASS: c_ulong = 67;
    const XA_WM_NAME: c_ulong = 39;
    const XA_WM_NORMAL_HINTS: c_ulong = 40;
    const XA_WM_SIZE_HINTS: c_ulong = 41;
    const PROP_MODE_REPLACE: c_int = 0;

    unsafe {
        let lib = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if lib.is_null() {
            return;
        }
        let p_intern = libc::dlsym(lib, c"XInternAtom".as_ptr());
        let p_change = libc::dlsym(lib, c"XChangeProperty".as_ptr());
        let p_moveresize = libc::dlsym(lib, c"XMoveResizeWindow".as_ptr());
        let p_flush = libc::dlsym(lib, c"XFlush".as_ptr());
        if p_intern.is_null() || p_change.is_null() || p_moveresize.is_null() || p_flush.is_null() {
            libc::dlclose(lib);
            return;
        }
        let x_intern_atom: FnInternAtom = std::mem::transmute(p_intern);
        let x_change_property: FnChangeProperty = std::mem::transmute(p_change);
        let x_move_resize: FnMoveResizeWindow = std::mem::transmute(p_moveresize);
        let x_flush: FnFlush = std::mem::transmute(p_flush);
        let win = xid as c_ulong;

        // 1. _NET_WM_WINDOW_TYPE = _NET_WM_WINDOW_TYPE_DIALOG (floating popup across WMs)
        let wt_atom = x_intern_atom(display, c"_NET_WM_WINDOW_TYPE".as_ptr(), 0);
        let dlg_atom = x_intern_atom(display, c"_NET_WM_WINDOW_TYPE_DIALOG".as_ptr(), 0);
        if wt_atom != 0 && dlg_atom != 0 {
            x_change_property(
                display,
                win,
                wt_atom,
                XA_ATOM,
                32,
                PROP_MODE_REPLACE,
                (&dlg_atom as *const c_ulong).cast(),
                1,
            );
        }

        // 2. _MOTIF_WM_HINTS: flags=MWM_HINTS_DECORATIONS (2), decorations=0 (frameless)
        let motif_atom = x_intern_atom(display, c"_MOTIF_WM_HINTS".as_ptr(), 0);
        if motif_atom != 0 {
            let hints = MotifWmHints {
                flags: 2,
                functions: 0,
                decorations: 0,
                input_mode: 0,
                status: 0,
            };
            x_change_property(
                display,
                win,
                motif_atom,
                motif_atom,
                32,
                PROP_MODE_REPLACE,
                (&hints as *const MotifWmHints).cast(),
                5,
            );
        }

        // 3. WM_CLASS & WM_NAME for clean compositor identification
        let wm_class = b"shizu-ext-popup\0Shizu Extension Popup\0";
        x_change_property(
            display,
            win,
            XA_WM_CLASS,
            XA_STRING,
            8,
            PROP_MODE_REPLACE,
            wm_class.as_ptr(),
            wm_class.len() as c_int,
        );
        let wm_name = b"Shizu Extension Popup";
        x_change_property(
            display,
            win,
            XA_WM_NAME,
            XA_STRING,
            8,
            PROP_MODE_REPLACE,
            wm_name.as_ptr(),
            wm_name.len() as c_int,
        );

        // 4. WM_NORMAL_HINTS (PPosition | PSize | PMinSize | PMaxSize) + XMoveResizeWindow
        // Allow dynamic extension popup sizing (Chromium limits: 200x120 .. 800x600).
        let size_hints = XSizeHints {
            flags: (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5),
            x,
            y,
            width: w,
            height: h,
            min_width: 200,
            min_height: 120,
            max_width: 800,
            max_height: 600,
            width_inc: 0,
            height_inc: 0,
            min_aspect: [0, 0],
            max_aspect: [0, 0],
            base_width: w,
            base_height: h,
            win_gravity: 0,
        };
        x_change_property(
            display,
            win,
            XA_WM_NORMAL_HINTS,
            XA_WM_SIZE_HINTS,
            32,
            PROP_MODE_REPLACE,
            (&size_hints as *const XSizeHints).cast(),
            18,
        );
        x_move_resize(display, win, x, y, w.max(1) as c_uint, h.max(1) as c_uint);
        x_flush(display);
        libc::dlclose(lib);
    }
}

/// Resizes an existing X11 extension popup window dynamically while keeping it within
/// screen bounds so growing right/down never clips off-screen.
#[cfg(target_os = "linux")]
fn resize_x11_popup_window(xid: u64, x: i32, y: i32, w: i32, h: i32) {
    use std::ffi::{c_int, c_uint, c_ulong, c_void};

    if xid == 0 {
        return;
    }
    let display = cef::get_xdisplay() as *mut c_void;
    if display.is_null() {
        return;
    }
    type FnMoveResizeWindow =
        unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int, c_uint, c_uint) -> c_int;
    type FnFlush = unsafe extern "C" fn(*mut c_void) -> c_int;
    type FnDefaultScreen = unsafe extern "C" fn(*mut c_void) -> c_int;
    type FnDisplayDim = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;

    unsafe {
        let lib = libc::dlopen(c"libX11.so.6".as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL);
        if lib.is_null() {
            return;
        }
        let p_moveresize = libc::dlsym(lib, c"XMoveResizeWindow".as_ptr());
        let p_flush = libc::dlsym(lib, c"XFlush".as_ptr());
        let p_screen = libc::dlsym(lib, c"XDefaultScreen".as_ptr());
        let p_dw = libc::dlsym(lib, c"XDisplayWidth".as_ptr());
        let p_dh = libc::dlsym(lib, c"XDisplayHeight".as_ptr());
        if p_moveresize.is_null() || p_flush.is_null() {
            libc::dlclose(lib);
            return;
        }
        let x_move_resize: FnMoveResizeWindow = std::mem::transmute(p_moveresize);
        let x_flush: FnFlush = std::mem::transmute(p_flush);

        let (mut cx, mut cy) = (x, y);
        let mut cw = w.clamp(200, 800);
        let mut ch = h.clamp(120, 600);
        if !p_screen.is_null() && !p_dw.is_null() && !p_dh.is_null() {
            let x_screen: FnDefaultScreen = std::mem::transmute(p_screen);
            let x_dw: FnDisplayDim = std::mem::transmute(p_dw);
            let x_dh: FnDisplayDim = std::mem::transmute(p_dh);
            let scr = x_screen(display);
            let sw = x_dw(display, scr);
            let sh = x_dh(display, scr);
            if sw > 200 && sh > 120 {
                cw = cw.min((sw - 24).max(200));
                ch = ch.min((sh - 48).max(120));
                if cx + cw > sw - 8 {
                    cx = (sw - cw - 8).max(8);
                }
                if cy + ch > sh - 8 {
                    cy = (sh - ch - 8).max(8);
                }
            }
        }
        x_move_resize(display, xid as c_ulong, cx, cy, cw as c_uint, ch as c_uint);
        x_flush(display);
        libc::dlclose(lib);
    }
}

wrap_load_handler! {
    struct ExtPopupLoadHandler;

    impl LoadHandler {
        fn on_load_end(
            &self,
            _browser: Option<&mut Browser>,
            frame: Option<&mut Frame>,
            _http_status_code: i32,
        ) {
            let Some(frame) = frame else {
                return;
            };
            if frame.is_main() == 0 {
                return;
            }
            let js = r#"(function(){
                if (window.__shizuExtResizeInstalled) return;
                window.__shizuExtResizeInstalled = true;
                let lastW = 0, lastH = 0, raf = 0;
                const report = () => {
                    raf = 0;
                    const de = document.documentElement;
                    const body = document.body;
                    const w = Math.ceil(Math.max(de ? de.scrollWidth : 0, body ? body.scrollWidth : 0, 200));
                    const h = Math.ceil(Math.max(de ? de.scrollHeight : 0, body ? body.scrollHeight : 0, 120));
                    if (Math.abs(w - lastW) >= 2 || Math.abs(h - lastH) >= 2) {
                        lastW = w; lastH = h;
                        console.log('__shizu_ext_resize:' + w + 'x' + h);
                    }
                };
                const schedule = () => { if (!raf) raf = requestAnimationFrame(report); };
                if (typeof ResizeObserver !== 'undefined') {
                    const ro = new ResizeObserver(schedule);
                    if (document.documentElement) ro.observe(document.documentElement);
                    if (document.body) ro.observe(document.body);
                }
                schedule();
                setTimeout(schedule, 120);
                setTimeout(schedule, 350);
            })();"#;
            let code = CefString::from(js);
            let url = CefString::from("shizu://ext-resize");
            frame.execute_java_script(Some(&code), Some(&url), 1);
        }
    }
}

wrap_display_handler! {
    struct ExtPopupDisplayHandler {
        shared: SharedState,
    }

    impl DisplayHandler {
        fn on_console_message(
            &self,
            browser: Option<&mut Browser>,
            _level: LogSeverity,
            message: Option<&CefString>,
            _source: Option<&CefString>,
            _line: i32,
        ) -> i32 {
            let Some(msg) = message.map(|m| m.to_string()) else {
                return 0;
            };
            let Some(dims) = msg.strip_prefix("__shizu_ext_resize:") else {
                return 0;
            };
            let Some((ws, hs)) = dims.split_once('x') else {
                return 1;
            };
            let (Ok(raw_w), Ok(raw_h)) = (ws.trim().parse::<i32>(), hs.trim().parse::<i32>()) else {
                return 1;
            };
            let nw = raw_w.clamp(200, 800);
            let nh = raw_h.clamp(120, 600);
            let resize_target = {
                let mut g = self.shared.inner.lock().unwrap();
                if let Some((x, y, ow, oh)) = g.ext_popup_bounds {
                    if (nw - ow).abs() >= 2 || (nh - oh).abs() >= 2 {
                        g.ext_popup_bounds = Some((x, y, nw, nh));
                        Some((x, y, nw, nh))
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            #[cfg(target_os = "linux")]
            if let (Some(b), Some((x, y, w, h))) = (browser, resize_target) {
                if let Some(host) = b.host() {
                    resize_x11_popup_window(host.window_handle() as u64, x, y, w, h);
                }
            }
            #[cfg(not(target_os = "linux"))]
            let _ = (browser, resize_target);
            1
        }
    }
}

wrap_focus_handler! {
    struct ExtPopupFocusHandler {
        shared: SharedState,
    }

    impl FocusHandler {
        fn on_got_focus(&self, _browser: Option<&mut Browser>) {
            let mut g = self.shared.inner.lock().unwrap();
            if let Some((_, ref mut was_ever_active)) = g.ext_popup_activation {
                *was_ever_active = true;
            }
        }
    }
}

wrap_keyboard_handler! {
    struct ExtPopupKeyboardHandler;

    impl KeyboardHandler {
        fn on_pre_key_event(
            &self,
            browser: Option<&mut Browser>,
            event: Option<&KeyEvent>,
            _os_event: Option<&mut cef_dll_sys::XEvent>,
            _is_keyboard_shortcut: Option<&mut i32>,
        ) -> i32 {
            if let (Some(b), Some(ev)) = (browser, event) {
                if ev.type_ == KeyEventType::RAWKEYDOWN && ev.windows_key_code == 0x1B {
                    if let Some(host) = b.host() {
                        host.close_browser(0);
                    }
                    return 1;
                }
            }
            0
        }
    }
}

wrap_life_span_handler! {
    struct StandalonePopupLifeSpanHandler;

    impl LifeSpanHandler {
        fn on_after_created(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser {
                if std::env::var_os("SHIZU_DEBUG_POPUP").is_some() {
                    eprintln!("[shizu] standalone_popup on_after_created: id={}", b.identifier());
                }
            }
        }

        fn on_before_close(&self, browser: Option<&mut Browser>) {
            if let Some(b) = browser {
                if std::env::var_os("SHIZU_DEBUG_POPUP").is_some() {
                    eprintln!("[shizu] standalone_popup on_before_close: id={}", b.identifier());
                }
            }
        }
    }
}

wrap_client! {
    struct StandalonePopupClient {
        life_span: LifeSpanHandler,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span.clone())
        }
    }
}

wrap_client! {
    struct ExtPopupClient {
        life_span: LifeSpanHandler,
        keyboard: KeyboardHandler,
        focus: FocusHandler,
        load: LoadHandler,
        display: DisplayHandler,
    }

    impl Client {
        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span.clone())
        }

        fn keyboard_handler(&self) -> Option<KeyboardHandler> {
            Some(self.keyboard.clone())
        }

        fn focus_handler(&self) -> Option<FocusHandler> {
            Some(self.focus.clone())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load.clone())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }
    }
}

wrap_client! {
    struct OsrClient {
        render: RenderHandler,
        display: DisplayHandler,
        load: LoadHandler,
        life_span: LifeSpanHandler,
        request: RequestHandler,
        find: FindHandler,
        context_menu: ContextMenuHandler,
        download: DownloadHandler,
        dialog: DialogHandler,
        permission: PermissionHandler,
        jsdialog: JsdialogHandler,
    }

    impl Client {
        fn render_handler(&self) -> Option<RenderHandler> {
            Some(self.render.clone())
        }

        fn display_handler(&self) -> Option<DisplayHandler> {
            Some(self.display.clone())
        }

        fn load_handler(&self) -> Option<LoadHandler> {
            Some(self.load.clone())
        }

        fn life_span_handler(&self) -> Option<LifeSpanHandler> {
            Some(self.life_span.clone())
        }

        fn request_handler(&self) -> Option<RequestHandler> {
            Some(self.request.clone())
        }

        fn find_handler(&self) -> Option<FindHandler> {
            Some(self.find.clone())
        }

        fn context_menu_handler(&self) -> Option<ContextMenuHandler> {
            Some(self.context_menu.clone())
        }

        fn download_handler(&self) -> Option<DownloadHandler> {
            Some(self.download.clone())
        }

        fn dialog_handler(&self) -> Option<DialogHandler> {
            Some(self.dialog.clone())
        }

        fn permission_handler(&self) -> Option<PermissionHandler> {
            Some(self.permission.clone())
        }

        fn jsdialog_handler(&self) -> Option<JsdialogHandler> {
            Some(self.jsdialog.clone())
        }
    }
}

/// Runs CEF's subprocess hook at the very top of `main()`.
///
/// Returns `Some(exit_code)` if this process is a CEF child subprocess and should exit.
/// Opens a bare native CEF window (no egui, no wgpu, no OSR readback) for performance comparison.
pub fn run_raw_window(url: &str) {
    wrap_life_span_handler! {
        struct RawLifeSpanHandler {}
        impl LifeSpanHandler {
            fn on_before_close(&self, _browser: Option<&mut Browser>) {
                quit_message_loop();
            }
        }
    }
    wrap_client! {
        struct RawClient {
            life_span: LifeSpanHandler,
        }
        impl Client {
            fn life_span_handler(&self) -> Option<LifeSpanHandler> {
                Some(self.life_span.clone())
            }
        }
    }

    let args = Args::new();
    let mut app = BrowserCefApp::new();
    let settings = Settings {
        windowless_rendering_enabled: 0,
        multi_threaded_message_loop: 0,
        ..Default::default()
    };
    if initialize(
        Some(args.as_main_args()),
        Some(&settings),
        Some(&mut app),
        std::ptr::null_mut(),
    ) == 0
    {
        eprintln!("[raw-cef] cef::initialize failed");
        return;
    }

    let mut client = RawClient::new(RawLifeSpanHandler::new());
    let wi = WindowInfo {
        windowless_rendering_enabled: 0,
        runtime_style: RuntimeStyle::ALLOY,
        bounds: Rect {
            x: 0,
            y: 0,
            width: 1440,
            height: 900,
        },
        window_name: CefString::from("Shizu Raw CEF"),
        ..Default::default()
    };
    let bs = BrowserSettings {
        background_color: 0xFF00_0000,
        ..Default::default()
    };
    let url_s = CefString::from(url);
    browser_host_create_browser(
        Some(&wi),
        Some(&mut client),
        Some(&url_s),
        Some(&bs),
        None,
        None,
    );
    run_message_loop();
    shutdown();
}

pub fn try_execute_subprocess() -> Option<i32> {
    let _ = api_hash(sys::CEF_API_VERSION_LAST, 0);
    let args = Args::new();
    let mut app = BrowserCefApp::new();
    let code = execute_process(
        Some(args.as_main_args()),
        Some(&mut app),
        std::ptr::null_mut(),
    );
    if code >= 0 {
        Some(code)
    } else {
        None
    }
}

/// Resolves the CEF `root_cache_path` / `cache_path` for a launch and whether
/// it is an ephemeral directory that should be removed on shutdown.
#[must_use]
pub fn cef_cache_dir_for_launch(
    is_incognito: bool,
    custom_cache_dir: Option<&std::path::Path>,
    pid: u32,
) -> (PathBuf, bool) {
    if is_incognito {
        return (
            std::env::temp_dir().join(format!("shizu-incognito-{pid}")),
            true,
        );
    }
    if let Some(dir) = custom_cache_dir {
        return (dir.to_path_buf(), true);
    }
    (persistent_profile_dir(), false)
}

/// Manages the CEF runtime and per-tab OSR browser instances.
pub struct CefHost {
    shared: SharedState,
    adblock: Arc<AdblockEngine>,
    cleanup_cache_dir: Option<PathBuf>,
}

impl CefHost {
    /// Initializes CEF in OSR (`windowless_rendering_enabled`) + `Alloy` style
    /// with a persistent XDG profile directory (or an ephemeral directory for
    /// incognito / secondary windows so `SingletonLock` does not collide).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        adblock: Arc<AdblockEngine>,
        proxy: EventLoopProxy<AppEvent>,
        width: u32,
        height: u32,
        scale_factor: f32,
        dmabuf_enabled: bool,
        is_incognito: bool,
        custom_cache_dir: Option<&std::path::Path>,
    ) -> Result<Self, String> {
        let (profile_dir, should_cleanup) =
            cef_cache_dir_for_launch(is_incognito, custom_cache_dir, std::process::id());
        if let Err(err) = std::fs::create_dir_all(&profile_dir) {
            return Err(format!(
                "failed to create CEF profile dir {}: {err}",
                profile_dir.display()
            ));
        }
        let profile_str = profile_dir.to_string_lossy().into_owned();

        let args = Args::new();
        let mut app = BrowserCefApp::new();
        let allow_no_sandbox = std::env::args().any(|a| a == "--no-sandbox")
            || std::env::var("SHIZU_NO_SANDBOX")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        if allow_no_sandbox {
            eprintln!("[shizu security] WARNING: Chromium sandbox disabled via --no-sandbox/SHIZU_NO_SANDBOX=1");
        }
        let settings = Settings {
            windowless_rendering_enabled: 1,
            multi_threaded_message_loop: 1,
            no_sandbox: i32::from(allow_no_sandbox),
            persist_session_cookies: i32::from(!is_incognito),
            root_cache_path: CefString::from(profile_str.as_str()),
            cache_path: CefString::from(profile_str.as_str()),
            ..Default::default()
        };

        let ok = initialize(
            Some(args.as_main_args()),
            Some(&settings),
            Some(&mut app),
            std::ptr::null_mut(),
        );
        if ok == 0 {
            if should_cleanup {
                let _ = std::fs::remove_dir_all(&profile_dir);
            }
            return Err("cef::initialize failed".to_owned());
        }

        let shared = SharedState {
            inner: Arc::new(Mutex::new(CefShared {
                view_width: width.max(1),
                view_height: height.max(1),
                scale_factor: scale_factor.max(1.0),
                dmabuf_enabled,
                ..Default::default()
            })),
            proxy,
        };

        Ok(Self {
            shared,
            adblock,
            cleanup_cache_dir: should_cleanup.then_some(profile_dir),
        })
    }

    /// Ensures a live CEF browser exists for `tab_id` when `url` is non-empty.
    pub fn ensure_tab(&self, tab_id: TabId, url: &str) {
        self.ensure_tab_with_privacy(tab_id, url, false);
    }

    /// Ensures a live private (incognito) CEF browser backed by an isolated in-memory
    /// `RequestContext` (empty `cache_path`, no persistent cookies or storage).
    pub fn ensure_private_tab(&self, tab_id: TabId, url: &str) {
        self.ensure_tab_with_privacy(tab_id, url, true);
    }

    fn ensure_tab_with_privacy(&self, tab_id: TabId, url: &str, private: bool) {
        if url.is_empty() {
            return;
        }
        // Avoid passing chrome://newtab/ to an off-the-record/incognito profile.
        if private
            && url
                .trim()
                .to_ascii_lowercase()
                .starts_with("chrome://newtab")
        {
            return;
        }
        {
            let mut guard = self.shared.inner.lock().unwrap();
            if guard.tabs.contains_key(&tab_id) {
                return;
            }
            guard.tabs.insert(tab_id, TabBrowser::default());
        }

        let mut client = OsrClient::new(
            OsrRenderHandler::new(tab_id, self.shared.clone()),
            OsrDisplayHandler::new(tab_id, self.shared.clone()),
            OsrLoadHandler::new(tab_id, self.shared.clone(), Arc::clone(&self.adblock)),
            OsrLifeSpanHandler::new(tab_id, self.shared.clone()),
            OsrRequestHandler::new(tab_id, self.shared.clone(), Arc::clone(&self.adblock)),
            OsrFindHandler::new(tab_id, self.shared.clone()),
            OsrContextMenuHandler::new(tab_id, self.shared.clone()),
            OsrDownloadHandler::new(self.shared.clone()),
            OsrDialogHandler::new(),
            OsrPermissionHandler::new(self.shared.clone()),
            OsrJsdialogHandler::new(self.shared.clone()),
        );

        let use_shared_tex = {
            let g = self.shared.inner.lock().unwrap();
            i32::from(g.dmabuf_enabled)
        };
        let window_info = WindowInfo {
            windowless_rendering_enabled: 1,
            shared_texture_enabled: use_shared_tex,
            runtime_style: RuntimeStyle::ALLOY,
            ..Default::default()
        };
        let target_fps = {
            let g = self.shared.inner.lock().unwrap();
            if g.target_fps > 0 {
                g.target_fps
            } else {
                144
            }
        };
        let browser_settings = BrowserSettings {
            windowless_frame_rate: target_fps,
            // Always use an opaque white browser canvas (matches Chrome/Firefox default)
            // so websites without an explicit body background never become transparent
            // and let Shizu's blurred window chrome bleed through dark text.
            background_color: 0xFFFF_FFFF,
            ..Default::default()
        };

        let url_str = CefString::from(url);
        let mut req_ctx = if private {
            let ctx_settings = RequestContextSettings {
                size: std::mem::size_of::<RequestContextSettings>(),
                cache_path: CefString::from(""),
                persist_session_cookies: 0,
                ..Default::default()
            };
            request_context_create_context(Some(&ctx_settings), None)
        } else {
            None
        };
        let created = browser_host_create_browser(
            Some(&window_info),
            Some(&mut client),
            Some(&url_str),
            Some(&browser_settings),
            None,
            req_ctx.as_mut(),
        );
        if created == 0 {
            self.shared.inner.lock().unwrap().tabs.remove(&tab_id);
        }
    }

    /// Updates the in-memory settings snapshot used by CEF download and permission callbacks.
    pub fn update_settings_snapshot(&self, config: &crate::config::UiConfig) {
        let mut guard = self.shared.inner.lock().unwrap();
        guard.cached_download_dir = config.custom_download_dir.clone();
        guard.cached_ask_where_to_save = config.ask_where_to_save;
        guard.cached_site_permissions = config.site_permissions.clone();
        guard.cached_site_shields = config.site_shields.clone();
    }

    /// Deletes stored cookies for `host` (both `https://` and `http://` schemes).
    pub fn clear_site_cookies(&self, host: &str) {
        let clean = host.trim();
        if clean.is_empty() {
            return;
        }
        if let Some(mgr) = cookie_manager_get_global_manager(None) {
            for scheme in ["https", "http"] {
                let u = CefString::from(format!("{scheme}://{clean}/").as_str());
                mgr.delete_cookies(Some(&u), None, None);
            }
        }
    }

    /// Writes imported cookies into CEF's global cookie store.
    pub fn import_cookies(&self, cookies: &[crate::importer::ImportedCookie]) -> usize {
        const WEBKIT_EPOCH_DIFF_SECS: i64 = 11_644_473_600;
        let Some(mgr) = cookie_manager_get_global_manager(None) else {
            return 0;
        };
        let mut applied = 0usize;
        for c in cookies {
            let domain = c.host.trim();
            if domain.is_empty() || c.name.is_empty() {
                continue;
            }
            let url_host = domain.trim_start_matches('.');
            let scheme = if c.secure { "https" } else { "http" };
            let url = CefString::from(format!("{scheme}://{url_host}{}", c.path).as_str());
            let (has_expires, expires_val) = match c.expires_unix {
                Some(unix) if unix > 0 => (1, (unix + WEBKIT_EPOCH_DIFF_SECS) * 1_000_000),
                _ => (0, 0),
            };
            let cookie = Cookie {
                size: std::mem::size_of::<Cookie>(),
                name: CefString::from(c.name.as_str()),
                value: CefString::from(c.value.as_str()),
                domain: CefString::from(domain),
                path: CefString::from(c.path.as_str()),
                secure: i32::from(c.secure),
                httponly: i32::from(c.http_only),
                has_expires,
                expires: Basetime { val: expires_val },
                ..Default::default()
            };
            if mgr.set_cookie(Some(&url), Some(&cookie), None) != 0 {
                applied += 1;
            }
        }
        applied
    }

    /// Switches the active foreground tab, hiding the previous tab and returning any cached frame.
    pub fn is_active_tab(&self, tab_id: TabId) -> bool {
        self.shared.inner.lock().unwrap().active_tab == Some(tab_id)
    }

    pub fn set_active_tab(&self, next_tab: Option<TabId>) -> Option<(OsrFrame, CursorIcon)> {
        let (prev_browser, next_browser, cached) = {
            let mut guard = self.shared.inner.lock().unwrap();
            let prev = guard.active_tab;
            guard.last_sample_at = None;
            if prev == next_tab {
                return None;
            }
            guard.active_tab = next_tab;

            let prev_b = prev.and_then(|id| guard.tabs.get(&id).and_then(|tb| tb.browser.clone()));
            let next_b =
                next_tab.and_then(|id| guard.tabs.get(&id).and_then(|tb| tb.browser.clone()));
            let cached = next_tab.and_then(|id| {
                guard.tabs.get_mut(&id).and_then(|tb| {
                    tb.frame_dirty = false;
                    tb.cached_frame.clone().map(|mut f| {
                        // Force full-frame upload when switching back to a live tab.
                        f.dirty_rects.clear();
                        (f, tb.cursor)
                    })
                })
            });
            (prev_b, next_b, cached)
        };

        if let Some(prev) = prev_browser {
            let keep_secondary = {
                let g = self.shared.inner.lock().unwrap();
                g.secondary_tab.is_some_and(|sid| {
                    g.tabs
                        .get(&sid)
                        .and_then(|tb| tb.browser.as_ref())
                        .is_some_and(|sb| sb.identifier() == prev.identifier())
                })
            };
            if !keep_secondary {
                if let Some(host) = prev.host() {
                    host.was_hidden(1);
                    host.set_windowless_frame_rate(1);
                }
            }
        }
        if let Some(next) = next_browser {
            let fps = {
                let g = self.shared.inner.lock().unwrap();
                if g.target_fps > 0 {
                    g.target_fps
                } else {
                    144
                }
            };
            if let Some(host) = next.host() {
                host.was_hidden(0);
                host.set_windowless_frame_rate(fps);
                host.was_resized();
                host.invalidate(PaintElementType::VIEW);
                host.set_focus(1);
            }
        }
        cached
    }

    /// Navigates `tab_id` to `url` (creating its CEF browser lazily if needed).
    pub fn navigate(&self, tab_id: TabId, url: &str) {
        if url.is_empty() {
            self.discard_tab(tab_id);
            return;
        }
        let browser = {
            let guard = self.shared.inner.lock().unwrap();
            guard.tabs.get(&tab_id).and_then(|tb| tb.browser.clone())
        };
        if let Some(browser) = browser {
            if let Some(frame) = browser.main_frame() {
                let cef_url = CefString::from(url);
                frame.load_url(Some(&cef_url));
            }
        } else {
            self.ensure_tab(tab_id, url);
        }
    }

    /// Closes `tab_id`'s CEF browser and drops its cached frame buffer to free RAM.
    pub fn discard_tab(&self, tab_id: TabId) {
        let removed = self.shared.inner.lock().unwrap().tabs.remove(&tab_id);
        if let Some(tb) = removed {
            if let Some(browser) = tb.browser {
                if let Some(host) = browser.host() {
                    host.close_browser(1);
                }
            }
        }
    }

    pub fn resize(&self, width: u32, height: u32, scale_factor: f32) {
        let (changed, active_browser) = {
            let mut guard = self.shared.inner.lock().unwrap();
            let changed = guard.view_width != width.max(1)
                || guard.view_height != height.max(1)
                || (guard.scale_factor - scale_factor.max(1.0)).abs() > 0.01;
            guard.view_width = width.max(1);
            guard.view_height = height.max(1);
            guard.scale_factor = scale_factor.max(1.0);
            let active = guard
                .active_tab
                .and_then(|id| guard.tabs.get(&id).and_then(|tb| tb.browser.clone()));
            (changed, active)
        };

        if changed {
            if let Some(browser) = active_browser {
                if let Some(host) = browser.host() {
                    host.was_resized();
                }
            }
        }
    }

    fn browser_for(&self, tab_id: TabId) -> Option<Browser> {
        self.shared
            .inner
            .lock()
            .unwrap()
            .tabs
            .get(&tab_id)
            .and_then(|tb| tb.browser.clone())
    }

    pub fn set_focus(&self, tab_id: TabId, focused: bool) {
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                host.set_focus(i32::from(focused));
            }
        }
    }

    pub fn go_back(&self, tab_id: TabId) {
        if let Some(browser) = self.browser_for(tab_id) {
            browser.go_back();
        }
    }

    pub fn go_forward(&self, tab_id: TabId) {
        if let Some(browser) = self.browser_for(tab_id) {
            browser.go_forward();
        }
    }

    pub fn reload(&self, tab_id: TabId) {
        if let Some(browser) = self.browser_for(tab_id) {
            browser.reload();
        }
    }

    pub fn reload_ignore_cache(&self, tab_id: TabId) {
        if let Some(browser) = self.browser_for(tab_id) {
            browser.reload_ignore_cache();
        }
    }

    pub fn set_zoom_level(&self, tab_id: TabId, cef_zoom: f64) {
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                host.set_zoom_level(cef_zoom.clamp(-5.0, 5.0));
            }
        }
    }

    pub fn set_audio_muted(&self, tab_id: TabId, muted: bool) {
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                host.set_audio_muted(i32::from(muted));
            }
        }
    }

    pub fn find(&self, tab_id: TabId, text: &str, forward: bool, find_next: bool) {
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                let s = CefString::from(text);
                host.find(Some(&s), i32::from(forward), 0, i32::from(find_next));
            }
        }
    }

    pub fn stop_finding(&self, tab_id: TabId) {
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                host.stop_finding(1);
            }
        }
    }

    pub fn edit_cut(&self, tab_id: TabId) {
        if let Some(frame) = self
            .browser_for(tab_id)
            .and_then(|b| b.focused_frame().or_else(|| b.main_frame()))
        {
            frame.cut();
        }
    }

    pub fn edit_copy(&self, tab_id: TabId) {
        if let Some(frame) = self
            .browser_for(tab_id)
            .and_then(|b| b.focused_frame().or_else(|| b.main_frame()))
        {
            frame.copy();
        }
    }

    pub fn edit_paste(&self, tab_id: TabId) {
        if let Some(frame) = self
            .browser_for(tab_id)
            .and_then(|b| b.focused_frame().or_else(|| b.main_frame()))
        {
            frame.paste();
        }
    }

    pub fn edit_paste_plain(&self, tab_id: TabId) {
        if let Some(frame) = self
            .browser_for(tab_id)
            .and_then(|b| b.focused_frame().or_else(|| b.main_frame()))
        {
            frame.paste_and_match_style();
        }
    }

    pub fn ime_set_composition(
        &self,
        tab_id: TabId,
        text: &str,
        range_start: usize,
        range_end: usize,
    ) {
        if let Some(host) = self.browser_for(tab_id).and_then(|b| b.host()) {
            let s = CefString::from(text);
            let replacement = Range {
                from: u32::MAX,
                to: u32::MAX,
            };
            let selection = Range {
                from: range_start as u32,
                to: range_end as u32,
            };
            host.ime_set_composition(Some(&s), Some(&[]), Some(&replacement), Some(&selection));
        }
    }

    pub fn ime_commit_text(&self, tab_id: TabId, text: &str) {
        if let Some(host) = self.browser_for(tab_id).and_then(|b| b.host()) {
            let s = CefString::from(text);
            let replacement = Range {
                from: u32::MAX,
                to: u32::MAX,
            };
            host.ime_commit_text(Some(&s), Some(&replacement), 0);
        }
    }

    pub fn ime_cancel_composition(&self, tab_id: TabId) {
        if let Some(host) = self.browser_for(tab_id).and_then(|b| b.host()) {
            host.ime_cancel_composition();
        }
    }

    pub fn send_drag_file(&self, tab_id: TabId, path: &str, x: i32, y: i32) {
        if let Some(host) = self.browser_for(tab_id).and_then(|b| b.host()) {
            if let Some(drag_data) = drag_data_create() {
                let p = CefString::from(path);
                let name = std::path::Path::new(path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("file");
                let dn = CefString::from(name);
                drag_data.add_file(Some(&p), Some(&dn));
                let ev = MouseEvent { x, y, modifiers: 0 };
                let ops =
                    DragOperationsMask::from(sys::cef_drag_operations_mask_t::DRAG_OPERATION_COPY);
                host.drag_target_drag_enter(
                    Some(&mut std::clone::Clone::clone(&drag_data)),
                    Some(&ev),
                    ops,
                );
                host.drag_target_drag_over(Some(&ev), ops);
                host.drag_target_drop(Some(&ev));
            }
        }
    }

    /// Injects a synthetic `ClipboardEvent('paste', { clipboardData, composed: true })`
    /// carrying one or more files (images, GIFs, or copied local files) into the focused frame,
    /// piercing Shadow DOM and falling back to `<input type="file">`.
    pub fn paste_files_base64(&self, tab_id: TabId, files: &[(String, String, String)]) {
        if files.is_empty() {
            return;
        }
        let Some(frame) = self
            .browser_for(tab_id)
            .and_then(|b| b.focused_frame().or_else(|| b.main_frame()))
        else {
            eprintln!("[shizu clipboard] paste aborted: no active frame for tab {tab_id:?}");
            return;
        };
        let mut adds = String::new();
        for (fname, mime, b64) in files {
            let safe_name = escape_js_single_quoted(fname);
            let safe_mime = escape_js_single_quoted(mime);
            let safe_b64 = escape_js_single_quoted(b64);
            adds.push_str(&format!(
                "var bin=atob('{safe_b64}');var bytes=new Uint8Array(bin.length);for(var i=0;i<bin.length;i++)bytes[i]=bin.charCodeAt(i);dt.items.add(new File([bytes],'{safe_name}',{{type:'{safe_mime}'}}));\n"
            ));
        }
        let js = format!(
            r#"(function(){{
  try {{
    var dt = new DataTransfer();
    {adds}
    var target = document.activeElement;
    while (target && target.shadowRoot && target.shadowRoot.activeElement) {{
      target = target.shadowRoot.activeElement;
    }}
    if (!target || target === document.body || target === document.documentElement) {{
      target = document.querySelector('[contenteditable="true"]:focus,[role="textbox"]:focus,textarea:focus,input:focus') || document.body || document.documentElement;
    }}
    if (target && target.tagName === 'INPUT' && target.type === 'file') {{
      target.files = dt.files;
      target.dispatchEvent(new Event('change', {{ bubbles: true, composed: true }}));
      return;
    }}
    var ev = new ClipboardEvent('paste', {{ bubbles: true, cancelable: true, composed: true, clipboardData: dt }});
    var handled = target ? !target.dispatchEvent(ev) : false;
    if (!handled && target !== document) {{
      handled = !document.dispatchEvent(new ClipboardEvent('paste', {{ bubbles: true, cancelable: true, composed: true, clipboardData: dt }}));
    }}
    if (!handled) {{
      var fileInput = document.querySelector('input[type="file"]');
      if (fileInput && document.activeElement === fileInput) {{
        fileInput.files = dt.files;
        fileInput.dispatchEvent(new Event('change', {{ bubbles: true, composed: true }}));
      }}
    }}
  }} catch (err) {{
    console.warn('Shizu file/image paste failed:', err);
  }}
}})();"#
        );
        let code = CefString::from(js.as_str());
        let url = CefString::from("shizu://clipboard-paste");
        frame.execute_java_script(Some(&code), Some(&url), 1);
    }

    pub fn edit_select_all(&self, tab_id: TabId) {
        if let Some(frame) = self
            .browser_for(tab_id)
            .and_then(|b| b.focused_frame().or_else(|| b.main_frame()))
        {
            frame.select_all();
        }
    }

    pub fn send_mouse_move(&self, tab_id: TabId, x: i32, y: i32, modifiers: u32) {
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                let ev = MouseEvent { x, y, modifiers };
                host.send_mouse_move_event(Some(&ev), 0);
            }
        }
    }

    pub fn send_mouse_click(
        &self,
        tab_id: TabId,
        x: i32,
        y: i32,
        button: MouseButtonType,
        up: bool,
        click_count: i32,
        modifiers: u32,
    ) {
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                let ev = MouseEvent { x, y, modifiers };
                host.send_mouse_click_event(Some(&ev), button, i32::from(up), click_count);
            }
        }
    }

    pub fn send_mouse_wheel(
        &self,
        tab_id: TabId,
        x: i32,
        y: i32,
        dx: i32,
        dy: i32,
        modifiers: u32,
    ) {
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                let ev = MouseEvent { x, y, modifiers };
                host.send_mouse_wheel_event(Some(&ev), dx, dy);
            }
        }
    }

    pub fn send_pointer_lock_motion(&self, tab_id: TabId, dx: f64, dy: f64) {
        if let Some(frame) = self.browser_for(tab_id).and_then(|b| b.main_frame()) {
            let js = format!(
                "if(window.__nbDispatchLockedMove)window.__nbDispatchLockedMove({dx:.3},{dy:.3});"
            );
            let code = CefString::from(js.as_str());
            let url = CefString::from("browser://pointer-lock-motion");
            frame.execute_java_script(Some(&code), Some(&url), 1);
        }
    }

    pub fn exit_pointer_lock(&self, tab_id: TabId) {
        if let Some(frame) = self.browser_for(tab_id).and_then(|b| b.main_frame()) {
            let code = CefString::from("if(document.exitPointerLock)document.exitPointerLock();");
            let url = CefString::from("browser://pointer-lock-exit");
            frame.execute_java_script(Some(&code), Some(&url), 1);
        }
    }

    pub fn print(&self, tab_id: TabId) {
        if let Some(frame) = self.browser_for(tab_id).and_then(|b| b.main_frame()) {
            let code = CefString::from("window.print();");
            let url = CefString::from("browser://print");
            frame.execute_java_script(Some(&code), Some(&url), 1);
        }
    }

    pub fn print_to_pdf(&self, tab_id: TabId, path: &str) {
        if let Some(host) = self.browser_for(tab_id).and_then(|b| b.host()) {
            let cef_path = CefString::from(path);
            let settings = PdfPrintSettings::default();
            host.print_to_pdf(Some(&cef_path), Some(&settings), None);
        }
    }

    /// Opens a standalone windowed Chrome-style CEF browser for an extension popup
    /// (`chrome-extension://<id>/<default_popup>`) using `browser_host_create_browser`.
    /// Completely separate from `tabs` so closing it never shuts down Shizu.
    pub fn open_extension_popup(&self, url: &str, x: i32, y: i32, width: i32, height: i32) -> bool {
        // Close any previously open extension popup first.
        {
            let mut g = self.shared.inner.lock().unwrap();
            g.ext_popup_activation = None;
            if let Some(prev) = g.ext_popup_browser.take() {
                if let Some(host) = prev.host() {
                    host.close_browser(1);
                }
            }
        }
        let w = width.max(240);
        let h = height.max(200);
        let mut client = ExtPopupClient::new(
            ExtPopupLifeSpanHandler::new(self.shared.clone()),
            ExtPopupKeyboardHandler::new(),
            ExtPopupFocusHandler::new(self.shared.clone()),
            ExtPopupLoadHandler::new(),
            ExtPopupDisplayHandler::new(self.shared.clone()),
        );
        let window_info = WindowInfo {
            windowless_rendering_enabled: 0,
            // Windowed Alloy hides the Chrome tab strip and address bar while keeping
            // chrome-extension:// popups (e.g. Proton Pass) interactive in a native window.
            runtime_style: RuntimeStyle::ALLOY,
            bounds: cef::Rect {
                x,
                y,
                width: w,
                height: h,
            },
            window_name: CefString::from("Shizu Extension Popup"),
            ..Default::default()
        };
        let browser_settings = BrowserSettings::default();
        let url_str = CefString::from(url);
        let created = browser_host_create_browser(
            Some(&window_info),
            Some(&mut client),
            Some(&url_str),
            Some(&browser_settings),
            None,
            None,
        );
        if std::env::var_os("SHIZU_DEBUG_EXT_POPUP").is_some() {
            eprintln!("[shizu] open_extension_popup: url={url} bounds=({x},{y},{w},{h}) created={created}");
        }
        if created == 0 {
            return false;
        }
        let mut g = self.shared.inner.lock().unwrap();
        g.ext_popup_activation = Some((std::time::Instant::now(), false));
        g.ext_popup_bounds = Some((x, y, w, h));
        true
    }

    /// Closes the extension popup if the user clicks back into Shizu after the popup
    /// has been active once and the 300ms creation grace period has elapsed.
    pub fn close_extension_popup_if_unfocused(&self) {
        let to_close = {
            let mut g = self.shared.inner.lock().unwrap();
            let should_close = g
                .ext_popup_activation
                .is_some_and(|(created_at, was_active)| {
                    was_active && created_at.elapsed() >= std::time::Duration::from_millis(300)
                });
            if should_close {
                g.ext_popup_activation = None;
                g.ext_popup_browser.take()
            } else {
                None
            }
        };
        if let Some(b) = to_close {
            if let Some(host) = b.host() {
                host.close_browser(0);
            }
        }
    }

    pub fn load_unpacked_extension(&self, _dir_path: &str) {
        // CEF 158 Alloy OSR does not expose runtime RequestContext::load_extension;
        // persisted paths are passed via --load-extension on startup.
    }

    pub fn send_key_event(
        &self,
        tab_id: TabId,
        pressed: bool,
        windows_vk: i32,
        native_key_code: i32,
        text_char: Option<char>,
        modifiers: u32,
    ) {
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                let is_system_key = i32::from((modifiers & 8) != 0);
                let ev = KeyEvent {
                    size: std::mem::size_of::<KeyEvent>(),
                    type_: if pressed {
                        KeyEventType::RAWKEYDOWN
                    } else {
                        KeyEventType::KEYUP
                    },
                    modifiers,
                    windows_key_code: windows_vk,
                    native_key_code,
                    is_system_key,
                    focus_on_editable_field: 0,
                    ..Default::default()
                };
                host.send_key_event(Some(&ev));

                let has_cmd = (modifiers & (4 | 8)) != 0;
                if pressed && !has_cmd {
                    if let Some(ch) = text_char {
                        let char_ev = KeyEvent {
                            size: std::mem::size_of::<KeyEvent>(),
                            type_: KeyEventType::CHAR,
                            modifiers,
                            windows_key_code: ch as i32,
                            native_key_code,
                            character: ch as u16,
                            unmodified_character: ch as u16,
                            is_system_key: 0,
                            focus_on_editable_field: 0,
                        };
                        host.send_key_event(Some(&char_ev));
                    }
                }
            }
        }
    }

    pub fn take_downloads(&self) -> Vec<DownloadEntry> {
        let (mut out, mgr) = {
            let mut guard = self.shared.inner.lock().unwrap();
            (
                std::mem::take(&mut guard.pending_downloads),
                guard.parallel_downloads.clone(),
            )
        };
        out.extend(mgr.take_updates());
        out
    }

    pub fn set_target_fps(&self, fps: i32) {
        let clamped = fps.clamp(30, 240);
        let active_browser = {
            let mut guard = self.shared.inner.lock().unwrap();
            if guard.target_fps == clamped {
                return;
            }
            guard.target_fps = clamped;
            guard
                .active_tab
                .and_then(|id| guard.tabs.get(&id).and_then(|tb| tb.browser.clone()))
        };
        if let Some(browser) = active_browser {
            if let Some(host) = browser.host() {
                host.set_windowless_frame_rate(clamped);
            }
        }
    }

    pub fn take_adaptive_grid(&self) -> Option<[[u8; 3]; 9]> {
        self.shared.inner.lock().unwrap().sampled_grid.take()
    }

    /// Returns a drained `OsrFrame` buffer back to the tab slot so the next `on_paint`
    /// reuses the same heap allocation instead of reallocating ~8-10 MB every frame.
    pub fn recycle_frame(&self, tab_id: TabId, frame: OsrFrame) {
        let mut guard = self.shared.inner.lock().unwrap();
        if let Some(tb) = guard.tabs.get_mut(&tab_id) {
            if tb.cached_frame.is_none() {
                tb.cached_frame = Some(frame);
            }
        }
    }

    pub fn take_popups(&self) -> Vec<(String, bool)> {
        let mut guard = self.shared.inner.lock().unwrap();
        std::mem::take(&mut guard.pending_popups)
    }

    pub fn take_crashes(&self) -> Vec<(TabId, String)> {
        let mut guard = self.shared.inner.lock().unwrap();
        std::mem::take(&mut guard.pending_crashes)
    }

    pub fn take_favicon_bitmaps(&self) -> Vec<(String, u32, u32, Vec<u8>)> {
        let mut guard = self.shared.inner.lock().unwrap();
        std::mem::take(&mut guard.pending_favicon_bitmaps)
    }

    pub fn take_permissions(&self) -> Vec<PendingPermissionRequest> {
        let mut guard = self.shared.inner.lock().unwrap();
        std::mem::take(&mut guard.pending_permissions)
    }

    pub fn take_dismissed_permissions(&self) -> Vec<u64> {
        let mut guard = self.shared.inner.lock().unwrap();
        std::mem::take(&mut guard.dismissed_permissions)
    }

    pub fn take_jsdialogs(&self) -> Vec<PendingJsDialog> {
        let mut guard = self.shared.inner.lock().unwrap();
        std::mem::take(&mut guard.pending_jsdialogs)
    }

    pub fn take_external_protocols(&self) -> Vec<String> {
        let mut guard = self.shared.inner.lock().unwrap();
        std::mem::take(&mut guard.pending_external_protocols)
    }

    pub fn take_webstore_installs(&self) -> Vec<String> {
        let mut guard = self.shared.inner.lock().unwrap();
        std::mem::take(&mut guard.pending_webstore_installs)
    }

    pub fn take_internal_navs(&self) -> Vec<(TabId, String)> {
        let mut guard = self.shared.inner.lock().unwrap();
        std::mem::take(&mut guard.pending_internal_navs)
    }

    pub fn respond_permission(&self, id: u64, allow: bool) {
        let cb = self
            .shared
            .inner
            .lock()
            .unwrap()
            .permission_callbacks
            .remove(&id);
        if let Some(cb) = cb {
            match cb {
                PendingPermCallback::Media {
                    callback,
                    requested_mask,
                } => {
                    if allow {
                        callback.cont(requested_mask);
                    } else {
                        callback.cancel();
                    }
                }
                PendingPermCallback::Prompt(callback) => {
                    let res = if allow {
                        PermissionRequestResult::ACCEPT
                    } else {
                        PermissionRequestResult::DENY
                    };
                    callback.cont(res);
                }
            }
        }
    }

    pub fn respond_jsdialog(&self, id: u64, accept: bool, input: &str) {
        let cb = self
            .shared
            .inner
            .lock()
            .unwrap()
            .jsdialog_callbacks
            .remove(&id);
        if let Some(cb) = cb {
            let s = CefString::from(input);
            cb.cont(i32::from(accept), Some(&s));
        }
    }

    pub fn respond_cert_error(&self, id: u64, proceed: bool) {
        let cb = self
            .shared
            .inner
            .lock()
            .unwrap()
            .cert_error_callbacks
            .remove(&id);
        if let Some(cb) = cb {
            if proceed {
                cb.cont();
            } else {
                cb.cancel();
            }
        }
    }

    pub fn respond_auth_prompt(&self, id: u64, username: &str, password: &str, submit: bool) {
        let cb = self.shared.inner.lock().unwrap().auth_callbacks.remove(&id);
        if let Some(cb) = cb {
            if submit {
                let u = CefString::from(username);
                let p = CefString::from(password);
                cb.cont(Some(&u), Some(&p));
            } else {
                cb.cancel();
            }
        }
    }

    pub fn pause_download(&self, id: u32) {
        if let Some(cb) = self
            .shared
            .inner
            .lock()
            .unwrap()
            .download_callbacks
            .get(&id)
            .cloned()
        {
            cb.pause();
        }
    }

    pub fn resume_download(&self, id: u32) {
        if let Some(cb) = self
            .shared
            .inner
            .lock()
            .unwrap()
            .download_callbacks
            .get(&id)
            .cloned()
        {
            cb.resume();
        }
    }

    pub fn cancel_download(&self, id: u32) {
        if let Some(cb) = self
            .shared
            .inner
            .lock()
            .unwrap()
            .download_callbacks
            .remove(&id)
        {
            cb.cancel();
        }
    }

    pub fn start_download(&self, tab_id: TabId, url: &str) {
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                let cef_url = CefString::from(url);
                host.start_download(Some(&cef_url));
            }
        }
    }

    pub fn open_devtools(&self, tab_id: TabId) {
        wrap_client! {
            struct DevToolsClient;
            impl Client {}
        }
        if let Some(browser) = self.browser_for(tab_id) {
            if let Some(host) = browser.host() {
                let window_info = WindowInfo {
                    windowless_rendering_enabled: 0,
                    ..Default::default()
                };
                let settings = BrowserSettings::default();
                let mut client = DevToolsClient::new();
                let pt = Point::default();
                host.show_dev_tools(
                    Some(&window_info),
                    Some(&mut client),
                    Some(&settings),
                    Some(&pt),
                );
            }
        }
    }

    pub fn set_secondary_tab(&self, next_sec: Option<TabId>) {
        let (prev_browser, next_browser, fps) = {
            let mut guard = self.shared.inner.lock().unwrap();
            let prev = guard.secondary_tab;
            if prev == next_sec {
                return;
            }
            guard.secondary_tab = next_sec;
            let prev_b = prev
                .filter(|p| Some(*p) != guard.active_tab)
                .and_then(|id| guard.tabs.get(&id).and_then(|tb| tb.browser.clone()));
            let next_b = next_sec.and_then(|id| {
                if let Some(tb) = guard.tabs.get_mut(&id) {
                    tb.frame_dirty = true;
                    tb.browser.clone()
                } else {
                    None
                }
            });
            let fps = if guard.target_fps > 0 {
                guard.target_fps
            } else {
                60
            };
            (prev_b, next_b, fps)
        };
        if let Some(prev) = prev_browser {
            if let Some(host) = prev.host() {
                host.was_hidden(1);
                host.set_windowless_frame_rate(1);
            }
        }
        if let Some(next) = next_browser {
            if let Some(host) = next.host() {
                host.was_hidden(0);
                host.set_windowless_frame_rate(fps);
                host.was_resized();
                host.invalidate(PaintElementType::VIEW);
            }
        }
    }

    pub fn resize_tab(&self, tab_id: TabId, width: u32, height: u32, _scale: f32) {
        let browser = {
            let guard = self.shared.inner.lock().unwrap();
            guard.tabs.get(&tab_id).and_then(|tb| tb.browser.clone())
        };
        if let Some(b) = browser {
            if let Some(host) = b.host() {
                let _ = (width, height);
                host.was_resized();
            }
        }
    }

    pub fn execute_js(&self, tab_id: TabId, script: &str) {
        let browser = {
            let guard = self.shared.inner.lock().unwrap();
            guard.tabs.get(&tab_id).and_then(|tb| tb.browser.clone())
        };
        if let Some(b) = browser {
            if let Some(frame) = b.main_frame() {
                let code = CefString::from(script);
                let url = CefString::from("browser://translate");
                frame.execute_java_script(Some(&code), Some(&url), 1);
            }
        }
    }

    pub fn take_updates(&self) -> Vec<CefTabUpdate> {
        let mut guard = self.shared.inner.lock().unwrap();
        let active_tab = guard.active_tab;
        let secondary_tab = guard.secondary_tab;
        let mut out = Vec::new();

        for (&tab_id, tb) in &mut guard.tabs {
            let is_visible = active_tab == Some(tab_id) || secondary_tab == Some(tab_id);
            let is_active = active_tab == Some(tab_id);
            let frame = if is_visible && tb.frame_dirty {
                tb.frame_dirty = false;
                tb.cached_frame.take()
            } else {
                None
            };
            #[cfg(target_os = "linux")]
            let dmabuf = if is_visible {
                tb.pending_dmabuf.take()
            } else {
                None
            };
            let cursor = if is_active && tb.cursor_dirty {
                tb.cursor_dirty = false;
                Some(tb.cursor)
            } else {
                None
            };
            let title = tb.pending_title.take();
            let url = tb.pending_url.take();
            let is_loading = tb.is_loading.take();
            let offline_error = tb.offline_error.take();
            let find_result = tb.pending_find.take();
            let context_menu = tb.pending_context_menu.take();
            let favicon_url = tb.pending_favicon_url.take();
            let pointer_lock = tb.pending_pointer_lock.take();
            let fullscreen = tb.pending_fullscreen.take();
            let playing_audio = tb.pending_playing_audio.take();
            let translate_texts = tb.pending_translate_texts.take();
            let blocked_count = if tb.blocked_dirty {
                tb.blocked_dirty = false;
                Some(tb.blocked_count)
            } else {
                None
            };

            #[cfg(target_os = "linux")]
            let has_dmabuf = dmabuf.is_some();
            #[cfg(not(target_os = "linux"))]
            let has_dmabuf = false;

            if frame.is_some()
                || has_dmabuf
                || cursor.is_some()
                || title.is_some()
                || url.is_some()
                || is_loading.is_some()
                || blocked_count.is_some()
                || offline_error.is_some()
                || find_result.is_some()
                || context_menu.is_some()
                || favicon_url.is_some()
                || pointer_lock.is_some()
                || fullscreen.is_some()
                || playing_audio.is_some()
                || translate_texts.is_some()
            {
                out.push(CefTabUpdate {
                    tab_id,
                    frame,
                    #[cfg(target_os = "linux")]
                    dmabuf,
                    title,
                    url,
                    is_loading,
                    cursor,
                    blocked_count,
                    offline_error,
                    find_result,
                    context_menu,
                    favicon_url,
                    pointer_lock,
                    fullscreen,
                    playing_audio,
                    translate_texts,
                });
            }
        }

        out
    }

    pub fn shutdown(self) {
        let tabs: Vec<TabBrowser> = self
            .shared
            .inner
            .lock()
            .unwrap()
            .tabs
            .drain()
            .map(|(_, tb)| tb)
            .collect();
        for tb in tabs {
            if let Some(browser) = tb.browser {
                if let Some(host) = browser.host() {
                    host.close_browser(1);
                }
            }
        }
        shutdown();
        if let Some(dir) = self.cleanup_cache_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Converts `winit` modifiers and mouse button state into CEF `EVENTFLAG_*` bitmask.
#[must_use]
pub fn cef_modifiers(mods: ModifiersState, left_down: bool) -> u32 {
    let mut flags = 0u32;
    if mods.shift_key() {
        flags |= 2;
    }
    if mods.control_key() {
        flags |= 4;
    }
    if mods.alt_key() {
        flags |= 8;
    }
    if left_down {
        flags |= 16;
    }
    flags
}

/// Computes CEF `EVENTFLAG_*` for a keyboard event immediately from `PhysicalKey::Code`,
/// setting `EVENTFLAG_SHIFT_DOWN` / `CONTROL_DOWN` / `ALT_DOWN` and `EVENTFLAG_IS_LEFT` (1024)
/// / `EVENTFLAG_IS_RIGHT` (2048) without waiting for a subsequent `ModifiersChanged` event.
#[must_use]
pub fn cef_key_modifiers(
    mods: ModifiersState,
    left_down: bool,
    physical_key: &PhysicalKey,
    pressed: bool,
) -> u32 {
    let mut flags = cef_modifiers(mods, left_down);
    const SHIFT_DOWN: u32 = 2;
    const CONTROL_DOWN: u32 = 4;
    const ALT_DOWN: u32 = 8;
    const IS_LEFT: u32 = 1024;
    const IS_RIGHT: u32 = 2048;

    let set_bit = |f: &mut u32, bit: u32, on: bool| {
        if on {
            *f |= bit;
        } else {
            *f &= !bit;
        }
    };

    if let PhysicalKey::Code(code) = physical_key {
        match code {
            KeyCode::ShiftLeft => {
                flags |= IS_LEFT;
                set_bit(&mut flags, SHIFT_DOWN, pressed);
            }
            KeyCode::ShiftRight => {
                flags |= IS_RIGHT;
                set_bit(&mut flags, SHIFT_DOWN, pressed);
            }
            KeyCode::ControlLeft => {
                flags |= IS_LEFT;
                set_bit(&mut flags, CONTROL_DOWN, pressed);
            }
            KeyCode::ControlRight => {
                flags |= IS_RIGHT;
                set_bit(&mut flags, CONTROL_DOWN, pressed);
            }
            KeyCode::AltLeft => {
                flags |= IS_LEFT;
                set_bit(&mut flags, ALT_DOWN, pressed);
            }
            KeyCode::AltRight => {
                flags |= IS_RIGHT;
                set_bit(&mut flags, ALT_DOWN, pressed);
            }
            KeyCode::SuperLeft => flags |= IS_LEFT,
            KeyCode::SuperRight => flags |= IS_RIGHT,
            _ => {}
        }
    }
    flags
}

/// Returns `true` when `key` is a pure modifier key that must not emit `KEYEVENT_CHAR`.
#[must_use]
pub fn is_pure_modifier_key(key: &Key, physical_key: &PhysicalKey) -> bool {
    if matches!(
        key,
        Key::Named(NamedKey::Shift | NamedKey::Control | NamedKey::Alt | NamedKey::Super)
    ) {
        return true;
    }
    matches!(
        physical_key,
        PhysicalKey::Code(
            KeyCode::ShiftLeft
                | KeyCode::ShiftRight
                | KeyCode::ControlLeft
                | KeyCode::ControlRight
                | KeyCode::AltLeft
                | KeyCode::AltRight
                | KeyCode::SuperLeft
                | KeyCode::SuperRight
        )
    )
}

/// Maps `winit::keyboard::PhysicalKey` to Linux X11 hardware keycode (`evdev + 8`)
/// so Chromium/CEF populates DOM `KeyboardEvent.code` (`"KeyW"`, `"Space"`, `"ShiftLeft"`, etc.)
/// for canvas, WASM, and WebGPU games.
#[must_use]
pub fn winit_physical_key_to_x11_keycode(physical_key: &PhysicalKey) -> i32 {
    let evdev: Option<i32> = match physical_key {
        PhysicalKey::Code(code) => match code {
            KeyCode::Escape => Some(1),
            KeyCode::Digit1 => Some(2),
            KeyCode::Digit2 => Some(3),
            KeyCode::Digit3 => Some(4),
            KeyCode::Digit4 => Some(5),
            KeyCode::Digit5 => Some(6),
            KeyCode::Digit6 => Some(7),
            KeyCode::Digit7 => Some(8),
            KeyCode::Digit8 => Some(9),
            KeyCode::Digit9 => Some(10),
            KeyCode::Digit0 => Some(11),
            KeyCode::Minus => Some(12),
            KeyCode::Equal => Some(13),
            KeyCode::Backspace => Some(14),
            KeyCode::Tab => Some(15),
            KeyCode::KeyQ => Some(16),
            KeyCode::KeyW => Some(17),
            KeyCode::KeyE => Some(18),
            KeyCode::KeyR => Some(19),
            KeyCode::KeyT => Some(20),
            KeyCode::KeyY => Some(21),
            KeyCode::KeyU => Some(22),
            KeyCode::KeyI => Some(23),
            KeyCode::KeyO => Some(24),
            KeyCode::KeyP => Some(25),
            KeyCode::BracketLeft => Some(26),
            KeyCode::BracketRight => Some(27),
            KeyCode::Enter => Some(28),
            KeyCode::ControlLeft => Some(29),
            KeyCode::KeyA => Some(30),
            KeyCode::KeyS => Some(31),
            KeyCode::KeyD => Some(32),
            KeyCode::KeyF => Some(33),
            KeyCode::KeyG => Some(34),
            KeyCode::KeyH => Some(35),
            KeyCode::KeyJ => Some(36),
            KeyCode::KeyK => Some(37),
            KeyCode::KeyL => Some(38),
            KeyCode::Semicolon => Some(39),
            KeyCode::Quote => Some(40),
            KeyCode::Backquote => Some(41),
            KeyCode::ShiftLeft => Some(42),
            KeyCode::Backslash => Some(43),
            KeyCode::KeyZ => Some(44),
            KeyCode::KeyX => Some(45),
            KeyCode::KeyC => Some(46),
            KeyCode::KeyV => Some(47),
            KeyCode::KeyB => Some(48),
            KeyCode::KeyN => Some(49),
            KeyCode::KeyM => Some(50),
            KeyCode::Comma => Some(51),
            KeyCode::Period => Some(52),
            KeyCode::Slash => Some(53),
            KeyCode::ShiftRight => Some(54),
            KeyCode::NumpadMultiply => Some(55),
            KeyCode::AltLeft => Some(56),
            KeyCode::Space => Some(57),
            KeyCode::CapsLock => Some(58),
            KeyCode::F1 => Some(59),
            KeyCode::F2 => Some(60),
            KeyCode::F3 => Some(61),
            KeyCode::F4 => Some(62),
            KeyCode::F5 => Some(63),
            KeyCode::F6 => Some(64),
            KeyCode::F7 => Some(65),
            KeyCode::F8 => Some(66),
            KeyCode::F9 => Some(67),
            KeyCode::F10 => Some(68),
            KeyCode::NumLock => Some(69),
            KeyCode::ScrollLock => Some(70),
            KeyCode::Numpad7 => Some(71),
            KeyCode::Numpad8 => Some(72),
            KeyCode::Numpad9 => Some(73),
            KeyCode::NumpadSubtract => Some(74),
            KeyCode::Numpad4 => Some(75),
            KeyCode::Numpad5 => Some(76),
            KeyCode::Numpad6 => Some(77),
            KeyCode::NumpadAdd => Some(78),
            KeyCode::Numpad1 => Some(79),
            KeyCode::Numpad2 => Some(80),
            KeyCode::Numpad3 => Some(81),
            KeyCode::Numpad0 => Some(82),
            KeyCode::NumpadDecimal => Some(83),
            KeyCode::F11 => Some(87),
            KeyCode::F12 => Some(88),
            KeyCode::NumpadEnter => Some(96),
            KeyCode::ControlRight => Some(97),
            KeyCode::NumpadDivide => Some(98),
            KeyCode::AltRight => Some(100),
            KeyCode::Home => Some(102),
            KeyCode::ArrowUp => Some(103),
            KeyCode::PageUp => Some(104),
            KeyCode::ArrowLeft => Some(105),
            KeyCode::ArrowRight => Some(106),
            KeyCode::End => Some(107),
            KeyCode::ArrowDown => Some(108),
            KeyCode::PageDown => Some(109),
            KeyCode::Insert => Some(110),
            KeyCode::Delete => Some(111),
            KeyCode::SuperLeft => Some(125),
            KeyCode::SuperRight => Some(126),
            _ => None,
        },
        PhysicalKey::Unidentified(_) => None,
    };
    if let Some(code) = evdev {
        code + 8
    } else if let Some(sc) = physical_key.to_scancode() {
        (sc + 8) as i32
    } else {
        0
    }
}

/// Maps `winit::keyboard::Key` to Chromium/Windows `VK_*` virtual key code.
#[must_use]
pub fn winit_key_to_vk(key: &Key) -> i32 {
    match key {
        Key::Named(named) => match named {
            NamedKey::Backspace => 0x08,
            NamedKey::Tab => 0x09,
            NamedKey::Enter => 0x0D,
            NamedKey::Shift => 0x10,
            NamedKey::Control => 0x11,
            NamedKey::Alt => 0x12,
            NamedKey::Escape => 0x1B,
            NamedKey::Space => 0x20,
            NamedKey::Super => 0x5B,
            NamedKey::PageUp => 0x21,
            NamedKey::PageDown => 0x22,
            NamedKey::End => 0x23,
            NamedKey::Home => 0x24,
            NamedKey::ArrowLeft => 0x25,
            NamedKey::ArrowUp => 0x26,
            NamedKey::ArrowRight => 0x27,
            NamedKey::ArrowDown => 0x28,
            NamedKey::Delete => 0x2E,
            NamedKey::F5 => 0x74,
            _ => 0,
        },
        Key::Character(s) => {
            let Some(ch) = s.chars().next() else {
                return 0;
            };
            let upper = ch.to_ascii_uppercase();
            if upper.is_ascii_alphanumeric() {
                upper as i32
            } else {
                match ch {
                    // Shifted US top-row digits must map to VK_0..VK_9, NOT their ASCII codes
                    // (e.g. '!'=0x21 is VK_PRIOR/PageUp, '#'=0x23 is VK_END, '$'=0x24 is VK_HOME,
                    // '%'=0x25 is VK_LEFT, '&'=0x26 is VK_UP, '('=0x28 is VK_DOWN).
                    ')' => 0x30,
                    '!' => 0x31,
                    '@' => 0x32,
                    '#' => 0x33,
                    '$' => 0x34,
                    '%' => 0x35,
                    '^' => 0x36,
                    '&' => 0x37,
                    '*' => 0x38,
                    '(' => 0x39,
                    ';' | ':' => 0xBA,
                    '=' | '+' => 0xBB,
                    ',' | '<' => 0xBC,
                    '-' | '_' => 0xBD,
                    '.' | '>' => 0xBE,
                    '/' | '?' => 0xBF,
                    '`' | '~' => 0xC0,
                    '[' | '{' => 0xDB,
                    '\\' | '|' => 0xDC,
                    ']' | '}' => 0xDD,
                    '\'' | '"' => 0xDE,
                    _ => ch as i32,
                }
            }
        }
        _ => 0,
    }
}

fn sample_bgra_grid_3x3(bgra: &[u8], width: u32, height: u32) -> [[u8; 3]; 9] {
    let mut out = [[0x1Cu8, 0x1E, 0x24]; 9];
    if width == 0 || height == 0 || bgra.len() < (width as usize) * (height as usize) * 4 {
        return out;
    }
    let w = width as usize;
    let h = height as usize;
    for row in 0..3 {
        let y_start = (row * h) / 3;
        let y_end = ((row + 1) * h) / 3;
        for col in 0..3 {
            let x_start = (col * w) / 3;
            let x_end = ((col + 1) * w) / 3;
            let mut r_sum = 0u64;
            let mut g_sum = 0u64;
            let mut b_sum = 0u64;
            let mut count = 0u64;
            // Sample 4x4 = 16 sparse points per cell (144 pixels total, ~10us).
            for sy in 0..4 {
                let y = y_start + ((y_end - y_start) * (sy * 2 + 1)) / 8;
                let y = y.min(h - 1);
                for sx in 0..4 {
                    let x = x_start + ((x_end - x_start) * (sx * 2 + 1)) / 8;
                    let x = x.min(w - 1);
                    let off = (y * w + x) * 4;
                    let b = bgra[off] as u64;
                    let g = bgra[off + 1] as u64;
                    let r = bgra[off + 2] as u64;
                    r_sum += r;
                    g_sum += g;
                    b_sum += b;
                    count += 1;
                }
            }
            if count > 0 {
                out[row * 3 + col] = [
                    (r_sum / count) as u8,
                    (g_sum / count) as u8,
                    (b_sum / count) as u8,
                ];
            }
        }
    }
    out
}

fn persistent_profile_dir() -> PathBuf {
    crate::storage::cef_profile_dir()
}

fn map_cef_cursor(kind: CursorType) -> CursorIcon {
    if kind == CursorType::HAND {
        CursorIcon::PointingHand
    } else if kind == CursorType::IBEAM {
        CursorIcon::Text
    } else if kind == CursorType::CROSS {
        CursorIcon::Crosshair
    } else if kind == CursorType::WAIT {
        CursorIcon::Wait
    } else if kind == CursorType::HELP {
        CursorIcon::Help
    } else if kind == CursorType::EASTRESIZE
        || kind == CursorType::WESTRESIZE
        || kind == CursorType::EASTWESTRESIZE
    {
        CursorIcon::ResizeHorizontal
    } else if kind == CursorType::NORTHRESIZE
        || kind == CursorType::SOUTHRESIZE
        || kind == CursorType::NORTHSOUTHRESIZE
    {
        CursorIcon::ResizeVertical
    } else if kind == CursorType::NOTALLOWED {
        CursorIcon::NotAllowed
    } else if kind == CursorType::NONE {
        CursorIcon::None
    } else if kind == CursorType::GRAB {
        CursorIcon::Grab
    } else if kind == CursorType::GRABBING {
        CursorIcon::Grabbing
    } else {
        CursorIcon::Default
    }
}

/// Resolves a playable HTTP(S) URL for `mpv`, substituting `page_url` when `video_src` is a `blob:` URL.
#[must_use]
pub fn resolve_mpv_target_url(video_src: &str, page_url: &str) -> Option<String> {
    let v = video_src.trim();
    if (v.starts_with("http://") || v.starts_with("https://")) && !v.is_empty() {
        return Some(v.to_owned());
    }
    let p = page_url.trim();
    if (p.starts_with("http://") || p.starts_with("https://")) && !p.is_empty() {
        return Some(p.to_owned());
    }
    None
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                out.push(((hi << 4) | lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn escape_js_single_quoted(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out
}

fn pick_save_file_native(default_path: &str) -> Option<String> {
    crate::platform::pick_save_file("Save File", default_path)
}

fn pick_files_native(
    raw_mode: sys::cef_file_dialog_mode_t,
    title: &str,
    default_path: &str,
) -> Vec<String> {
    let base_mode = raw_mode as u32 & 0xFF;
    let is_folder = base_mode == sys::cef_file_dialog_mode_t::FILE_DIALOG_OPEN_FOLDER as u32;
    let is_multiple = base_mode == sys::cef_file_dialog_mode_t::FILE_DIALOG_OPEN_MULTIPLE as u32;
    let is_save = base_mode == sys::cef_file_dialog_mode_t::FILE_DIALOG_SAVE as u32;

    if is_folder {
        crate::platform::pick_folder(title, default_path)
            .into_iter()
            .collect()
    } else if is_save {
        crate::platform::pick_save_file(title, default_path)
            .into_iter()
            .collect()
    } else {
        crate::platform::pick_open_files(title, default_path, is_multiple, None, None)
    }
}

fn describe_media_permissions(mask: u32) -> (String, String) {
    let audio = (mask & 1) != 0;
    let video = (mask & 2) != 0;
    let screen = (mask & (4 | 8)) != 0;
    match (video, audio, screen) {
        (true, true, _) => (
            "media_av".to_owned(),
            "use your camera and microphone".to_owned(),
        ),
        (true, false, false) => ("camera".to_owned(), "use your camera".to_owned()),
        (false, true, false) => ("microphone".to_owned(), "use your microphone".to_owned()),
        (_, _, true) => ("screen_capture".to_owned(), "share your screen".to_owned()),
        _ => (format!("media_{mask}"), "access media devices".to_owned()),
    }
}

fn describe_prompt_permissions(mask: u32) -> (String, String) {
    let has = |t: sys::cef_permission_request_types_t| (mask & (t as u32)) != 0;
    if has(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_GEOLOCATION) {
        ("geolocation".to_owned(), "know your location".to_owned())
    } else if has(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_NOTIFICATIONS) {
        ("notifications".to_owned(), "show notifications".to_owned())
    } else if has(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_CLIPBOARD) {
        ("clipboard".to_owned(), "use your clipboard".to_owned())
    } else if has(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_MIDI_SYSEX) {
        ("midi".to_owned(), "use MIDI devices".to_owned())
    } else if has(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_CAMERA_STREAM) {
        ("camera".to_owned(), "use your camera".to_owned())
    } else if has(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_MIC_STREAM) {
        ("microphone".to_owned(), "use your microphone".to_owned())
    } else if has(sys::cef_permission_request_types_t::CEF_PERMISSION_TYPE_POINTER_LOCK) {
        (
            "pointer_lock".to_owned(),
            "lock your mouse pointer".to_owned(),
        )
    } else {
        (format!("perm_{mask}"), "access site permissions".to_owned())
    }
}

fn extract_host_lower(url: &str) -> Option<String> {
    adblock_engine::extract_host(url).map(|h| h.to_ascii_lowercase())
}

fn is_fingerprinting_request(lower_url: &str) -> bool {
    const PATTERNS: &[&str] = &[
        "fingerprint",
        "fpjs",
        "canvas-fp",
        "evercookie",
        "device-id",
        "telemetry",
        "pixel.",
        "/beacon",
    ];
    PATTERNS.iter().any(|p| lower_url.contains(p))
}

wrap_download_image_callback! {
    struct FaviconDownloadCallback {
        shared: SharedState,
        page_host: String,
        tab_id: TabId,
    }

    impl DownloadImageCallback {
        fn on_download_image_finished(
            &self,
            _image_url: Option<&CefString>,
            http_status_code: i32,
            image: Option<&mut Image>,
        ) {
            if !(200..300).contains(&http_status_code) {
                return;
            }
            let Some(img) = image else {
                return;
            };
            if img.is_empty() != 0 {
                return;
            }
            let mut pw = 0i32;
            let mut ph = 0i32;
            let Some(bv) = img.as_bitmap(
                1.0,
                ColorType::RGBA_8888,
                AlphaType::POSTMULTIPLIED,
                Some(&mut pw),
                Some(&mut ph),
            ) else {
                return;
            };
            if pw <= 0 || ph <= 0 {
                return;
            }
            let size = bv.size();
            let expected = (pw as usize)
                .saturating_mul(ph as usize)
                .saturating_mul(4);
            if size < expected || expected == 0 {
                return;
            }
            let mut buf = vec![0u8; size];
            let read = bv.data(Some(&mut buf), 0);
            if read < expected {
                return;
            }
            buf.truncate(expected);
            {
                let mut guard = self.shared.inner.lock().unwrap();
                guard
                    .pending_favicon_bitmaps
                    .push((self.page_host.clone(), pw as u32, ph as u32, buf));
            }
            self.shared.notify_if_active(self.tab_id);
        }
    }
}

fn resource_type_str(rt: ResourceType) -> &'static str {
    match rt {
        ResourceType::MAIN_FRAME => "document",
        ResourceType::SUB_FRAME => "subdocument",
        ResourceType::STYLESHEET => "stylesheet",
        ResourceType::SCRIPT => "script",
        ResourceType::IMAGE => "image",
        ResourceType::FONT_RESOURCE => "font",
        ResourceType::SUB_RESOURCE => "other",
        ResourceType::OBJECT => "object",
        ResourceType::MEDIA => "media",
        ResourceType::XHR => "xmlhttprequest",
        ResourceType::PING => "ping",
        ResourceType::CSP_REPORT => "csp_report",
        _ => "other",
    }
}

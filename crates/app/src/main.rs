//! Reactive `egui` 0.38.1 browser shell using direct `winit` + `egui-wgpu` (no `eframe`).

mod autocomplete;
mod backup;
#[cfg(feature = "cef")]
mod cef_host;
mod config;
#[cfg(all(feature = "cef", target_os = "linux"))]
mod dmabuf;
mod downloads;
mod favicons;
mod fx_theme;
mod importer;
mod ipc;
mod platform;
mod retro_audio;
mod session;
mod storage;
#[cfg(test)]
mod tests;
mod theme;
mod translate;
mod ui;
mod updater;
mod vault;

use session::{
    active_tab_url, clean_initial_state_for_window, default_new_tab_title, display_title_from_url,
    internal_title, normalize_or_search_url, reopen_closed_tab_or_session,
    restore_groups_from_snapshot, restore_state_from_snapshot, should_auto_restore_on_crash,
    should_use_session_persistence, snapshot_from_state, snapshot_from_state_with_clean_exit,
    snapshot_from_state_with_groups, snapshot_has_restorable_tabs,
};
#[cfg(test)]
use session::{clean_initial_state, parse_search_bang};

use std::collections::HashMap;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use adblock_engine::{extract_host, AdblockEngine};
use core::{BrowserState, DiscardPolicy, TabId, TabLifecycle, WorkspaceId};
use egui::{Context, CursorIcon, Id, Rect, TextureId, ViewportId};
use egui_wgpu::winit::Painter;
use egui_wgpu::{wgpu, RendererOptions};
use egui_winit::winit::application::ApplicationHandler;
use egui_winit::winit::dpi::LogicalSize;
#[cfg(feature = "cef")]
use egui_winit::winit::event::Ime;
use egui_winit::winit::event::{
    DeviceEvent, DeviceId, ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent,
};
use egui_winit::winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use egui_winit::winit::keyboard::{Key, ModifiersState, NamedKey};
use egui_winit::winit::window::{
    CursorGrabMode, Fullscreen, Icon, Window, WindowAttributes, WindowId,
};

#[cfg(feature = "cef")]
use cef_host::{
    cef_key_modifiers, cef_modifiers, is_pure_modifier_key, winit_key_to_vk,
    winit_physical_key_to_x11_keycode, AppEvent, CefHost,
};
#[cfg(not(feature = "cef"))]
#[derive(Clone, Debug)]
enum AppEvent {
    IpcWake,
}

use autocomplete::OmniboxState;
use config::{StartupBehavior, TabLayout, UiConfig};
use favicons::FaviconCache;
use retro_audio::RetroAudio;
use storage::{
    load_bookmarks, load_downloads, load_history, load_profiles, load_session, load_settings,
    now_unix_secs, sanitize_profile_id, save_bookmarks, save_downloads, save_history,
    save_profiles, save_session, save_settings, Bookmark, DownloadEntry, HistoryEntry, ProfileInfo,
};
#[cfg(feature = "cef")]
use theme::clamp_adaptive_rgb;
use theme::{
    apply_theme, load_fonts, paint_adaptive_gradient, paint_zen_gradient_with_custom, Palette,
};
use ui::internal_pages::{parse_internal_url, InternalPageState};
use ui::invaders::InvadersGame;
use ui::sidebar::{show_sidebar, show_vertical_tab_rail};
use ui::topbar::show_topbar;
use ui::viewport::{
    show_auth_prompt_modal, show_cert_error_modal, show_crashed_tab_overlay,
    show_external_protocol_modal, show_js_dialog_modal, show_permission_prompt_popover,
    show_viewport,
};
use ui::{
    AuthPromptPopup, CertErrorPopup, ClosingTabAnim, ContextMenuPopup, FindBarState, JsDialogPopup,
    PermissionPromptPopup, SidebarAnimState, UiAction,
};

#[cfg(feature = "cef")]
struct NativeOsrTexture {
    _texture: wgpu::Texture,
    _view: wgpu::TextureView,
    id: TextureId,
    width: u32,
    height: u32,
}

#[derive(Default)]
struct CliLaunchOptions {
    screenshot_out: Option<PathBuf>,
    screenshot_delay_ms: u64,
    tab_layout: Option<TabLayout>,
    open_menu: bool,
    open_url: Option<String>,
    focus_url: bool,
    query: Option<String>,
    positional_url: Option<String>,
    open_palette: bool,
    compact_mode: bool,
    bookmarks_bar: Option<bool>,
    open_extensions: bool,
    open_downloads: bool,
    open_site_info: bool,
    open_glance: Option<String>,
    open_scratchpad: bool,
    zoom_percent: Option<i32>,
    settings_section: Option<String>,
    wide_url_bar: bool,
    always_full_urls: bool,
    show_home_button: bool,
    density: Option<crate::config::UiDensity>,
    incognito: bool,
    cache_dir: Option<PathBuf>,
}

fn parse_cli_options() -> CliLaunchOptions {
    let args_vec: Vec<String> = std::env::args().skip(1).collect();
    let mut opts = CliLaunchOptions {
        screenshot_delay_ms: 800,
        incognito: has_incognito_flag(&args_vec),
        ..Default::default()
    };
    let mut args = args_vec.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--screenshot-out" => {
                if let Some(p) = args.next() {
                    opts.screenshot_out = Some(PathBuf::from(p));
                }
            }
            "--screenshot-delay-ms" => {
                if let Some(ms) = args.next().and_then(|v| v.parse::<u64>().ok()) {
                    opts.screenshot_delay_ms = ms;
                }
            }
            "--tab-layout" => {
                if let Some(v) = args.next() {
                    opts.tab_layout = match v.to_ascii_lowercase().as_str() {
                        "horizontal" => Some(TabLayout::HorizontalTopBar),
                        "vertical" => Some(TabLayout::VerticalSidebar),
                        "topbar-vertical" => Some(TabLayout::TopbarWithVerticalTabs),
                        _ => None,
                    };
                }
            }
            "--open-menu" => opts.open_menu = true,
            "--open-palette" => opts.open_palette = true,
            "--open-extensions" => opts.open_extensions = true,
            "--open-downloads" => opts.open_downloads = true,
            "--open-site-info" => opts.open_site_info = true,
            "--open-scratchpad" => opts.open_scratchpad = true,
            "--incognito" => opts.incognito = true,
            "--tor" => {
                opts.incognito = true;
                if opts.cache_dir.is_none() {
                    opts.cache_dir = Some(
                        std::env::temp_dir().join(format!("shizu-tor-{}", std::process::id())),
                    );
                }
            }
            "--cache-dir" => {
                if let Some(p) = args.next() {
                    opts.cache_dir = Some(PathBuf::from(p));
                }
            }
            "--open-glance" => {
                if let Some(u) = args.next() {
                    opts.open_glance = Some(u);
                }
            }
            "--compact" => opts.compact_mode = true,
            "--bookmarks-bar" => opts.bookmarks_bar = Some(true),
            "--no-bookmarks-bar" => opts.bookmarks_bar = Some(false),
            "--zoom" => {
                if let Some(pct) = args.next().and_then(|v| v.parse::<i32>().ok()) {
                    opts.zoom_percent = Some(pct.clamp(25, 300));
                }
            }
            "--settings-section" => {
                if let Some(s) = args.next() {
                    opts.settings_section = Some(s);
                }
            }
            "--wide-url-bar" => opts.wide_url_bar = true,
            "--always-full-urls" => opts.always_full_urls = true,
            "--show-home-button" => opts.show_home_button = true,
            "--density" => {
                if let Some(d) = args.next() {
                    opts.density = match d.to_ascii_lowercase().as_str() {
                        "compact" | "tight" => Some(crate::config::UiDensity::Tight),
                        "default" | "normal" => Some(crate::config::UiDensity::Normal),
                        "comfortable" | "relaxed" => Some(crate::config::UiDensity::Relaxed),
                        _ => None,
                    };
                }
            }
            "--open-url" => {
                if let Some(u) = args.next() {
                    opts.open_url = Some(u);
                }
            }
            "--focus-url" => opts.focus_url = true,
            "--query" => {
                if let Some(q) = args.next() {
                    opts.query = Some(q);
                }
            }
            _ if !arg.starts_with('-') && opts.positional_url.is_none() => {
                opts.positional_url = Some(arg);
            }
            _ => {}
        }
    }
    opts
}

struct BrowserApp {
    egui_ctx: Context,
    painter: Painter,
    egui_state: Option<egui_winit::State>,
    window: Option<Arc<Window>>,
    modifiers: ModifiersState,
    #[allow(dead_code)]
    proxy: EventLoopProxy<AppEvent>,

    state: BrowserState,
    adblock: Arc<AdblockEngine>,
    config: UiConfig,
    favicons: FaviconCache,
    favicon_urls: HashMap<TabId, String>,
    url_draft: String,
    focus_url: bool,
    omnibox: OmniboxState,
    menu_open: bool,
    zoom_percent: i32,
    anim: SidebarAnimState,
    updater: updater::UpdaterHandle,
    adaptive_current: [[f32; 3]; 9],
    adaptive_target: Option<[[f32; 3]; 9]>,
    adaptive_last_tick: Instant,
    next_repaint_at: Option<Instant>,

    bookmarks: Vec<Bookmark>,
    history: Vec<HistoryEntry>,
    downloads: Vec<DownloadEntry>,
    recently_closed: Vec<(WorkspaceId, String, String)>,
    last_closed_session: Option<storage::SessionSnapshot>,
    page_state: InternalPageState,
    invaders: InvadersGame,
    audio: RetroAudio,
    find_bar: FindBarState,
    command_palette: ui::command_palette::CommandPaletteState,
    context_menu: Option<ContextMenuPopup>,
    permission_prompt: Option<PermissionPromptPopup>,
    js_dialog: Option<JsDialogPopup>,
    cert_error: Option<CertErrorPopup>,
    auth_prompt: Option<AuthPromptPopup>,
    crashed_tabs: HashMap<TabId, String>,
    private_tabs: std::collections::HashSet<TabId>,
    is_incognito: bool,
    #[cfg_attr(not(feature = "cef"), allow(dead_code))]
    custom_cache_dir: Option<PathBuf>,
    credentials: Vec<storage::SavedCredential>,
    vault_password: Option<zeroize::Zeroizing<String>>,
    vault_unlocked_at: Option<Instant>,
    scratchpad_open: bool,
    scratchpad_text: String,
    scratchpad_dirty_since: Option<Instant>,
    glance: ui::glance::GlanceState,
    settings_dirty_since: Option<Instant>,
    #[cfg(unix)]
    ipc_server: Option<ipc::IpcServer>,
    external_protocol_url: Option<String>,
    should_exit: bool,

    viewport_rect: Rect,
    pointer_pos: (f32, f32),
    left_button_down: bool,
    #[allow(dead_code)]
    last_click: Option<(Instant, f32, f32)>,
    webview_focused: bool,
    pointer_locked: bool,
    webview_cursor: CursorIcon,
    #[cfg_attr(not(feature = "cef"), allow(dead_code))]
    mouse_coalescer: MouseMoveCoalescer,
    #[cfg_attr(not(feature = "cef"), allow(dead_code))]
    swipe_nav: SwipeNavState,
    frame_stats: Option<FrameStats>,
    screenshot_out: Option<PathBuf>,
    screenshot_delay_ms: u64,
    screenshot_deadline: Option<Instant>,
    screenshot_in_flight: bool,
    screenshot_done: Arc<AtomicBool>,
    pending_bg_tasks: Arc<std::sync::Mutex<Vec<BgTaskResult>>>,
    #[cfg(feature = "cef")]
    cef_texture: Option<NativeOsrTexture>,
    #[cfg(feature = "cef")]
    cef_secondary_texture: Option<NativeOsrTexture>,
    #[cfg(feature = "cef")]
    cef_host: Option<CefHost>,
    #[cfg(feature = "cef")]
    dmabuf_enabled: bool,
    #[cfg_attr(not(feature = "cef"), allow(dead_code))]
    cef_resize: DeferredCefResize,
}

/// Decouples CEF `was_resized()` from per-frame sidebar/window animations.
/// Fires exactly once when animations stop and `desired` has been stable for `debounce`,
/// then runs a short cubic-out fade veil (`fade_duration`) before settling to idle.
#[derive(Debug)]
pub(crate) struct DeferredCefResize {
    pending: Option<(u32, u32, f32)>,
    applied: Option<(u32, u32, f32)>,
    last_change_at: Option<Instant>,
    fade_started_at: Option<Instant>,
    fade_duration: Duration,
}

impl Default for DeferredCefResize {
    fn default() -> Self {
        Self {
            pending: None,
            applied: None,
            last_change_at: None,
            fade_started_at: None,
            fade_duration: Duration::from_millis(95),
        }
    }
}

impl DeferredCefResize {
    #[allow(dead_code)]
    pub fn poll(
        &mut self,
        desired: (u32, u32, f32),
        animating: bool,
        now: Instant,
        debounce: Duration,
    ) -> Option<(u32, u32, f32)> {
        if self.applied == Some(desired) {
            self.pending = None;
            self.last_change_at = None;
            return None;
        }
        if self.pending != Some(desired) {
            self.pending = Some(desired);
            if self.last_change_at.is_none() {
                self.last_change_at = Some(now);
            }
        }
        if animating {
            return None;
        }
        if let Some(last) = self.last_change_at {
            if now.duration_since(last) >= debounce {
                let had_prev = self.applied.is_some();
                self.applied = Some(desired);
                self.pending = None;
                self.last_change_at = None;
                if had_prev {
                    self.fade_started_at = Some(now);
                }
                return Some(desired);
            }
        }
        None
    }

    #[allow(dead_code)]
    pub fn has_pending(&self) -> bool {
        self.pending.is_some()
    }

    /// Returns the end-of-resize crossfade veil alpha (`0.0..=1.0`), settling to `0.0`.
    #[allow(dead_code)]
    pub fn fade_alpha(&mut self, now: Instant) -> f32 {
        let Some(started) = self.fade_started_at else {
            return 0.0;
        };
        let dur = self.fade_duration.as_secs_f32().max(0.001);
        let t = (now.duration_since(started).as_secs_f32() / dur).clamp(0.0, 1.0);
        if t >= 1.0 {
            self.fade_started_at = None;
            return 0.0;
        }
        // Fast cubic-out fade from 1.0 -> 0.0
        (1.0 - t).powi(3)
    }
}

enum BgTaskResult {
    ExtensionInstalled(Result<(String, crate::config::ExtensionManifestInfo), String>),
    ExtensionFolderPicked(Option<String>),
    #[cfg(feature = "cef")]
    ClipboardPaste {
        tab_id: TabId,
        files: Vec<(String, String, String)>,
    },
}

impl BrowserApp {
    fn new(proxy: EventLoopProxy<AppEvent>) -> Self {
        let egui_ctx = Context::default();
        load_fonts(&egui_ctx);
        let cli = parse_cli_options();
        let mut config = load_settings();
        apply_fx_theme_to_ctx(&egui_ctx, &config.custom_theme_path);
        if let Some(layout) = cli.tab_layout {
            config.tab_layout = layout;
            if layout == TabLayout::HorizontalTopBar && cli.bookmarks_bar.is_none() {
                config.show_bookmarks_bar = true;
                config.bookmarks_bar_mode = config::BookmarksBarMode::Always;
            }
        }
        if cli.compact_mode {
            config.compact_mode = true;
            config.ui_density = crate::config::UiDensity::Tight;
        }
        if let Some(d) = cli.density {
            config.ui_density = d;
            config.compact_mode = d == crate::config::UiDensity::Tight;
        }
        if cli.wide_url_bar {
            config.wide_address_bar = true;
        }
        if cli.always_full_urls {
            config.always_show_full_urls = true;
        }
        if cli.show_home_button {
            config.show_home_button = true;
        }
        let _ = theme::load_fonts_for_family(&egui_ctx, config.ui_font_family);
        theme::apply_ui_font_scale(&egui_ctx, config.ui_font_family, config.ui_font_size_px);
        egui_ctx.set_zoom_factor(config::clamp_ui_scale(config.ui_scale));
        if let Some(show_bm) = cli.bookmarks_bar {
            config.show_bookmarks_bar = show_bm;
            config.bookmarks_bar_mode = if show_bm {
                config::BookmarksBarMode::Always
            } else {
                config::BookmarksBarMode::Never
            };
        }
        if let Some(pct) = cli.zoom_percent {
            config.default_zoom_percent = pct;
        }
        let is_incognito = cli.incognito;
        let is_secondary_window = cli.cache_dir.is_some();
        let use_session = should_use_session_persistence(is_incognito, is_secondary_window);
        egui_ctx.data_mut(|d| {
            d.insert_temp(Id::unique("window_is_incognito"), is_incognito);
        });
        let prev_session = if use_session { load_session() } else { None };
        let mut last_closed_session: Option<storage::SessionSnapshot> = None;
        let mut restored_groups: (Vec<ui::TabGroup>, u64) = (Vec::new(), 0);
        let mut state = if !use_session {
            // Incognito and secondary windows always start with one blank tab
            // without restoring or overwriting the primary window's session.json.
            clean_initial_state_for_window(is_incognito)
        } else if prev_session
            .as_ref()
            .is_some_and(should_auto_restore_on_crash)
        {
            // Previous run ended uncleanly (crash/kill): auto-restore saved tabs once
            // and immediately mark clean_exit = false on disk while running.
            let snap = prev_session.expect("checked is_some_and");
            let restored = restore_state_from_snapshot(snap.clone());
            restored_groups = restore_groups_from_snapshot(&restored, &snap);
            restored
        } else {
            match config.startup_behavior {
                StartupBehavior::NewTab => {
                    if let Some(snap) = prev_session.filter(snapshot_has_restorable_tabs) {
                        last_closed_session = Some(snap);
                    }
                    clean_initial_state_for_window(is_incognito)
                }
                StartupBehavior::SpecificUrl => {
                    if let Some(snap) = prev_session.filter(snapshot_has_restorable_tabs) {
                        last_closed_session = Some(snap);
                    }
                    let mut s = BrowserState::new("Workspace 1");
                    if !config.startup_url.trim().is_empty() {
                        let url =
                            normalize_or_search_url(&config.startup_url, config.search_engine);
                        let title = display_title_from_url(&url);
                        let ws = s.active_workspace_id();
                        s.open_tab(ws, title, url, true);
                    } else {
                        let ws = s.active_workspace_id();
                        s.open_tab(ws, default_new_tab_title(is_incognito), "", true);
                    }
                    s
                }
                StartupBehavior::RestoreSession => match prev_session {
                    Some(snap) => {
                        if !snap.workspaces.is_empty() {
                            let restored = restore_state_from_snapshot(snap.clone());
                            restored_groups = restore_groups_from_snapshot(&restored, &snap);
                            restored
                        } else {
                            clean_initial_state_for_window(is_incognito)
                        }
                    }
                    None => clean_initial_state_for_window(is_incognito),
                },
            }
        };
        // Mark the running session unclean until a graceful shutdown writes clean_exit = true.
        if use_session && last_closed_session.is_none() {
            save_session(&snapshot_from_state_with_clean_exit(
                &state,
                config.restore_session,
                false,
            ));
        }
        if let Some(raw_url) = cli.open_url.or(cli.positional_url) {
            let arg_url = normalize_or_search_url(&raw_url, config.search_engine);
            let ws = state.active_workspace_id();
            let title = if parse_internal_url(&arg_url).is_some() {
                internal_title(&arg_url)
            } else {
                display_title_from_url(&arg_url)
            };
            state.open_tab(ws, title, arg_url, true);
        } else if !config.onboarding_completed {
            let ws = state.active_workspace_id();
            let reused = if let Some(tab) = state.active_tab_id().and_then(|id| state.tab_mut(id)) {
                if tab.url.is_empty() {
                    tab.url = "browser://welcome".to_owned();
                    tab.title = "Welcome".to_owned();
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !reused {
                state.open_tab(ws, "Welcome", "browser://welcome", true);
            }
        }
        apply_theme(&egui_ctx, config.theme, config.accent);
        let updater = updater::UpdaterHandle::default();
        egui_ctx.data_mut(|d| {
            d.insert_temp(Id::unique("shizu_updater_handle"), updater.clone());
        });

        // Keep DMA-BUF zero-copy opt-in via SHIZU_DMABUF=1 until explicit Vulkan semaphore sync
        // is wired; default to artifact-free on_paint readback.
        let (mut wgpu_cfg, dmabuf_enabled) = {
            #[cfg(all(feature = "cef", target_os = "linux"))]
            let res = if std::env::var("SHIZU_DMABUF").as_deref() == Ok("1") {
                dmabuf::try_create_dmabuf_wgpu_config()
            } else {
                (egui_wgpu::WgpuConfiguration::default(), false)
            };
            #[cfg(not(all(feature = "cef", target_os = "linux")))]
            let res = (egui_wgpu::WgpuConfiguration::default(), false);
            res
        };
        wgpu_cfg.surface.present_mode = match std::env::var("SHIZU_PRESENT_MODE")
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Ok("mailbox") => wgpu::PresentMode::Mailbox,
            Ok("fifo") => wgpu::PresentMode::Fifo,
            _ => wgpu::PresentMode::Fifo,
        };
        wgpu_cfg.surface.desired_maximum_frame_latency = Some(2);
        #[cfg(not(all(feature = "cef", target_os = "linux")))]
        let _dmabuf_enabled = dmabuf_enabled;

        let painter = pollster::block_on(Painter::new(
            egui_ctx.clone(),
            wgpu_cfg,
            true,
            RendererOptions::default(),
        ));

        let adblock = AdblockEngine::with_cached_lists();
        adblock.set_enabled(config.adblock_enabled);
        let url_draft = cli.query.unwrap_or_else(|| active_tab_url(&state));
        let bookmarks = load_bookmarks();
        let zoom_percent = config.default_zoom_percent;
        let mut anim = SidebarAnimState {
            tab_groups: restored_groups.0,
            next_group_id: restored_groups.1,
            ..Default::default()
        };
        if cli.open_extensions {
            anim.extensions_popover_open = true;
        }
        if cli.open_downloads {
            anim.downloads_popover_open = true;
        }
        if cli.open_site_info {
            anim.site_info_open = true;
        }
        let mut page_state = InternalPageState::default();
        let cred_path = storage::profile_data_dir().join("credentials.json");
        if let Ok(raw) = std::fs::read_to_string(&cred_path) {
            if vault::is_encrypted_vault(&raw) {
                page_state.vault_encrypted = true;
                page_state.vault_locked = true;
            }
        }
        if let Some(sec) = cli.settings_section.as_deref() {
            page_state.settings_category = match sec.to_ascii_lowercase().as_str() {
                "appearance" => ui::settings_page::SettingsCategory::Appearance,
                "profiles" => ui::settings_page::SettingsCategory::Profiles,
                "shields" => ui::settings_page::SettingsCategory::Shields,
                "privacy" => ui::settings_page::SettingsCategory::Privacy,
                "search" | "search-engine" => ui::settings_page::SettingsCategory::SearchEngine,
                "extensions" => ui::settings_page::SettingsCategory::Extensions,
                "downloads" => ui::settings_page::SettingsCategory::Downloads,
                "languages" => ui::settings_page::SettingsCategory::Languages,
                "performance" => ui::settings_page::SettingsCategory::Performance,
                "system" => ui::settings_page::SettingsCategory::System,
                "updates" => ui::settings_page::SettingsCategory::Updates,
                "about" => ui::settings_page::SettingsCategory::About,
                _ => ui::settings_page::SettingsCategory::GetStarted,
            };
        }

        Self {
            egui_ctx,
            painter,
            egui_state: None,
            window: None,
            modifiers: ModifiersState::empty(),
            proxy: proxy.clone(),
            state,
            adblock,
            config,
            favicons: FaviconCache::new(),
            favicon_urls: HashMap::new(),
            url_draft,
            focus_url: cli.focus_url,
            omnibox: OmniboxState::default(),
            menu_open: cli.open_menu,
            zoom_percent,
            anim,
            updater,
            adaptive_current: [[28.0, 30.0, 36.0]; 9],
            adaptive_target: None,
            adaptive_last_tick: Instant::now(),
            next_repaint_at: None,
            bookmarks,
            history: load_history(),
            downloads: load_downloads(),
            recently_closed: Vec::new(),
            last_closed_session,
            page_state,
            invaders: InvadersGame::default(),
            audio: RetroAudio::default(),
            find_bar: FindBarState::default(),
            command_palette: ui::command_palette::CommandPaletteState {
                open: cli.open_palette,
                focus_requested: cli.open_palette,
                ..Default::default()
            },
            context_menu: None,
            permission_prompt: None,
            js_dialog: None,
            cert_error: None,
            auth_prompt: None,
            crashed_tabs: HashMap::new(),
            private_tabs: std::collections::HashSet::new(),
            is_incognito,
            custom_cache_dir: cli.cache_dir,
            credentials: {
                let cred_path = storage::profile_data_dir().join("credentials.json");
                let raw = std::fs::read_to_string(&cred_path).unwrap_or_default();
                if vault::is_encrypted_vault(&raw) {
                    Vec::new()
                } else {
                    storage::load_credentials()
                }
            },
            vault_password: None,
            vault_unlocked_at: None,
            scratchpad_open: cli.open_scratchpad,
            scratchpad_text: storage::load_scratchpad(),
            scratchpad_dirty_since: None,
            glance: {
                let mut g = ui::glance::GlanceState::default();
                if let Some(u) = cli.open_glance {
                    let t = display_title_from_url(&u);
                    g.open_url(t, u);
                }
                g
            },
            settings_dirty_since: None,
            should_exit: false,
            #[cfg(unix)]
            ipc_server: {
                let ipc_proxy = proxy.clone();
                let sock = ipc::socket_path(storage::active_profile_id());
                ipc::IpcServer::bind(sock, move || {
                    let _ = ipc_proxy.send_event(AppEvent::IpcWake);
                })
            },
            external_protocol_url: None,
            viewport_rect: Rect::NOTHING,
            pointer_pos: (0.0, 0.0),
            left_button_down: false,
            last_click: None,
            webview_focused: false,
            pointer_locked: false,
            webview_cursor: CursorIcon::Default,
            mouse_coalescer: MouseMoveCoalescer::default(),
            swipe_nav: SwipeNavState::default(),
            frame_stats: if std::env::var("SHIZU_FRAME_STATS").as_deref() == Ok("1") {
                Some(FrameStats::new())
            } else {
                None
            },
            screenshot_out: cli.screenshot_out,
            screenshot_delay_ms: cli.screenshot_delay_ms,
            screenshot_deadline: None,
            screenshot_in_flight: false,
            screenshot_done: Arc::new(AtomicBool::new(false)),
            pending_bg_tasks: Arc::new(std::sync::Mutex::new(Vec::new())),
            #[cfg(feature = "cef")]
            cef_texture: None,
            #[cfg(feature = "cef")]
            cef_secondary_texture: None,
            #[cfg(feature = "cef")]
            cef_host: None,
            #[cfg(feature = "cef")]
            dmabuf_enabled,
            cef_resize: DeferredCefResize::default(),
        }
    }

    #[cfg(feature = "cef")]
    fn clear_cef_texture(&mut self) {
        if let Some(prev) = self.cef_texture.take() {
            if let Some(render_state) = self.painter.render_state() {
                render_state.renderer.write().free_texture(&prev.id);
            }
        }
    }

    #[cfg(feature = "cef")]
    fn clear_secondary_cef_texture(&mut self) {
        if let Some(prev) = self.cef_secondary_texture.take() {
            if let Some(render_state) = self.painter.render_state() {
                render_state.renderer.write().free_texture(&prev.id);
            }
        }
    }

    #[cfg(feature = "cef")]
    fn upload_secondary_osr_frame(&mut self, frame: &cef_host::OsrFrame) {
        let Some(render_state) = self.painter.render_state() else {
            return;
        };
        if frame.width == 0 || frame.height == 0 {
            return;
        }
        let needs_recreate = self
            .cef_secondary_texture
            .as_ref()
            .is_none_or(|t| t.width != frame.width || t.height != frame.height);
        if needs_recreate {
            let texture = render_state
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("cef_osr_secondary_bgra"),
                    size: wgpu::Extent3d {
                        width: frame.width,
                        height: frame.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut renderer = render_state.renderer.write();
            let id = match &self.cef_secondary_texture {
                Some(prev) => {
                    renderer.update_egui_texture_from_wgpu_texture(
                        &render_state.device,
                        &view,
                        wgpu::FilterMode::Linear,
                        prev.id,
                    );
                    prev.id
                }
                None => renderer.register_native_texture(
                    &render_state.device,
                    &view,
                    wgpu::FilterMode::Linear,
                ),
            };
            self.cef_secondary_texture = Some(NativeOsrTexture {
                _texture: texture,
                _view: view,
                id,
                width: frame.width,
                height: frame.height,
            });
        }
        if let Some(tex) = &self.cef_secondary_texture {
            render_state.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex._texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &frame.bgra,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(frame.width * 4),
                    rows_per_image: Some(frame.height),
                },
                wgpu::Extent3d {
                    width: frame.width,
                    height: frame.height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }

    #[cfg(all(feature = "cef", target_os = "linux"))]
    fn upload_dmabuf_frame(&mut self, frame: dmabuf::DmabufFrame) {
        let Some(render_state) = self.painter.render_state() else {
            return;
        };
        if frame.width == 0 || frame.height == 0 {
            return;
        }
        let needs_recreate = self
            .cef_texture
            .as_ref()
            .is_none_or(|t| t.width != frame.width || t.height != frame.height);

        if needs_recreate {
            let texture = render_state
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("cef_dmabuf_target_bgra"),
                    size: wgpu::Extent3d {
                        width: frame.width,
                        height: frame.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut renderer = render_state.renderer.write();
            let id = match &self.cef_texture {
                Some(prev) => {
                    renderer.update_egui_texture_from_wgpu_texture(
                        &render_state.device,
                        &view,
                        wgpu::FilterMode::Linear,
                        prev.id,
                    );
                    prev.id
                }
                None => renderer.register_native_texture(
                    &render_state.device,
                    &view,
                    wgpu::FilterMode::Linear,
                ),
            };
            self.cef_texture = Some(NativeOsrTexture {
                _texture: texture,
                _view: view,
                id,
                width: frame.width,
                height: frame.height,
            });
        }

        let Some(tex) = &self.cef_texture else {
            return;
        };
        if let Err(err) = dmabuf::copy_dmabuf_to_texture(
            &render_state.device,
            &render_state.queue,
            &frame,
            &tex._texture,
            needs_recreate,
        ) {
            eprintln!("[shizu] DMA-BUF copy failed: {err}");
        } else if {
            static PERF_LOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *PERF_LOG.get_or_init(|| std::env::var("SHIZU_PERF_LOG").as_deref() == Ok("1"))
        } {
            use std::sync::atomic::{AtomicU64, Ordering};
            static FRAMES: AtomicU64 = AtomicU64::new(0);
            static LAST_MS: AtomicU64 = AtomicU64::new(0);
            static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
            let elapsed_ms = START.get_or_init(Instant::now).elapsed().as_millis() as u64;
            let count = FRAMES.fetch_add(1, Ordering::Relaxed) + 1;
            let prev = LAST_MS.load(Ordering::Relaxed);
            if elapsed_ms.saturating_sub(prev) >= 1000
                && LAST_MS
                    .compare_exchange(prev, elapsed_ms, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
            {
                let dt = (elapsed_ms - prev).max(1) as f64 / 1000.0;
                FRAMES.store(0, Ordering::Relaxed);
                eprintln!(
                    "[shizu-perf] dmabuf fps={:.1} ({}x{})",
                    count as f64 / dt,
                    frame.width,
                    frame.height
                );
            }
        }
    }

    #[cfg(feature = "cef")]
    fn upload_osr_frame(&mut self, frame: &cef_host::OsrFrame) {
        let Some(render_state) = self.painter.render_state() else {
            return;
        };
        if frame.width == 0 || frame.height == 0 {
            return;
        }

        let needs_recreate = self
            .cef_texture
            .as_ref()
            .is_none_or(|t| t.width != frame.width || t.height != frame.height);

        if needs_recreate {
            let texture = render_state
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("cef_osr_bgra"),
                    size: wgpu::Extent3d {
                        width: frame.width,
                        height: frame.height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Bgra8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let mut renderer = render_state.renderer.write();
            let id = match &self.cef_texture {
                Some(prev) => {
                    renderer.update_egui_texture_from_wgpu_texture(
                        &render_state.device,
                        &view,
                        wgpu::FilterMode::Linear,
                        prev.id,
                    );
                    prev.id
                }
                None => renderer.register_native_texture(
                    &render_state.device,
                    &view,
                    wgpu::FilterMode::Linear,
                ),
            };
            self.cef_texture = Some(NativeOsrTexture {
                _texture: texture,
                _view: view,
                id,
                width: frame.width,
                height: frame.height,
            });
        }

        let Some(tex) = &self.cef_texture else {
            return;
        };

        if needs_recreate || frame.dirty_rects.is_empty() {
            render_state.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex._texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &frame.bgra,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(frame.width * 4),
                    rows_per_image: Some(frame.height),
                },
                wgpu::Extent3d {
                    width: frame.width,
                    height: frame.height,
                    depth_or_array_layers: 1,
                },
            );
        } else {
            let row_bytes = (frame.width as usize) * 4;
            for r in &frame.dirty_rects {
                if r.width == 0 || r.height == 0 {
                    continue;
                }
                let start = (r.y as usize) * row_bytes + (r.x as usize) * 4;
                if start >= frame.bgra.len() {
                    continue;
                }
                let needed = (r.height as usize - 1) * row_bytes + (r.width as usize) * 4;
                let end = (start + needed).min(frame.bgra.len());
                render_state.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &tex._texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: r.x,
                            y: r.y,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &frame.bgra[start..end],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(frame.width * 4),
                        rows_per_image: Some(r.height),
                    },
                    wgpu::Extent3d {
                        width: r.width,
                        height: r.height,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    #[cfg(feature = "cef")]
    fn poll_cef_updates(&mut self) {
        let Some(cef) = &self.cef_host else {
            return;
        };
        let updates = cef.take_updates();
        let active_id = self.state.active_tab_id();

        let mut frame_to_upload = None;
        let mut sec_frame_to_upload = None;
        let mut translate_extracted: Option<(TabId, Vec<String>)> = None;
        let sec_id = self.anim.split_secondary_tab;
        #[cfg(target_os = "linux")]
        let mut dmabuf_to_upload: Option<dmabuf::DmabufFrame> = None;
        let mut offline_trigger: Option<(TabId, String)> = None;

        let mut pointer_lock_req: Option<bool> = None;

        for upd in updates {
            #[cfg(target_os = "linux")]
            if let Some(dmabuf) = upd.dmabuf {
                if active_id == Some(upd.tab_id) {
                    dmabuf_to_upload = Some(dmabuf);
                }
            }
            if let Some(frame) = upd.frame {
                if active_id == Some(upd.tab_id) {
                    frame_to_upload = Some(frame);
                } else if sec_id == Some(upd.tab_id) {
                    sec_frame_to_upload = Some(frame);
                }
            }
            if let Some(texts) = upd.translate_texts {
                if active_id == Some(upd.tab_id) {
                    translate_extracted = Some((upd.tab_id, texts));
                }
            }
            if let Some(cursor) = upd.cursor {
                if active_id == Some(upd.tab_id) {
                    self.webview_cursor = cursor;
                }
            }
            if let Some(pl) = upd.pointer_lock {
                if active_id == Some(upd.tab_id) {
                    pointer_lock_req = Some(pl);
                }
            }
            if let Some(playing) = upd.playing_audio {
                if let Some(tab) = self.state.tab_mut(upd.tab_id) {
                    tab.protection.playing_audio = playing;
                }
            }
            if let Some(err) = upd.offline_error {
                offline_trigger = Some((upd.tab_id, err));
            }
            if let Some(find_res) = upd.find_result {
                if active_id == Some(upd.tab_id) {
                    self.find_bar.active_match = find_res.active_match;
                    self.find_bar.total_matches = find_res.total_matches;
                }
            }
            if let Some(cm) = upd.context_menu {
                if active_id == Some(upd.tab_id) {
                    self.context_menu = Some(ContextMenuPopup {
                        screen_pos: egui::pos2(
                            (self.viewport_rect.left() + cm.x as f32).round(),
                            (self.viewport_rect.top() + cm.y as f32).round(),
                        ),
                        link_url: cm.link_url,
                        src_url: cm.src_url,
                        selection_text: cm.selection_text,
                        is_editable: cm.is_editable,
                        page_url: cm.page_url,
                    });
                }
            }
            if let Some(fs) = upd.fullscreen {
                if active_id == Some(upd.tab_id) {
                    if let Some(window) = &self.window {
                        window.set_fullscreen(if fs {
                            Some(Fullscreen::Borderless(None))
                        } else {
                            None
                        });
                    }
                }
            }

            let has_url = self
                .state
                .tab(upd.tab_id)
                .is_some_and(|t| !t.url.is_empty() && parse_internal_url(&t.url).is_none());
            if has_url {
                if let Some(new_title) = upd.title {
                    if let Some(tab) = self.state.tab_mut(upd.tab_id) {
                        tab.title = new_title;
                    }
                }
                if let Some(new_url) = upd.url {
                    let prev_host = self
                        .state
                        .tab(upd.tab_id)
                        .and_then(|t| extract_host(&t.url));
                    let next_host = extract_host(&new_url);
                    if prev_host != next_host {
                        self.favicon_urls.remove(&upd.tab_id);
                    }
                    let title = self
                        .state
                        .tab(upd.tab_id)
                        .map_or_else(|| new_url.clone(), |t| t.title.clone());
                    self.record_history(&title, &new_url);
                    if let Some(tab) = self.state.tab_mut(upd.tab_id) {
                        tab.url = new_url;
                    }
                    if active_id == Some(upd.tab_id) {
                        self.sync_url_draft();
                    }
                }
                if let Some(is_loading) = upd.is_loading {
                    if let Some(tab) = self.state.tab_mut(upd.tab_id) {
                        tab.protection.is_loading = is_loading;
                    }
                }
                if let Some(blocked) = upd.blocked_count {
                    if let Some(tab) = self.state.tab_mut(upd.tab_id) {
                        tab.blocked_count = blocked;
                    }
                }
                if let Some(fav_url) = upd.favicon_url {
                    self.favicon_urls.insert(upd.tab_id, fav_url);
                }
            }
        }

        if let Some(sec_frame) = sec_frame_to_upload {
            self.upload_secondary_osr_frame(&sec_frame);
            if let (Some(cef), Some(sid)) = (&self.cef_host, sec_id) {
                cef.recycle_frame(sid, sec_frame);
            }
        }
        if let Some((_tid, texts)) = translate_extracted {
            self.anim
                .translate
                .begin_dom_translation(self.egui_ctx.clone(), texts);
        }
        if let (Some(cef), Some(aid)) = (&self.cef_host, active_id) {
            let batches: Vec<_> = self
                .anim
                .translate
                .pending_page_batches
                .lock()
                .unwrap()
                .drain(..)
                .collect();
            for (start_idx, translated_batch, detected) in batches {
                if self.anim.translate.detected_lang.is_none() {
                    self.anim.translate.detected_lang = detected;
                }
                let js = translate::build_apply_batch_js(start_idx, &translated_batch);
                cef.execute_js(aid, &js);
                self.anim.translate.page_done += translated_batch.len();
                if self.anim.translate.page_done >= self.anim.translate.page_total {
                    self.anim.translate.loading = false;
                }
            }
            if let Some(show_tr) = self.anim.translate.pending_dom_toggle.take() {
                cef.execute_js(aid, translate::build_toggle_dom_js(show_tr));
            }
            if self.anim.translate.pending_retranslate_page {
                self.anim.translate.pending_retranslate_page = false;
                self.anim.translate.loading = true;
                self.anim.translate.page_done = 0;
                self.anim.translate.page_total = 0;
                cef.execute_js(aid, translate::build_extract_dom_js());
            }
        }

        if let Some(pl) = pointer_lock_req {
            if pl {
                self.engage_pointer_lock();
            } else {
                self.release_pointer_lock(false);
            }
        }

        if let Some((tab_id, reason)) = offline_trigger {
            let (code_name, failed_url) = if let Some((c, u)) = reason.split_once('|') {
                (c.to_owned(), u.to_owned())
            } else {
                ("ERR_NAME_NOT_RESOLVED".to_owned(), reason)
            };
            if let Some(kind) = session::classify_load_error_code(&code_name) {
                self.anim
                    .page_errors
                    .insert(tab_id, (kind, code_name, failed_url));
                if let Some(tab) = self.state.tab_mut(tab_id) {
                    tab.protection.is_loading = false;
                }
            }
            if active_id == Some(tab_id) {
                self.clear_cef_texture();
            }
        } else {
            #[cfg(target_os = "linux")]
            if let Some(dmabuf) = dmabuf_to_upload {
                self.upload_dmabuf_frame(dmabuf);
            } else if let Some(frame) = frame_to_upload {
                self.upload_osr_frame(&frame);
                if let (Some(cef), Some(aid)) = (&self.cef_host, active_id) {
                    cef.recycle_frame(aid, frame);
                }
            }
            #[cfg(not(target_os = "linux"))]
            if let Some(frame) = frame_to_upload {
                self.upload_osr_frame(&frame);
                if let (Some(cef), Some(aid)) = (&self.cef_host, active_id) {
                    cef.recycle_frame(aid, frame);
                }
            }
        }

        let mut webstore_installs = Vec::new();
        let mut internal_navs = Vec::new();
        let mut popup_urls = Vec::new();
        if let Some(cef) = &self.cef_host {
            for (crash_tab_id, reason) in cef.take_crashes() {
                self.crashed_tabs.insert(crash_tab_id, reason);
            }
            for (page_host, w, h, rgba) in cef.take_favicon_bitmaps() {
                self.favicons
                    .store_rgba(&self.egui_ctx, &page_host, w, h, &rgba);
            }
            popup_urls = cef.take_popups();
            webstore_installs = cef.take_webstore_installs();
            internal_navs = cef.take_internal_navs();
            for p in cef.take_permissions() {
                if self.permission_prompt.is_none() {
                    self.permission_prompt = Some(PermissionPromptPopup {
                        id: p.id,
                        origin: p.origin,
                        perm_key: p.perm_key,
                        label: p.label,
                    });
                } else {
                    cef.respond_permission(p.id, false);
                }
            }
            for dismissed_id in cef.take_dismissed_permissions() {
                if self
                    .permission_prompt
                    .as_ref()
                    .is_some_and(|p| p.id == dismissed_id)
                {
                    self.permission_prompt = None;
                }
            }
            for dlg in cef.take_jsdialogs() {
                if self.js_dialog.is_none() {
                    self.js_dialog = Some(JsDialogPopup {
                        id: dlg.id,
                        origin: dlg.origin,
                        kind: dlg.kind,
                        message: dlg.message,
                        input_text: dlg.default_prompt,
                    });
                } else {
                    cef.respond_jsdialog(dlg.id, false, "");
                }
            }
            for ext_url in cef.take_external_protocols() {
                if crate::config::is_external_protocol_url(&ext_url)
                    && self.external_protocol_url.is_none()
                {
                    self.external_protocol_url = Some(ext_url);
                }
            }
            let mut dl_dirty = false;
            let mut dl_started = false;
            let mut dl_finished = false;
            for dl in cef.take_downloads() {
                if let Some(existing) = self.downloads.iter_mut().find(|d| d.id == dl.id) {
                    if existing.state == storage::DownloadState::InProgress
                        && dl.state == storage::DownloadState::Completed
                    {
                        dl_finished = true;
                    }
                    *existing = dl;
                } else {
                    if dl.state == storage::DownloadState::InProgress {
                        dl_started = true;
                    } else if dl.state == storage::DownloadState::Completed {
                        dl_finished = true;
                    }
                    self.downloads.insert(0, dl);
                }
                dl_dirty = true;
            }
            if dl_dirty {
                if dl_started {
                    self.anim.downloads_popover_open = true;
                    self.anim.downloads_unseen_done = false;
                } else if dl_finished && !self.anim.downloads_popover_open {
                    self.anim.downloads_unseen_done = true;
                }
                save_downloads(&self.downloads);
            }
            if let Some(grid) = cef.take_adaptive_grid() {
                if self.config.adaptive_gradient {
                    let is_dark = self.config.theme != config::ThemeMode::Light;
                    let mut clamped = [[0.0f32; 3]; 9];
                    for (i, rgb) in grid.into_iter().enumerate() {
                        clamped[i] = clamp_adaptive_rgb(rgb, is_dark);
                    }
                    self.adaptive_target = Some(clamped);
                }
            }
        }
        for (url, activate) in popup_urls {
            if activate {
                self.apply_actions(vec![UiAction::OpenNewTabWithUrl(url)]);
            } else {
                let ws = self.state.active_workspace_id();
                let title = display_title_from_url(&url);
                let new_id = self.state.open_tab(ws, title, url.clone(), false);
                if let (Some(cef), Some(new_id)) = (&self.cef_host, new_id) {
                    cef.ensure_tab(new_id, &url);
                }
            }
        }
        for (nav_tab_id, nav_url) in internal_navs {
            if let Some(tab) = self.state.tab_mut(nav_tab_id) {
                tab.url = nav_url;
                tab.title = "Extensions".to_owned();
                tab.protection.is_loading = false;
            }
            if let Some(cef) = &self.cef_host {
                cef.discard_tab(nav_tab_id);
            }
            if self.state.active_tab_id() == Some(nav_tab_id) {
                self.sync_url_draft();
                self.clear_cef_texture();
            }
        }
        for ext_id in webstore_installs {
            self.open_or_focus_internal("browser://extensions", "Extensions");
            self.page_state.extension_status =
                format!("Downloading & unpacking Chrome Web Store extension {ext_id}…");
            self.spawn_webstore_install(ext_id);
        }
    }

    #[cfg(not(feature = "cef"))]
    fn poll_cef_updates(&mut self) {
        let _ = std::mem::size_of::<wgpu::TextureFormat>();
    }

    fn spawn_webstore_install(&self, id_or_url: String) {
        let pending = Arc::clone(&self.pending_bg_tasks);
        let ctx = self.egui_ctx.clone();
        #[cfg(feature = "cef")]
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let res = crate::config::install_crx_from_webstore(&id_or_url);
            if let Ok(mut guard) = pending.lock() {
                guard.push(BgTaskResult::ExtensionInstalled(res));
            }
            ctx.request_repaint();
            #[cfg(feature = "cef")]
            let _ = proxy.send_event(AppEvent::CefDirty);
        });
    }

    #[cfg(feature = "cef")]
    fn spawn_smart_paste(&self, tab_id: TabId) {
        let pending = Arc::clone(&self.pending_bg_tasks);
        let ctx = self.egui_ctx.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let files: Vec<(String, String, String)> = read_clipboard_files()
                .into_iter()
                .map(|(fname, mime, bytes)| {
                    eprintln!(
                        "[shizu clipboard] detected={mime} bytes={} filename={fname}",
                        bytes.len()
                    );
                    (fname, mime, encode_base64(&bytes))
                })
                .collect();
            if let Ok(mut guard) = pending.lock() {
                guard.push(BgTaskResult::ClipboardPaste { tab_id, files });
            }
            ctx.request_repaint();
            let _ = proxy.send_event(AppEvent::CefDirty);
        });
    }

    fn drain_bg_tasks(&mut self) {
        let items: Vec<BgTaskResult> = {
            let mut guard = self
                .pending_bg_tasks
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut *guard)
        };
        for item in items {
            match item {
                BgTaskResult::ExtensionInstalled(Ok((path, info))) => {
                    if !self.config.unpacked_extensions.contains(&path) {
                        self.config.unpacked_extensions.push(path.clone());
                        save_settings(&self.config);
                    }
                    self.page_state.extension_status = format!(
                        "Installed '{}' v{} (MV{}). Restart Shizu to activate in CEF.",
                        info.name, info.version, info.manifest_version
                    );
                }
                BgTaskResult::ExtensionInstalled(Err(err)) => {
                    self.page_state.extension_status = format!("Error: {err}");
                }
                BgTaskResult::ExtensionFolderPicked(Some(path)) => {
                    if std::path::Path::new(&path).join("manifest.json").is_file() {
                        let info = crate::config::read_extension_manifest(&path);
                        if info.valid && info.manifest_version < 3 {
                            self.page_state.extension_status = format!(
                                "Warning: '{}' uses Manifest V{} (MV2). CEF 158 / Chrome 151+ only supports MV3.",
                                info.name, info.manifest_version
                            );
                        } else {
                            self.page_state.extension_status =
                                format!("Loaded: {path} (restart Shizu to activate in CEF)");
                        }
                        self.apply_actions(vec![UiAction::LoadUnpackedExtension(path)]);
                    } else {
                        self.page_state.extension_status =
                            "Error: Selected folder does not contain a valid manifest.json"
                                .to_owned();
                    }
                }
                BgTaskResult::ExtensionFolderPicked(None) => {}
                #[cfg(feature = "cef")]
                BgTaskResult::ClipboardPaste { tab_id, files } => {
                    if let Some(cef) = &self.cef_host {
                        if !files.is_empty() {
                            cef.paste_files_base64(tab_id, &files);
                        } else {
                            cef.edit_paste(tab_id);
                        }
                    }
                }
            }
        }
    }

    fn record_history(&mut self, title: &str, url: &str) {
        let is_private = self.is_incognito
            || self
                .state
                .active_tab_id()
                .is_some_and(|id| self.private_tabs.contains(&id));
        if !session::should_record_history_entry(is_private, url) {
            return;
        }
        if self.history.last().is_some_and(|h| h.url == url) {
            return;
        }
        self.history.push(HistoryEntry {
            title: title.to_owned(),
            url: url.to_owned(),
            timestamp_unix: now_unix_secs(),
        });
        save_history(&self.history);
    }

    /// Runs the LRU discard scheduler automatically when live tabs exceed `lru_max_live_tabs`.
    fn enforce_lru_discard_limit(&mut self) {
        let evicted = self.state.run_discard_pass(DiscardPolicy {
            max_live_tabs: self.config.lru_max_live_tabs.max(1),
            max_discards_per_pass: None,
            protect_muted_audio: false,
        });
        #[cfg(feature = "cef")]
        if let Some(cef) = &self.cef_host {
            for tab_id in evicted {
                cef.discard_tab(tab_id);
            }
        }
        #[cfg(not(feature = "cef"))]
        let _ = evicted;
    }

    fn open_or_focus_internal(&mut self, url: &str, title: &str) {
        let active_ws = self.state.active_workspace_id();
        let existing = self
            .state
            .active_workspace()
            .tab_ids
            .iter()
            .copied()
            .find(|&id| self.state.tab(id).is_some_and(|t| t.url == url));

        if let Some(id) = existing {
            self.apply_actions(vec![UiAction::ActivateTab(id)]);
        } else {
            self.state.open_tab(active_ws, title, url, true);
            self.sync_url_draft();
            self.activate_cef_for_current_tab();
        }
    }

    fn apply_actions(&mut self, actions: Vec<UiAction>) -> bool {
        let mut changed = false;

        for action in actions {
            changed = true;
            match action {
                UiAction::Back => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.go_back(tab_id);
                    }
                }
                UiAction::Forward => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.go_forward(tab_id);
                    }
                }
                UiAction::Reload => {
                    if let Some(tab_id) = self.state.active_tab_id() {
                        self.anim.page_errors.remove(&tab_id);
                        self.state.activate_tab(tab_id);
                        #[cfg(feature = "cef")]
                        if let Some(cef) = &self.cef_host {
                            cef.reload(tab_id);
                        }
                    }
                }
                UiAction::ToggleLayoutLock => {
                    self.config.layout_locked = !self.config.layout_locked;
                    save_settings(&self.config);
                }
                UiAction::ToggleSidebar => {
                    self.config.sidebar_collapsed = !self.config.sidebar_collapsed;
                    save_settings(&self.config);
                }
                UiAction::SetSidebarWidth(w) => {
                    let clamped = w.clamp(108, 420);
                    let resizing = self.egui_ctx.data(|d| {
                        d.get_temp::<bool>(Id::unique("sidebar_drag_resizing"))
                            .unwrap_or(false)
                    });
                    if self.config.sidebar_width_px != clamped {
                        self.config.sidebar_width_px = clamped;
                    }
                    // Avoid synchronous SSD writes on every pixel during drag resize.
                    if !resizing {
                        save_settings(&self.config);
                    }
                }
                UiAction::NavigateUrl(raw_input) => {
                    let trimmed = raw_input.trim();
                    if !trimmed.is_empty() {
                        let normalized =
                            normalize_or_search_url(trimmed, self.config.search_engine);
                        let is_internal = parse_internal_url(&normalized).is_some();
                        let title = if is_internal {
                            internal_title(&normalized)
                        } else {
                            display_title_from_url(&normalized)
                        };
                        let target_id = if let Some(tab_id) = self.state.active_tab_id() {
                            self.favicon_urls.remove(&tab_id);
                            if let Some(tab) = self.state.tab_mut(tab_id) {
                                tab.url = normalized.clone();
                                tab.title = title.clone();
                                tab.lifecycle = TabLifecycle::Live;
                                tab.blocked_count = 0;
                            }
                            Some(tab_id)
                        } else {
                            let ws = self.state.active_workspace_id();
                            self.state
                                .open_tab(ws, title.clone(), normalized.clone(), true)
                        };

                        if !is_internal {
                            self.record_history(&title, &normalized);
                        } else {
                            self.invaders.offline_reason = None;
                        }
                        self.sync_url_draft();

                        if is_internal {
                            self.activate_cef_for_current_tab();
                        } else {
                            self.focus_webview();
                            #[cfg(feature = "cef")]
                            if let (Some(cef), Some(tab_id)) = (&self.cef_host, target_id) {
                                cef.set_active_tab(Some(tab_id));
                                cef.navigate(tab_id, &normalized);
                            }
                            #[cfg(not(feature = "cef"))]
                            let _ = target_id;
                        }
                    }
                }
                UiAction::ActivateEssential(slot_idx) => {
                    self.state.activate_essential(slot_idx);
                    self.sync_url_draft();
                    self.activate_cef_for_current_tab();
                }
                UiAction::SwitchWorkspace(ws_id) => {
                    self.state.switch_workspace(ws_id);
                    self.sync_url_draft();
                    self.activate_cef_for_current_tab();
                }
                UiAction::CreateWorkspace(name) => {
                    let trimmed = name.trim();
                    let label = if trimmed.is_empty() {
                        format!("Workspace {}", self.state.workspaces().count() + 1)
                    } else {
                        trimmed.to_owned()
                    };
                    let ws_id = self.state.create_workspace(label);
                    self.state.switch_workspace(ws_id);
                    self.state
                        .open_tab(ws_id, default_new_tab_title(self.is_incognito), "", true);
                    self.sync_url_draft();
                    self.activate_cef_for_current_tab();
                    changed = true;
                }
                UiAction::CloseWorkspace(ws_id) => {
                    if self.state.close_workspace(ws_id) {
                        self.sync_url_draft();
                        self.activate_cef_for_current_tab();
                        changed = true;
                    }
                }
                UiAction::ToggleWorkspaceDiscardExempt(ws_id) => {
                    let current = self
                        .state
                        .workspace(ws_id)
                        .is_some_and(|w| w.exempt_from_discard);
                    if self.state.set_workspace_discard_exempt(ws_id, !current) {
                        changed = true;
                    }
                }
                UiAction::ExportSession => {
                    if let Some(path) =
                        platform::pick_save_file("Export Shizu Session", "shizu-session.json")
                    {
                        let snap = snapshot_from_state(&self.state, self.config.restore_session);
                        let _ = storage::export_session_to_path(std::path::Path::new(&path), &snap);
                    }
                }
                UiAction::ImportSession => {
                    if let Some(path) = platform::pick_open_files(
                        "Import Shizu Session",
                        "",
                        false,
                        Some("JSON"),
                        Some("*.json"),
                    )
                    .into_iter()
                    .next()
                    {
                        if let Ok(snap) =
                            storage::import_session_from_path(std::path::Path::new(&path))
                        {
                            self.state = restore_state_from_snapshot(snap);
                            self.sync_url_draft();
                            self.activate_cef_for_current_tab();
                            changed = true;
                        }
                    }
                }
                UiAction::NewTab => {
                    let ws = self.state.active_workspace_id();
                    self.state
                        .open_tab(ws, default_new_tab_title(self.is_incognito), "", true);
                    self.enforce_lru_discard_limit();
                    self.sync_url_draft();
                    self.activate_cef_for_current_tab();
                    self.focus_url_bar();
                }
                UiAction::NewWindow => {
                    spawn_shizu_window(false);
                }
                UiAction::NewIncognitoWindow => {
                    spawn_shizu_window(true);
                }
                UiAction::ActivateTab(tab_id) => {
                    if self.pointer_locked {
                        self.release_pointer_lock(true);
                    }
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.close_extension_popup_if_unfocused();
                    }
                    self.state.activate_tab(tab_id);
                    self.sync_url_draft();
                    self.activate_cef_for_current_tab();
                }
                UiAction::CloseTab(tab_id) => {
                    if self.anim.split_secondary_tab == Some(tab_id)
                        || (self.anim.split_secondary_tab.is_some()
                            && self.state.active_tab_id() == Some(tab_id))
                    {
                        self.exit_split_view_and_restore_full_width();
                    }
                    let closing_host = self.state.tab(tab_id).and_then(|t| extract_host(&t.url));
                    if let Some(tab) = self.state.tab(tab_id) {
                        if !tab.url.is_empty() {
                            self.recently_closed.push((
                                tab.workspace_id,
                                tab.title.clone(),
                                tab.url.clone(),
                            ));
                        }
                    }
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.discard_tab(tab_id);
                    }
                    self.private_tabs.remove(&tab_id);
                    self.crashed_tabs.remove(&tab_id);
                    self.state.close_tab(tab_id);
                    if let Some(host) = closing_host {
                        let forget = self.config.shields_for_host(&host).forget_on_close;
                        if should_forget_host_on_close(&self.state, &host, forget) {
                            #[cfg(feature = "cef")]
                            if let Some(cef) = &self.cef_host {
                                cef.clear_site_cookies(&host);
                            }
                        }
                    }
                    if self.state.tabs().next().is_none() {
                        self.should_exit = true;
                        return true;
                    }
                    self.sync_url_draft();
                    self.activate_cef_for_current_tab();
                }
                UiAction::UpdateSiteShields {
                    host,
                    shields,
                    reload,
                } => {
                    let allowlist = !shields.enabled
                        || shields.trackers_mode == config::TrackerBlockMode::Allow;
                    self.adblock.set_allowlisted(&host, allowlist);
                    self.config.set_shields_for_host(&host, shields);
                    save_settings(&self.config);
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.update_settings_snapshot(&self.config);
                        if reload {
                            if let Some(tab_id) = self.state.active_tab_id() {
                                cef.reload_ignore_cache(tab_id);
                            }
                        }
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = reload;
                }
                UiAction::ToggleShieldsAdvanced => {
                    self.config.shields_advanced_expanded = !self.config.shields_advanced_expanded;
                    save_settings(&self.config);
                }
                UiAction::ToggleSiteBlocking => {
                    let host = self
                        .state
                        .active_tab_id()
                        .and_then(|id| self.state.tab(id))
                        .and_then(|t| extract_host(&t.url));
                    if let Some(host) = host {
                        if !self.adblock.is_enabled() {
                            self.adblock.set_enabled(true);
                            self.adblock.set_allowlisted(&host, false);
                        } else {
                            self.adblock.toggle_allowlist(&host);
                        }
                    } else {
                        let next = !self.adblock.is_enabled();
                        self.adblock.set_enabled(next);
                        self.config.adblock_enabled = next;
                    }
                }
                UiAction::ToggleAdblockDefault => {
                    let next = !self.adblock.is_enabled();
                    self.adblock.set_enabled(next);
                    self.config.adblock_enabled = next;
                    save_settings(&self.config);
                }
                UiAction::ToggleCosmeticFiltering => {
                    self.config.cosmetic_filtering = !self.config.cosmetic_filtering;
                    save_settings(&self.config);
                }
                UiAction::UpdateFilterListsNow => {
                    self.adblock.refresh_lists_async();
                }
                UiAction::ToggleBookmarksBar => {
                    self.config.show_bookmarks_bar = !self.config.show_bookmarks_bar;
                    self.config.bookmarks_bar_mode = if self.config.show_bookmarks_bar {
                        config::BookmarksBarMode::Always
                    } else {
                        config::BookmarksBarMode::Never
                    };
                    save_settings(&self.config);
                }
                UiAction::ToggleBookmarksPanel => {
                    let id = Id::unique("bookmarks_side_panel_open");
                    let cur = self
                        .egui_ctx
                        .data(|d| d.get_temp::<bool>(id).unwrap_or(false));
                    self.egui_ctx.data_mut(|d| d.insert_temp(id, !cur));
                }
                UiAction::ToggleAutoUpdate => {
                    self.config.auto_update = !self.config.auto_update;
                    save_settings(&self.config);
                }
                UiAction::SetBookmarksBarMode(mode) => {
                    self.config.bookmarks_bar_mode = mode;
                    self.config.show_bookmarks_bar = mode == config::BookmarksBarMode::Always;
                    save_settings(&self.config);
                }
                UiAction::ToggleHomeButton => {
                    self.config.show_home_button = !self.config.show_home_button;
                    save_settings(&self.config);
                }
                UiAction::ToggleShowSidebarButton => {
                    self.config.show_sidebar_button = !self.config.show_sidebar_button;
                    save_settings(&self.config);
                }
                UiAction::GoHome => {
                    let target = self.config.startup_url.trim().to_owned();
                    if target.is_empty() {
                        if let Some(tab_id) = self.state.active_tab_id() {
                            self.favicon_urls.remove(&tab_id);
                            if let Some(tab) = self.state.tab_mut(tab_id) {
                                tab.url.clear();
                                tab.title = default_new_tab_title(self.is_incognito).to_owned();
                                tab.lifecycle = TabLifecycle::Live;
                                tab.blocked_count = 0;
                            }
                            self.sync_url_draft();
                            self.activate_cef_for_current_tab();
                        }
                    } else {
                        self.apply_actions(vec![UiAction::NavigateUrl(target)]);
                    }
                }
                UiAction::ToggleAutocompleteEnabled => {
                    self.config.autocomplete_enabled = !self.config.autocomplete_enabled;
                    save_settings(&self.config);
                }
                UiAction::ToggleAutocompleteHistory => {
                    self.config.autocomplete_history = !self.config.autocomplete_history;
                    save_settings(&self.config);
                }
                UiAction::ToggleAutocompleteBookmarks => {
                    self.config.autocomplete_bookmarks = !self.config.autocomplete_bookmarks;
                    save_settings(&self.config);
                }
                UiAction::ToggleAutocompleteOpenTabs => {
                    self.config.autocomplete_open_tabs = !self.config.autocomplete_open_tabs;
                    save_settings(&self.config);
                }
                UiAction::ToggleAlwaysShowFullUrls => {
                    self.config.always_show_full_urls = !self.config.always_show_full_urls;
                    save_settings(&self.config);
                }
                UiAction::ToggleWideAddressBar => {
                    self.config.wide_address_bar = !self.config.wide_address_bar;
                    save_settings(&self.config);
                }
                UiAction::SetPreferredLanguage(lang) => {
                    self.config.preferred_language = lang;
                    save_settings(&self.config);
                }
                UiAction::SetOzonePlatform(platform) => {
                    self.config.ozone_platform = platform;
                    save_settings(&self.config);
                }
                UiAction::ToggleBackgroundThrottling => {
                    self.config.background_throttling = !self.config.background_throttling;
                    save_settings(&self.config);
                }
                UiAction::LoadUnpackedExtension(path) => {
                    if !self.config.unpacked_extensions.contains(&path) {
                        self.config.unpacked_extensions.push(path.clone());
                        save_settings(&self.config);
                    }
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.load_unpacked_extension(&path);
                    }
                }
                UiAction::InstallWebstoreExtension(id_or_url) => {
                    self.spawn_webstore_install(id_or_url);
                }
                UiAction::PickExtensionFolder => {
                    let pending = Arc::clone(&self.pending_bg_tasks);
                    let ctx = self.egui_ctx.clone();
                    #[cfg(feature = "cef")]
                    let proxy = self.proxy.clone();
                    std::thread::spawn(move || {
                        let picked = crate::config::pick_extension_folder_native();
                        if let Ok(mut guard) = pending.lock() {
                            guard.push(BgTaskResult::ExtensionFolderPicked(picked));
                        }
                        ctx.request_repaint();
                        #[cfg(feature = "cef")]
                        let _ = proxy.send_event(AppEvent::CefDirty);
                    });
                }
                UiAction::RemoveUnpackedExtension(path) => {
                    self.config.unpacked_extensions.retain(|p| p != &path);
                    self.config.pinned_extensions.retain(|p| p != &path);
                    self.config.disabled_extensions.retain(|p| p != &path);
                    save_settings(&self.config);
                }
                UiAction::TogglePinExtension(path) => {
                    if self.config.pinned_extensions.contains(&path) {
                        self.config.pinned_extensions.retain(|p| p != &path);
                    } else {
                        self.config.pinned_extensions.push(path);
                    }
                    save_settings(&self.config);
                }
                UiAction::ToggleEnableExtension(path) => {
                    if self.config.disabled_extensions.contains(&path) {
                        self.config.disabled_extensions.retain(|p| p != &path);
                    } else {
                        self.config.disabled_extensions.push(path);
                    }
                    save_settings(&self.config);
                }
                UiAction::TriggerExtensionAction(path) => {
                    let info = crate::config::read_extension_manifest(&path);
                    if let Some(opt_url) = info.options_url() {
                        self.apply_actions(vec![UiAction::OpenNewTabWithUrl(opt_url)]);
                    } else {
                        self.open_or_focus_internal("browser://extensions", "Extensions");
                    }
                }
                UiAction::OpenExtensionPopup {
                    popup_url,
                    anchor_pos,
                } => {
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        let (win_x, win_y, mon_x, mon_y, mon_w, mon_h, scale) =
                            if let Some(w) = &self.window {
                                let wp = w
                                    .outer_position()
                                    .or_else(|_| w.inner_position())
                                    .map(|p| (p.x, p.y))
                                    .unwrap_or((0, 0));
                                let (mx, my, mw, mh) = w
                                    .current_monitor()
                                    .map(|m| {
                                        let mp = m.position();
                                        let ms = m.size();
                                        (mp.x, mp.y, ms.width as i32, ms.height as i32)
                                    })
                                    .unwrap_or((wp.0, wp.1, 1920, 1080));
                                (wp.0, wp.1, mx, my, mw, mh, w.scale_factor() as f32)
                            } else {
                                (0, 0, 0, 0, 1920, 1080, 1.0)
                            };
                        let (px, py, pw, ph) = compute_extension_popup_bounds(
                            anchor_pos,
                            (win_x, win_y),
                            (mon_x, mon_y),
                            (mon_w, mon_h),
                            (360, 400),
                            scale,
                        );
                        cef.open_extension_popup(&popup_url, px, py, pw, ph);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = (popup_url, anchor_pos);
                }
                UiAction::SetMemorySaverMode(mode) => {
                    self.config.memory_saver_mode = mode;
                    self.config.auto_discard_minutes = mode.discard_minutes();
                    self.config.lru_max_live_tabs = mode.max_live_tabs();
                    save_settings(&self.config);
                }
                UiAction::TogglePreloadPages => {
                    self.config.preload_pages = !self.config.preload_pages;
                    save_settings(&self.config);
                }
                UiAction::SetCpuPerfTierOverride(tier) => {
                    self.config.cpu_perf_tier_override = tier;
                    save_settings(&self.config);
                }
                UiAction::ToggleTabLayout => {
                    self.config.tab_layout = match self.config.tab_layout {
                        TabLayout::VerticalSidebar => TabLayout::TopbarWithVerticalTabs,
                        TabLayout::TopbarWithVerticalTabs => TabLayout::HorizontalTopBar,
                        TabLayout::HorizontalTopBar => TabLayout::VerticalSidebar,
                    };
                    save_settings(&self.config);
                }
                UiAction::SetTabLayout(layout) => {
                    self.config.tab_layout = layout;
                    save_settings(&self.config);
                }
                UiAction::SetWindowControlsPosition(pos) => {
                    self.config.window_controls_position = pos;
                    save_settings(&self.config);
                }
                UiAction::SetWindowControlsStyle(style) => {
                    self.config.window_controls_style = style;
                    save_settings(&self.config);
                }
                UiAction::ToggleBookmarkCurrent => {
                    if let Some(tab) = self.state.active_tab_id().and_then(|id| self.state.tab(id))
                    {
                        if !tab.url.is_empty() {
                            let url = tab.url.clone();
                            if self.bookmarks.iter().any(|b| b.url == url) {
                                self.bookmarks.retain(|b| b.url != url);
                            } else {
                                let clean_title =
                                    crate::storage::sanitize_bookmark_title(&tab.title);
                                self.bookmarks.push(Bookmark {
                                    title: clean_title,
                                    url,
                                    pinned_to_bar: true,
                                    icon_only: false,
                                    folder: None,
                                });
                            }
                            save_bookmarks(&self.bookmarks);
                        }
                    }
                }
                UiAction::ToggleBookmarkPinned(url) => {
                    if let Some(b) = self.bookmarks.iter_mut().find(|b| b.url == url) {
                        b.pinned_to_bar = !b.pinned_to_bar;
                        save_bookmarks(&self.bookmarks);
                    }
                }
                UiAction::ToggleBookmarkIconOnly(url) => {
                    if let Some(b) = self.bookmarks.iter_mut().find(|b| b.url == url) {
                        b.icon_only = !b.icon_only;
                        save_bookmarks(&self.bookmarks);
                    }
                }
                UiAction::SetTheme(mode) => {
                    self.config.theme = mode;
                    apply_theme(&self.egui_ctx, self.config.theme, self.config.accent);
                    save_settings(&self.config);
                }
                UiAction::SetAccent(preset) => {
                    self.config.accent = preset;
                    apply_theme(&self.egui_ctx, self.config.theme, self.config.accent);
                    save_settings(&self.config);
                }
                UiAction::SetCustomAccentHex(hex) => {
                    self.config.custom_accent_hex = hex;
                    self.config.accent = crate::config::AccentPreset::Custom;
                    apply_theme(&self.egui_ctx, self.config.theme, self.config.accent);
                    save_settings(&self.config);
                }
                UiAction::SetRoundingScale(r) => {
                    let clamped = r.clamp(0, 16);
                    if self.config.rounding_scale_px != clamped {
                        self.config.rounding_scale_px = clamped;
                        self.settings_dirty_since = Some(Instant::now());
                    }
                }
                UiAction::SetChromeOpacity(pct) => {
                    let clamped = pct.clamp(50, 100);
                    if self.config.chrome_opacity_pct != clamped {
                        self.config.chrome_opacity_pct = clamped;
                        self.settings_dirty_since = Some(Instant::now());
                    }
                }
                UiAction::SetUiFontFamily(fam) => {
                    self.config.ui_font_family = fam;
                    let _ =
                        theme::load_fonts_for_family(&self.egui_ctx, self.config.ui_font_family);
                    theme::apply_ui_font_scale(
                        &self.egui_ctx,
                        self.config.ui_font_family,
                        self.config.ui_font_size_px,
                    );
                    save_settings(&self.config);
                }
                UiAction::SetUiFontSize(sz) => {
                    let clamped = sz.clamp(11, 16);
                    if self.config.ui_font_size_px != clamped {
                        self.config.ui_font_size_px = clamped;
                        theme::apply_ui_font_scale(
                            &self.egui_ctx,
                            self.config.ui_font_family,
                            self.config.ui_font_size_px,
                        );
                        self.settings_dirty_since = Some(Instant::now());
                    }
                }
                UiAction::SetUiScale(scale) => {
                    let clamped = config::clamp_ui_scale(scale);
                    if (self.config.ui_scale - clamped).abs() > 0.001 {
                        self.config.ui_scale = clamped;
                        self.egui_ctx.set_zoom_factor(clamped);
                        self.settings_dirty_since = Some(Instant::now());
                    }
                }
                UiAction::ToggleParallelDownloads => {
                    self.config.parallel_downloads = !self.config.parallel_downloads;
                    save_settings(&self.config);
                }
                UiAction::SetProxyMode(mode) => {
                    self.config.proxy_mode = mode;
                    save_settings(&self.config);
                }
                UiAction::SetProxyAddress(addr) => {
                    self.config.proxy_address = addr;
                    self.settings_dirty_since = Some(Instant::now());
                }
                UiAction::SetUiDensity(d) => {
                    self.config.ui_density = d;
                    self.config.compact_mode = d == crate::config::UiDensity::Tight;
                    save_settings(&self.config);
                }
                UiAction::ResetAppearanceDefaults => {
                    self.config.reset_appearance_defaults();
                    apply_theme(&self.egui_ctx, self.config.theme, self.config.accent);
                    let _ =
                        theme::load_fonts_for_family(&self.egui_ctx, self.config.ui_font_family);
                    theme::apply_ui_font_scale(
                        &self.egui_ctx,
                        self.config.ui_font_family,
                        self.config.ui_font_size_px,
                    );
                    save_settings(&self.config);
                }
                UiAction::SetGradientTheme(gradient) => {
                    self.config.gradient_theme = gradient;
                    self.config.custom_gradient.enabled = false;
                    save_settings(&self.config);
                }
                UiAction::ToggleAdaptiveGradient => {
                    self.config.adaptive_gradient = !self.config.adaptive_gradient;
                    if self.config.adaptive_gradient {
                        self.config.custom_gradient.enabled = false;
                    }
                    save_settings(&self.config);
                }
                UiAction::UpdateCustomGradient(cg) => {
                    self.config.custom_gradient = cg;
                    save_settings(&self.config);
                }
                UiAction::LoadFirefoxTheme(raw_path) => {
                    let resolved = if std::path::Path::new(&raw_path).is_file() {
                        raw_path
                    } else if std::path::Path::new(&format!("../{raw_path}")).is_file() {
                        format!("../{raw_path}")
                    } else {
                        raw_path
                    };
                    if apply_fx_theme_to_ctx(&self.egui_ctx, &resolved) {
                        self.config.custom_theme_path = resolved;
                        save_settings(&self.config);
                    }
                }
                UiAction::ClearFirefoxTheme => {
                    self.config.custom_theme_path.clear();
                    self.egui_ctx.data_mut(|d| {
                        d.remove::<Arc<fx_theme::FxTheme>>(Id::unique("active_fx_theme"));
                    });
                    save_settings(&self.config);
                }
                UiAction::SetDefaultZoom(pct) => {
                    let clamped = pct.clamp(50, 200);
                    if self.config.default_zoom_percent != clamped {
                        self.config.default_zoom_percent = clamped;
                        self.zoom_percent = clamped;
                        self.settings_dirty_since = Some(Instant::now());
                    }
                }
                UiAction::ToggleCompactMode => {
                    self.config.compact_mode = !self.config.compact_mode;
                    save_settings(&self.config);
                }
                UiAction::ToggleWindowBlur => {
                    self.config.window_blur = !self.config.window_blur;
                    save_settings(&self.config);
                }
                UiAction::SetStartupBehavior(behavior) => {
                    self.config.startup_behavior = behavior;
                    self.config.restore_session = behavior == StartupBehavior::RestoreSession;
                    save_settings(&self.config);
                    changed = true;
                }
                UiAction::SetStartupUrl(url) => {
                    self.config.startup_url = url;
                    save_settings(&self.config);
                }
                UiAction::SetSearchEngine(eng) => {
                    self.config.search_engine = eng;
                    save_settings(&self.config);
                }
                UiAction::SetCustomSearchUrl(tmpl) => {
                    self.config.custom_search_url = tmpl;
                    save_settings(&self.config);
                }
                UiAction::ToggleSearchSuggestions => {
                    self.config.search_suggestions = !self.config.search_suggestions;
                    save_settings(&self.config);
                }
                UiAction::SetLruLimit(limit) => {
                    self.config.lru_max_live_tabs = limit;
                    save_settings(&self.config);
                }
                UiAction::ToggleMemorySaver => {
                    self.config.memory_saver_enabled = !self.config.memory_saver_enabled;
                    save_settings(&self.config);
                }
                UiAction::SetAutoDiscardMinutes(mins) => {
                    self.config.auto_discard_minutes = mins;
                    save_settings(&self.config);
                }
                UiAction::ToggleDoNotTrack => {
                    self.config.do_not_track = !self.config.do_not_track;
                    save_settings(&self.config);
                }
                UiAction::ToggleHttpsFirst => {
                    self.config.https_first = !self.config.https_first;
                    save_settings(&self.config);
                }
                UiAction::ToggleStrictSiteIsolation => {
                    self.config.strict_site_isolation = !self.config.strict_site_isolation;
                    save_settings(&self.config);
                }
                UiAction::SetDownloadDir(dir) => {
                    self.config.custom_download_dir = dir;
                    save_settings(&self.config);
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.update_settings_snapshot(&self.config);
                    }
                }
                UiAction::ToggleHardwareAccel => {
                    self.config.hardware_accel = !self.config.hardware_accel;
                    save_settings(&self.config);
                }
                UiAction::ToggleExperimentalWebgpu => {
                    self.config.experimental_webgpu = !self.config.experimental_webgpu;
                    save_settings(&self.config);
                }
                UiAction::ResetAllSettings => {
                    self.config = UiConfig::default();
                    self.zoom_percent = self.config.default_zoom_percent;
                    apply_theme(&self.egui_ctx, self.config.theme, self.config.accent);
                    save_settings(&self.config);
                }
                UiAction::EditEssential { index, title, url } => {
                    if !url.is_empty() {
                        let norm = normalize_or_search_url(&url, self.config.search_engine);
                        let t = if title.is_empty() {
                            display_title_from_url(&norm)
                        } else {
                            title
                        };
                        self.state.set_essential(index, t, norm, None);
                        changed = true;
                    }
                }
                UiAction::RemoveEssential(index) => {
                    self.state.set_essential(index, "", "", None);
                    changed = true;
                }
                UiAction::ClearSiteCookiesAndReload(_host) => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.reload_ignore_cache(tab_id);
                    }
                }
                UiAction::ClearBrowsingDataSelective {
                    history,
                    bookmarks,
                    downloads,
                    favicons,
                    cef_cache: _,
                    time_range,
                } => {
                    let cutoff = time_range.cutoff_unix_secs(storage::now_unix_secs());
                    if history {
                        if cutoff == 0 {
                            self.history.clear();
                        } else {
                            self.history.retain(|h| h.timestamp_unix < cutoff);
                        }
                        save_history(&self.history);
                    }
                    if bookmarks {
                        self.bookmarks.clear();
                        save_bookmarks(&self.bookmarks);
                    }
                    if downloads {
                        if cutoff == 0 {
                            self.downloads.clear();
                        } else {
                            self.downloads.retain(|d| d.timestamp_unix < cutoff);
                        }
                        save_downloads(&self.downloads);
                    }
                    if favicons {
                        self.favicons.clear_cache();
                    }
                }
                UiAction::DiscardIdleNow => {
                    let evicted = self.state.run_discard_pass(DiscardPolicy {
                        max_live_tabs: self.config.lru_max_live_tabs.min(3),
                        max_discards_per_pass: None,
                        protect_muted_audio: false,
                    });
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        for tab_id in evicted {
                            cef.discard_tab(tab_id);
                        }
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = evicted;
                }
                UiAction::DiscardTab(tab_id) => {
                    if let Some(tab) = self.state.tab_mut(tab_id) {
                        tab.lifecycle = TabLifecycle::Discarded;
                    }
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.discard_tab(tab_id);
                    }
                }
                UiAction::ToggleTabProtect(tab_id) => {
                    if let Some(tab) = self.state.tab_mut(tab_id) {
                        tab.protection.is_user_protected = !tab.protection.is_user_protected;
                    }
                }
                UiAction::ReorderTab {
                    tab_id,
                    target_index,
                } => {
                    if self.state.reorder_tab(tab_id, target_index) {
                        changed = true;
                    }
                }
                UiAction::PinEssential(tab_id) => {
                    if self.state.pin_tab_to_essentials(tab_id).is_some() {
                        changed = true;
                    }
                }
                UiAction::UnpinEssential(tab_id) => {
                    if self.state.unpin_essential_by_tab(tab_id) {
                        changed = true;
                    }
                }
                UiAction::DuplicateTab(tab_id) => {
                    if self.state.duplicate_tab(tab_id).is_some() {
                        self.sync_url_draft();
                        self.activate_cef_for_current_tab();
                        changed = true;
                    }
                }
                UiAction::ToggleMediaPlayPause(tab_id) => {
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        let js = "(function(){var els=document.querySelectorAll('video,audio');var any=false;for(var i=0;i<els.length;i++){if(!els[i].paused&&!els[i].ended){els[i].pause();any=true;}}if(!any&&els.length>0){els[0].play().catch(function(){});}})();";
                        cef.execute_js(tab_id, js);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = tab_id;
                }
                UiAction::ToggleMuteTab(tab_id) => {
                    if let Some(tab) = self.state.tab_mut(tab_id) {
                        let next_muted = !tab.protection.is_muted;
                        tab.protection.is_muted = next_muted;
                        #[cfg(feature = "cef")]
                        if let Some(cef) = &self.cef_host {
                            cef.set_audio_muted(tab_id, next_muted);
                        }
                    }
                }
                UiAction::AddBookmark { title, url } => {
                    if !self.bookmarks.iter().any(|b| b.url == url) {
                        let clean_title = crate::storage::sanitize_bookmark_title(&title);
                        self.bookmarks.push(Bookmark {
                            title: clean_title,
                            url,
                            pinned_to_bar: true,
                            icon_only: false,
                            folder: None,
                        });
                        save_bookmarks(&self.bookmarks);
                    }
                }
                UiAction::AddBookmarkToFolder { title, url, folder } => {
                    let (final_title, final_url) = if url.is_empty() {
                        match self.state.active_tab_id().and_then(|id| self.state.tab(id)) {
                            Some(t) if !t.url.is_empty() => (t.title.clone(), t.url.clone()),
                            _ => return changed,
                        }
                    } else {
                        (title, url)
                    };
                    let norm_folder = folder.as_deref().and_then(storage::normalize_folder_path);
                    if let Some(existing) = self.bookmarks.iter_mut().find(|b| b.url == final_url) {
                        existing.folder = norm_folder.clone();
                        existing.pinned_to_bar = true;
                    } else {
                        let clean_title = crate::storage::sanitize_bookmark_title(&final_title);
                        self.bookmarks.push(Bookmark {
                            title: clean_title,
                            url: final_url,
                            pinned_to_bar: true,
                            icon_only: false,
                            folder: norm_folder.clone(),
                        });
                    }
                    if let Some(f) = norm_folder {
                        self.anim.empty_bookmark_folders.retain(|ef| ef != &f);
                    }
                    save_bookmarks(&self.bookmarks);
                }
                UiAction::CreateBookmarkFolder { path } => {
                    if let Some(norm) = storage::normalize_folder_path(&path) {
                        if !self.anim.empty_bookmark_folders.contains(&norm) {
                            self.anim.empty_bookmark_folders.push(norm);
                        }
                    }
                }
                UiAction::RenameBookmarkFolder { old_path, new_name } => {
                    let clean_leaf = new_name.trim().replace('/', " ");
                    if !clean_leaf.is_empty() {
                        let new_path = match old_path.rsplit_once('/') {
                            Some((parent, _)) => format!("{parent}/{clean_leaf}"),
                            None => clean_leaf,
                        };
                        let old_prefix = format!("{old_path}/");
                        let new_prefix = format!("{new_path}/");
                        for bm in &mut self.bookmarks {
                            if let Some(f) = bm.folder.clone() {
                                if f == old_path {
                                    bm.folder = Some(new_path.clone());
                                } else if let Some(rest) = f.strip_prefix(&old_prefix) {
                                    bm.folder = Some(format!("{new_prefix}{rest}"));
                                }
                            }
                        }
                        for ef in &mut self.anim.empty_bookmark_folders {
                            if *ef == old_path {
                                *ef = new_path.clone();
                            } else if let Some(rest) = ef.strip_prefix(&old_prefix) {
                                *ef = format!("{new_prefix}{rest}");
                            }
                        }
                        if self.anim.open_bookmark_folder.as_deref() == Some(old_path.as_str()) {
                            self.anim.open_bookmark_folder = Some(new_path);
                        }
                        save_bookmarks(&self.bookmarks);
                    }
                }
                UiAction::DeleteBookmarkFolder(folder) => {
                    let prefix = format!("{folder}/");
                    self.bookmarks.retain(|b| {
                        !b.folder
                            .as_deref()
                            .is_some_and(|f| f == folder || f.starts_with(&prefix))
                    });
                    self.anim
                        .empty_bookmark_folders
                        .retain(|ef| ef != &folder && !ef.starts_with(&prefix));
                    if self
                        .anim
                        .open_bookmark_folder
                        .as_deref()
                        .is_some_and(|f| f == folder || f.starts_with(&prefix))
                    {
                        self.anim.open_bookmark_folder = None;
                    }
                    save_bookmarks(&self.bookmarks);
                }
                UiAction::ReorderBookmark { url, target_index } => {
                    storage::reorder_root_bookmark(&mut self.bookmarks, &url, target_index);
                    save_bookmarks(&self.bookmarks);
                }
                UiAction::MoveBookmarkToFolder { url, folder } => {
                    let norm = folder.as_deref().and_then(storage::normalize_folder_path);
                    if let Some(bm) = self.bookmarks.iter_mut().find(|b| b.url == url) {
                        bm.folder = norm.clone();
                        bm.pinned_to_bar = true;
                        if let Some(f) = norm {
                            self.anim.empty_bookmark_folders.retain(|ef| ef != &f);
                        }
                        save_bookmarks(&self.bookmarks);
                    }
                }
                UiAction::MoveBookmarkToRootAt { url, target_index } => {
                    storage::move_bookmark_to_root_at(&mut self.bookmarks, &url, target_index);
                    self.anim.open_bookmark_folder = None;
                    save_bookmarks(&self.bookmarks);
                }
                UiAction::OpenFolderInNewTabs(folder) => {
                    let prefix = format!("{folder}/");
                    let urls: Vec<String> = self
                        .bookmarks
                        .iter()
                        .filter(|b| {
                            b.folder
                                .as_deref()
                                .is_some_and(|f| f == folder || f.starts_with(&prefix))
                        })
                        .map(|b| b.url.clone())
                        .collect();
                    let ws = self.state.active_workspace_id();
                    for raw_url in urls {
                        let title = display_title_from_url(&raw_url);
                        let new_id = self.state.open_tab(ws, title, raw_url.clone(), false);
                        #[cfg(feature = "cef")]
                        if let (Some(cef), Some(new_id)) = (&self.cef_host, new_id) {
                            cef.ensure_tab(new_id, &raw_url);
                        }
                        #[cfg(not(feature = "cef"))]
                        let _ = new_id;
                    }
                    changed = true;
                }
                UiAction::OpenBookmarkBackground(raw_url) => {
                    let ws = self.state.active_workspace_id();
                    let title = display_title_from_url(&raw_url);
                    let new_id = self.state.open_tab(ws, title, raw_url.clone(), false);
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(new_id)) = (&self.cef_host, new_id) {
                        cef.ensure_tab(new_id, &raw_url);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = new_id;
                    changed = true;
                }
                UiAction::RemoveBookmark(url) => {
                    self.bookmarks.retain(|b| b.url != url);
                    save_bookmarks(&self.bookmarks);
                }
                UiAction::ClearHistory => {
                    self.history.clear();
                    save_history(&self.history);
                }
                UiAction::RemoveHistoryEntries(mut indices) => {
                    indices.sort_unstable();
                    indices.dedup();
                    for idx in indices.into_iter().rev() {
                        if idx < self.history.len() {
                            self.history.remove(idx);
                        }
                    }
                    save_history(&self.history);
                }
                UiAction::ClearDownloads => {
                    self.downloads.clear();
                    save_downloads(&self.downloads);
                }
                UiAction::FindQueryChanged => {
                    if self.find_bar.query.is_empty() {
                        self.find_bar.active_match = 0;
                        self.find_bar.total_matches = 0;
                        #[cfg(feature = "cef")]
                        if let (Some(cef), Some(tab_id)) =
                            (&self.cef_host, self.state.active_tab_id())
                        {
                            cef.stop_finding(tab_id);
                        }
                    } else {
                        #[cfg(feature = "cef")]
                        if let (Some(cef), Some(tab_id)) =
                            (&self.cef_host, self.state.active_tab_id())
                        {
                            cef.find(tab_id, &self.find_bar.query, true, false);
                        }
                    }
                }
                UiAction::FindNext => {
                    if !self.find_bar.query.is_empty() {
                        #[cfg(feature = "cef")]
                        if let (Some(cef), Some(tab_id)) =
                            (&self.cef_host, self.state.active_tab_id())
                        {
                            cef.find(tab_id, &self.find_bar.query, true, true);
                        }
                    }
                }
                UiAction::FindPrev => {
                    if !self.find_bar.query.is_empty() {
                        #[cfg(feature = "cef")]
                        if let (Some(cef), Some(tab_id)) =
                            (&self.cef_host, self.state.active_tab_id())
                        {
                            cef.find(tab_id, &self.find_bar.query, false, true);
                        }
                    }
                }
                UiAction::FindClose => {
                    self.find_bar.open = false;
                    self.find_bar.active_match = 0;
                    self.find_bar.total_matches = 0;
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.stop_finding(tab_id);
                    }
                    self.focus_webview();
                }
                UiAction::ContextOpenLink(url) => {
                    let ws = self.state.active_workspace_id();
                    let title = display_title_from_url(&url);
                    self.state.open_tab(ws, title, url, true);
                    self.sync_url_draft();
                    self.activate_cef_for_current_tab();
                }
                UiAction::ContextCopyText(text) => {
                    copy_text_reliable(&self.egui_ctx, &text);
                }
                UiAction::ContextCut => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.edit_cut(tab_id);
                        bridge_x11_clipboard_to_wayland();
                    }
                }
                UiAction::ContextCopySelection => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.edit_copy(tab_id);
                        bridge_x11_clipboard_to_wayland();
                    }
                }
                UiAction::ContextPaste =>
                {
                    #[cfg(feature = "cef")]
                    if let Some(tab_id) = self.state.active_tab_id() {
                        self.spawn_smart_paste(tab_id);
                    }
                }
                UiAction::ContextSelectAll => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.edit_select_all(tab_id);
                    }
                }
                UiAction::ContextBookmarkPage => {
                    if let Some(tab) = self.state.active_tab_id().and_then(|id| self.state.tab(id))
                    {
                        if !tab.url.is_empty() && !self.bookmarks.iter().any(|b| b.url == tab.url) {
                            let clean_title = crate::storage::sanitize_bookmark_title(&tab.title);
                            self.bookmarks.push(Bookmark {
                                title: clean_title,
                                url: tab.url.clone(),
                                pinned_to_bar: true,
                                icon_only: false,
                                folder: None,
                            });
                            save_bookmarks(&self.bookmarks);
                        }
                    }
                }
                UiAction::ReopenClosedTab => {
                    if reopen_closed_tab_or_session(
                        &mut self.state,
                        &mut self.recently_closed,
                        &mut self.last_closed_session,
                    ) {
                        self.sync_url_draft();
                        self.activate_cef_for_current_tab();
                        changed = true;
                    }
                }
                UiAction::OpenInternal { url, title } => {
                    self.open_or_focus_internal(url, title);
                    changed = true;
                }
                UiAction::OpenFind => {
                    self.find_bar.open = true;
                    self.find_bar.focus_requested = true;
                    self.webview_focused = false;
                }
                UiAction::ZoomIn => {
                    self.zoom_percent = (self.zoom_percent + 10).min(300);
                    self.anim.last_zoom_change = Some(Instant::now());
                    if let Some(host) = self
                        .state
                        .active_tab_id()
                        .and_then(|id| self.state.tab(id))
                        .and_then(|t| extract_host(&t.url))
                    {
                        self.config.set_zoom_for_host(&host, self.zoom_percent);
                        save_settings(&self.config);
                    }
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.set_zoom_level(
                            tab_id,
                            UiConfig::percent_to_cef_zoom(self.zoom_percent),
                        );
                    }
                }
                UiAction::ZoomOut => {
                    self.zoom_percent = (self.zoom_percent - 10).max(25);
                    self.anim.last_zoom_change = Some(Instant::now());
                    if let Some(host) = self
                        .state
                        .active_tab_id()
                        .and_then(|id| self.state.tab(id))
                        .and_then(|t| extract_host(&t.url))
                    {
                        self.config.set_zoom_for_host(&host, self.zoom_percent);
                        save_settings(&self.config);
                    }
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.set_zoom_level(
                            tab_id,
                            UiConfig::percent_to_cef_zoom(self.zoom_percent),
                        );
                    }
                }
                UiAction::ZoomReset => {
                    self.zoom_percent = self.config.default_zoom_percent;
                    self.anim.last_zoom_change = Some(Instant::now());
                    if let Some(host) = self
                        .state
                        .active_tab_id()
                        .and_then(|id| self.state.tab(id))
                        .and_then(|t| extract_host(&t.url))
                    {
                        self.config.set_zoom_for_host(&host, self.zoom_percent);
                        save_settings(&self.config);
                    }
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.set_zoom_level(
                            tab_id,
                            UiConfig::percent_to_cef_zoom(self.zoom_percent),
                        );
                    }
                }
                UiAction::ToggleFullscreen => {
                    if let Some(window) = &self.window {
                        let next = if window.fullscreen().is_some() {
                            None
                        } else {
                            Some(Fullscreen::Borderless(None))
                        };
                        window.set_fullscreen(next);
                    }
                }
                UiAction::MinimizeWindow => {
                    if let Some(window) = &self.window {
                        window.set_minimized(true);
                    }
                }
                UiAction::ToggleMaximizeWindow => {
                    if let Some(window) = &self.window {
                        window.set_maximized(!window.is_maximized());
                    }
                }
                UiAction::DragWindow => {
                    if let Some(window) = &self.window {
                        let _ = window.drag_window();
                    }
                }
                UiAction::Quit => {
                    self.persist_session();
                    std::process::exit(0);
                }
                UiAction::UpdateBookmark {
                    original_url,
                    title,
                    url,
                    pinned_to_bar,
                } => {
                    let norm = normalize_or_search_url(&url, self.config.search_engine);
                    if let Some(bm) = self.bookmarks.iter_mut().find(|b| b.url == original_url) {
                        bm.title = if title.trim().is_empty() {
                            display_title_from_url(&norm)
                        } else {
                            title.trim().to_owned()
                        };
                        bm.url = norm;
                        bm.pinned_to_bar = pinned_to_bar;
                        save_bookmarks(&self.bookmarks);
                    }
                }
                UiAction::OpenNewTabWithUrl(raw_url) => {
                    let norm = normalize_or_search_url(&raw_url, self.config.search_engine);
                    let title = if parse_internal_url(&norm).is_some() {
                        internal_title(&norm)
                    } else {
                        display_title_from_url(&norm)
                    };
                    let ws = self.state.active_workspace_id();
                    if let Some(tab_id) = self.state.open_tab(ws, title, norm.clone(), true) {
                        self.sync_url_draft();
                        if parse_internal_url(&norm).is_none() {
                            self.focus_webview();
                            #[cfg(feature = "cef")]
                            if let Some(cef) = &self.cef_host {
                                cef.set_active_tab(Some(tab_id));
                                cef.navigate(tab_id, &norm);
                            }
                            #[cfg(not(feature = "cef"))]
                            let _ = tab_id;
                        } else {
                            self.activate_cef_for_current_tab();
                        }
                        changed = true;
                    }
                }
                UiAction::RemoveDownload(id) => {
                    self.downloads.retain(|d| d.id != id);
                    save_downloads(&self.downloads);
                }
                UiAction::DownloadPause(id) => {
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.pause_download(id);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = id;
                }
                UiAction::DownloadResume(id) => {
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.resume_download(id);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = id;
                }
                UiAction::DownloadCancel(id) => {
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.cancel_download(id);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = id;
                }
                UiAction::ToggleAskWhereToSave => {
                    self.config.ask_where_to_save = !self.config.ask_where_to_save;
                    save_settings(&self.config);
                }
                UiAction::RespondPermissionPrompt {
                    id,
                    allow,
                    remember,
                } => {
                    if let Some(prompt) = self.permission_prompt.take() {
                        if remember {
                            let dec = if allow {
                                config::PermissionDecision::Allow
                            } else {
                                config::PermissionDecision::Block
                            };
                            self.config
                                .set_site_permission(&prompt.origin, &prompt.perm_key, dec);
                            save_settings(&self.config);
                            #[cfg(feature = "cef")]
                            if let Some(cef) = &self.cef_host {
                                cef.update_settings_snapshot(&self.config);
                            }
                        }
                    }
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.respond_permission(id, allow);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = (id, allow);
                }
                UiAction::RevokeSitePermission { origin, key } => {
                    self.config.revoke_site_permission(&origin, &key);
                    save_settings(&self.config);
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.update_settings_snapshot(&self.config);
                    }
                }
                UiAction::SetSitePermission {
                    origin,
                    key,
                    decision,
                } => {
                    self.config.set_site_permission(&origin, &key, decision);
                    save_settings(&self.config);
                }
                UiAction::CloseTabsToRight(tab_id) => {
                    let ws_ids = self.state.active_workspace().tab_ids.clone();
                    if let Some(idx) = ws_ids.iter().position(|id| *id == tab_id) {
                        let to_close: Vec<TabId> = ws_ids.into_iter().skip(idx + 1).collect();
                        for cid in to_close {
                            self.state.close_tab(cid);
                        }
                        self.sync_url_draft();
                        self.activate_cef_for_current_tab();
                        changed = true;
                    }
                }
                UiAction::CloseOtherTabs(tab_id) => {
                    let ws_ids = self.state.active_workspace().tab_ids.clone();
                    for cid in ws_ids {
                        if cid != tab_id {
                            self.state.close_tab(cid);
                        }
                    }
                    self.state.activate_tab(tab_id);
                    self.sync_url_draft();
                    self.activate_cef_for_current_tab();
                    changed = true;
                }
                UiAction::SavePage => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.start_download(
                            tab_id,
                            &self
                                .state
                                .tab(tab_id)
                                .map(|t| t.url.clone())
                                .unwrap_or_default(),
                        );
                    }
                }
                UiAction::ClearAllSitePermissions => {
                    self.config.site_permissions.clear();
                    save_settings(&self.config);
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.update_settings_snapshot(&self.config);
                    }
                }
                UiAction::CheckAppUpdate => {
                    self.updater.check_app(self.egui_ctx.clone());
                }
                UiAction::CheckCefUpdate => {
                    self.updater.check_cef(self.egui_ctx.clone());
                }
                UiAction::CheckAllUpdates => {
                    self.updater.check_app(self.egui_ctx.clone());
                    self.updater.check_cef(self.egui_ctx.clone());
                }
                UiAction::CompleteOnboarding => {
                    self.config.onboarding_completed = true;
                    save_settings(&self.config);
                    if let Some(tab) = self
                        .state
                        .active_tab_id()
                        .and_then(|id| self.state.tab_mut(id))
                    {
                        tab.url.clear();
                        tab.title = default_new_tab_title(self.is_incognito).to_owned();
                    }
                    self.sync_url_draft();
                    changed = true;
                }
                UiAction::SetNewTabBgPath(path) => {
                    self.config.new_tab_bg_path = path;
                    save_settings(&self.config);
                }
                UiAction::SetNewTabBgDim(dim) => {
                    self.config.new_tab_bg_dim = dim.min(85);
                    save_settings(&self.config);
                }
                UiAction::PickNewTabBgImage => {
                    if let Some(chosen) = pick_image_file_native() {
                        self.config.new_tab_bg_path = chosen;
                        save_settings(&self.config);
                    }
                }
                UiAction::AddSticker => {
                    if let Some(chosen) = pick_image_file_native() {
                        self.config
                            .stickers
                            .push(ui::stickers::new_default_sticker(chosen));
                        self.egui_ctx
                            .data_mut(|d| d.insert_temp(ui::stickers::edit_mode_id(), true));
                        save_settings(&self.config);
                    }
                }
                UiAction::RemoveSticker(idx) => {
                    if idx < self.config.stickers.len() {
                        self.config.stickers.remove(idx);
                        save_settings(&self.config);
                    }
                }
                UiAction::UpdateSticker {
                    index,
                    sticker,
                    persist,
                } => {
                    if let Some(slot) = self.config.stickers.get_mut(index) {
                        *slot = sticker;
                        if persist {
                            save_settings(&self.config);
                        }
                    }
                }
                UiAction::PersistSettings => {
                    save_settings(&self.config);
                }
                UiAction::RespondJsDialog { id, accept, input } => {
                    self.js_dialog = None;
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.respond_jsdialog(id, accept, &input);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = (id, accept, input);
                }
                UiAction::RespondCertError { id, proceed } => {
                    self.cert_error = None;
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.respond_cert_error(id, proceed);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = (id, proceed);
                }
                UiAction::RespondAuthPrompt {
                    id,
                    username,
                    password,
                    submit,
                } => {
                    self.auth_prompt = None;
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.respond_auth_prompt(id, &username, &password, submit);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = (id, username, password, submit);
                }
                UiAction::ReloadCrashedTab(tab_id) => {
                    self.crashed_tabs.remove(&tab_id);
                    #[cfg(feature = "cef")]
                    if let Some(cef) = &self.cef_host {
                        cef.reload(tab_id);
                    }
                }
                UiAction::PrintPage => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.print(tab_id);
                    }
                }
                UiAction::CreateQrCode(url) => {
                    if !url.trim().is_empty() {
                        self.anim.qr_popover_url = Some(url);
                    }
                }
                UiAction::TranslateSelection(text) => {
                    self.anim
                        .translate
                        .start_selection(self.egui_ctx.clone(), text);
                }
                UiAction::TranslatePage(url) => {
                    self.anim.translate.start_page(self.egui_ctx.clone(), url);
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.execute_js(tab_id, translate::build_extract_dom_js());
                    }
                }
                UiAction::LaunchInvadersEasterEgg => {
                    if let Some(tab_id) = self.state.active_tab_id() {
                        if let Some((_, code, _)) = self.anim.page_errors.remove(&tab_id) {
                            self.invaders.offline_reason = Some(code);
                        }
                        #[cfg(feature = "cef")]
                        if let Some(cef) = &self.cef_host {
                            cef.discard_tab(tab_id);
                        }
                        self.invaders.restart();
                        if let Some(tab) = self.state.tab_mut(tab_id) {
                            tab.url = "browser://invaders".to_owned();
                            tab.title = "Invaders".to_owned();
                            tab.protection.is_loading = false;
                        }
                        self.sync_url_draft();
                    }
                }
                UiAction::ActivateSplitView {
                    secondary_tab,
                    side: _,
                } => {
                    if self.state.active_tab_id() != Some(secondary_tab)
                        && self.state.tab(secondary_tab).is_some()
                    {
                        self.anim.split_secondary_tab = Some(secondary_tab);
                        self.anim.split_ratio = 0.5;
                        #[cfg(feature = "cef")]
                        if let Some(cef) = &self.cef_host {
                            if let Some(url) = self.state.tab(secondary_tab).map(|t| t.url.clone())
                            {
                                let is_priv =
                                    self.is_incognito || self.private_tabs.contains(&secondary_tab);
                                if is_priv {
                                    cef.ensure_private_tab(secondary_tab, &url);
                                } else {
                                    cef.ensure_tab(secondary_tab, &url);
                                }
                            }
                            cef.set_secondary_tab(Some(secondary_tab));
                        }
                    }
                }
                UiAction::CloseSplitView => {
                    self.exit_split_view_and_restore_full_width();
                }
                UiAction::ReorderBookmarkFolder { from, to } => {
                    if from != to {
                        // Reorder persisted empty_bookmark_folders order or swap matching bookmark folder positions.
                        let from_idx = self
                            .bookmarks
                            .iter()
                            .position(|b| b.folder.as_deref() == Some(from.as_str()));
                        let to_idx = self
                            .bookmarks
                            .iter()
                            .position(|b| b.folder.as_deref() == Some(to.as_str()));
                        if let (Some(fi), Some(ti)) = (from_idx, to_idx) {
                            let moved = self.bookmarks.remove(fi);
                            let insert_at = ti.min(self.bookmarks.len());
                            self.bookmarks.insert(insert_at, moved);
                            save_bookmarks(&self.bookmarks);
                        }
                    }
                }
                UiAction::SaveAsPdf => {
                    if let Some(path) = platform::pick_save_file("Save Page as PDF", "page.pdf") {
                        #[cfg(feature = "cef")]
                        if let (Some(cef), Some(tab_id)) =
                            (&self.cef_host, self.state.active_tab_id())
                        {
                            cef.print_to_pdf(tab_id, &path);
                        }
                        #[cfg(not(feature = "cef"))]
                        let _ = path;
                    }
                }
                UiAction::OpenCurrentInMpv => {
                    if let Some(tab) = self.state.active_tab_id().and_then(|id| self.state.tab(id))
                    {
                        let url = tab.url.clone();
                        if url.starts_with("http://") || url.starts_with("https://") {
                            let _ = std::process::Command::new(crate::platform::DEFAULT_MPV_BIN)
                                .args(["--hwdec=auto", "--demuxer-max-bytes=10M", "--", &url])
                                .spawn();
                        }
                    }
                }
                UiAction::ImportBookmarksHtml => {
                    let paths = platform::pick_open_files(
                        "Import Bookmarks (HTML)",
                        "",
                        false,
                        Some("HTML files"),
                        Some("*.html *.htm"),
                    );
                    if let Some(path) = paths.into_iter().next() {
                        if let Ok(html) = std::fs::read_to_string(&path) {
                            let imported = storage::parse_netscape_bookmarks_html(&html);
                            let mut seen: std::collections::HashSet<String> =
                                self.bookmarks.iter().map(|b| b.url.clone()).collect();
                            for b in imported {
                                if seen.insert(b.url.clone()) {
                                    self.bookmarks.push(b);
                                }
                            }
                            save_bookmarks(&self.bookmarks);
                        }
                    }
                }
                UiAction::ExportBookmarksHtml => {
                    if let Some(path) =
                        platform::pick_save_file("Export Bookmarks (HTML)", "bookmarks.html")
                    {
                        let html = storage::export_netscape_bookmarks_html(&self.bookmarks);
                        let _ = std::fs::write(path, html);
                    }
                }
                UiAction::ImportPasswordsCsv => {
                    let paths = platform::pick_open_files(
                        "Import Passwords (CSV)",
                        "",
                        false,
                        Some("CSV files"),
                        Some("*.csv"),
                    );
                    if let Some(path) = paths.into_iter().next() {
                        if let Ok(csv) = std::fs::read_to_string(&path) {
                            let imported = storage::parse_passwords_csv(&csv);
                            for cred in imported {
                                let dup = self.credentials.iter().any(|c| {
                                    c.origin == cred.origin && c.username == cred.username
                                });
                                if !dup {
                                    self.credentials.push(cred);
                                }
                            }
                            self.persist_credentials();
                        }
                    }
                }
                UiAction::DeleteSavedCredential(idx) => {
                    if idx < self.credentials.len() {
                        self.credentials.remove(idx);
                        self.persist_credentials();
                    }
                }
                UiAction::CopySavedCredentialUsername(idx) => {
                    if let Some(c) = self.credentials.get(idx) {
                        copy_text_reliable(&self.egui_ctx, &c.username);
                    }
                }
                UiAction::CopySavedCredentialPassword(idx) => {
                    if let Some(c) = self.credentials.get(idx) {
                        copy_text_reliable(&self.egui_ctx, &c.password);
                    }
                }
                UiAction::AddCustomAdblockRule(rule) => {
                    let trimmed = rule.trim().to_owned();
                    if !trimmed.is_empty() && !self.config.custom_adblock_rules.contains(&trimmed) {
                        self.config.custom_adblock_rules.push(trimmed);
                        self.adblock
                            .set_custom_rules(&self.config.custom_adblock_rules);
                        save_settings(&self.config);
                    }
                }
                UiAction::RemoveCustomAdblockRule(idx) => {
                    if idx < self.config.custom_adblock_rules.len() {
                        self.config.custom_adblock_rules.remove(idx);
                        self.adblock
                            .set_custom_rules(&self.config.custom_adblock_rules);
                        save_settings(&self.config);
                    }
                }
                UiAction::EncryptVault(pw) => {
                    let cred_path = storage::profile_data_dir().join("credentials.json");
                    if let Ok(plain) = serde_json::to_vec(&self.credentials) {
                        match vault::seal_bytes(&plain, &pw, vault::DEFAULT_KDF_ITERS)
                            .and_then(|v| vault::write_vault_file(&cred_path, &v))
                        {
                            Ok(()) => {
                                self.vault_password = Some(zeroize::Zeroizing::new(pw));
                                self.vault_unlocked_at = Some(Instant::now());
                                self.page_state.vault_encrypted = true;
                                self.page_state.vault_locked = false;
                                self.page_state.vault_status = "Vault encrypted".to_owned();
                            }
                            Err(err) => {
                                self.page_state.vault_status = format!("Encrypt failed: {err}");
                            }
                        }
                    }
                }
                UiAction::UnlockVault(pw) => {
                    let cred_path = storage::profile_data_dir().join("credentials.json");
                    let raw = std::fs::read_to_string(&cred_path).unwrap_or_default();
                    let parsed = serde_json::from_str::<vault::EncryptedVault>(&raw)
                        .map_err(|e| format!("corrupt vault: {e}"));
                    match parsed
                        .and_then(|v| vault::open_bytes(&v, &pw))
                        .and_then(|plain| {
                            serde_json::from_slice::<Vec<storage::SavedCredential>>(&plain)
                                .map_err(|e| format!("invalid credentials JSON: {e}"))
                        }) {
                        Ok(creds) => {
                            self.credentials = creds;
                            self.vault_password = Some(zeroize::Zeroizing::new(pw));
                            self.vault_unlocked_at = Some(Instant::now());
                            self.page_state.vault_encrypted = true;
                            self.page_state.vault_locked = false;
                            self.page_state.vault_status = "Unlocked".to_owned();
                        }
                        Err(err) => {
                            self.page_state.vault_status = err;
                        }
                    }
                }
                UiAction::LockVault => {
                    if self.page_state.vault_encrypted {
                        self.credentials.clear();
                        self.vault_password = None;
                        self.vault_unlocked_at = None;
                        self.page_state.vault_locked = true;
                        self.page_state.vault_status = "Locked".to_owned();
                    }
                }
                UiAction::AddAdblockExtraList(url) => {
                    let trimmed = url.trim().to_owned();
                    if trimmed.starts_with("https://")
                        && !self.config.adblock_extra_lists.contains(&trimmed)
                    {
                        self.config.adblock_extra_lists.push(trimmed);
                        save_settings(&self.config);
                    }
                }
                UiAction::RemoveAdblockExtraList(idx) => {
                    if idx < self.config.adblock_extra_lists.len() {
                        self.config.adblock_extra_lists.remove(idx);
                        save_settings(&self.config);
                    }
                }
                UiAction::SetVaultAutoLockMinutes(mins) => {
                    self.config.vault_auto_lock_minutes = mins;
                    save_settings(&self.config);
                }
                UiAction::ExportEncryptedBackup(pw) => {
                    if let Some(path) = platform::pick_save_file(
                        "Export Encrypted Backup",
                        "shizu-backup.shizu-backup",
                    ) {
                        let bundle = backup::BackupBundle {
                            version: 1,
                            settings: self.config.clone(),
                            bookmarks: self.bookmarks.clone(),
                            session: Some(snapshot_from_state(
                                &self.state,
                                self.config.restore_session,
                            )),
                            credentials: self.credentials.clone(),
                        };
                        match backup::export_encrypted_backup(
                            std::path::Path::new(&path),
                            &bundle,
                            &pw,
                            vault::DEFAULT_KDF_ITERS,
                        ) {
                            Ok(()) => {
                                self.page_state.backup_status = "Backup exported".to_owned();
                            }
                            Err(err) => {
                                self.page_state.backup_status = format!("Export failed: {err}");
                            }
                        }
                    }
                }
                UiAction::ImportEncryptedBackup(pw) => {
                    let paths = platform::pick_open_files(
                        "Import Encrypted Backup",
                        "",
                        false,
                        Some("Shizu Backup"),
                        Some("*.shizu-backup"),
                    );
                    if let Some(path) = paths.into_iter().next() {
                        match backup::import_encrypted_backup(std::path::Path::new(&path), &pw) {
                            Ok(bundle) => {
                                self.config = bundle.settings;
                                save_settings(&self.config);
                                self.adblock.set_enabled(self.config.adblock_enabled);
                                self.adblock
                                    .set_custom_rules(&self.config.custom_adblock_rules);
                                self.bookmarks = bundle.bookmarks;
                                save_bookmarks(&self.bookmarks);
                                if let Some(snap) = bundle.session {
                                    self.state = restore_state_from_snapshot(snap);
                                    self.persist_session();
                                }
                                if !bundle.credentials.is_empty() {
                                    self.credentials = bundle.credentials;
                                    self.persist_credentials();
                                }
                                self.sync_url_draft();
                                self.page_state.backup_status = "Backup restored".to_owned();
                            }
                            Err(err) => {
                                self.page_state.backup_status = format!("Import failed: {err}");
                            }
                        }
                    }
                }
                UiAction::ToggleScratchpad => {
                    self.scratchpad_open = !self.scratchpad_open;
                }
                UiAction::ReopenClosedTabAt(idx) => {
                    if idx < self.recently_closed.len() {
                        let (ws_id, title, url) = self.recently_closed.remove(idx);
                        let target_ws = if self.state.workspace(ws_id).is_some() {
                            ws_id
                        } else {
                            self.state.active_workspace_id()
                        };
                        self.state.switch_workspace(target_ws);
                        self.state.open_tab(target_ws, title, url, true);
                        self.sync_url_draft();
                        self.activate_cef_for_current_tab();
                        changed = true;
                    }
                }
                UiAction::ResetSiteZoom(host) => {
                    if self.config.site_zoom.remove(&host).is_some() {
                        save_settings(&self.config);
                        if self
                            .state
                            .active_tab_id()
                            .and_then(|id| self.state.tab(id))
                            .and_then(|t| extract_host(&t.url))
                            .as_deref()
                            == Some(host.as_str())
                        {
                            self.zoom_percent = self.config.default_zoom_percent;
                        }
                    }
                }
                UiAction::OpenGlance { title, url } => {
                    self.glance.open_url(title, url);
                }
                UiAction::ToggleMod(mod_id) => {
                    if let Some(pos) = self
                        .config
                        .installed_mods
                        .iter()
                        .position(|id| id == &mod_id)
                    {
                        self.config.installed_mods.remove(pos);
                    } else {
                        self.config.installed_mods.push(mod_id.clone());
                        match mod_id.as_str() {
                            "oled-black" => {
                                self.config.theme = config::ThemeMode::PureBlack;
                                apply_theme(&self.egui_ctx, self.config.theme, self.config.accent);
                            }
                            "focus-type" => {
                                self.config.ui_font_size_px = 14;
                                theme::apply_ui_font_scale(
                                    &self.egui_ctx,
                                    self.config.ui_font_family,
                                    14,
                                );
                            }
                            "compact-rail" => {
                                self.config.sidebar_width_px = 192;
                                self.config.ui_density = config::UiDensity::Tight;
                            }
                            "strict-shields" => {
                                self.config.https_first = true;
                                self.config.do_not_track = true;
                                self.config.strict_site_isolation = true;
                                self.config.cosmetic_filtering = true;
                            }
                            "battery-lru" => {
                                self.config.memory_saver_mode = config::MemorySaverMode::Maximum;
                            }
                            "rounded-chrome" => {
                                self.config.rounding_scale_px = 8;
                            }
                            _ => {}
                        }
                    }
                    save_settings(&self.config);
                }
                UiAction::ConfirmExternalProtocol { url, allow } => {
                    self.external_protocol_url = None;
                    let safe = !url.is_empty()
                        && url.len() <= ipc::MAX_IPC_URL_BYTES
                        && !url.bytes().any(|b| b.is_ascii_control());
                    if allow && safe {
                        #[cfg(target_os = "linux")]
                        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
                        #[cfg(target_os = "macos")]
                        let _ = std::process::Command::new("open").arg(&url).spawn();
                        #[cfg(target_os = "windows")]
                        if !url.contains('"') {
                            let _ = std::process::Command::new("rundll32")
                                .args(["url.dll,FileProtocolHandler", &url])
                                .spawn();
                        }
                    }
                }
                UiAction::ContextSaveImage(src_url) => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.start_download(tab_id, &src_url);
                    }
                    #[cfg(not(feature = "cef"))]
                    let _ = src_url;
                }
                UiAction::ContextInspect => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.open_devtools(tab_id);
                    }
                }
                UiAction::RefreshBrowserProfiles => {
                    self.page_state.detected_profiles = importer::detect_browser_profiles();
                    self.page_state.detected_profiles_loaded = true;
                    if self.page_state.import_selected_idx
                        >= self.page_state.detected_profiles.len()
                    {
                        self.page_state.import_selected_idx = 0;
                    }
                    self.page_state.import_status = format!(
                        "Found {} browser profile(s).",
                        self.page_state.detected_profiles.len()
                    );
                }
                UiAction::ImportFromBrowser {
                    profile_idx,
                    bookmarks,
                    history,
                    tabs,
                    cookies,
                    passwords,
                } => {
                    if let Some(profile) =
                        self.page_state.detected_profiles.get(profile_idx).cloned()
                    {
                        let bundle = importer::import_from_profile(
                            &profile,
                            importer::ImportOptions {
                                bookmarks,
                                history,
                                tabs,
                                cookies,
                                passwords,
                            },
                        );

                        if bookmarks && !bundle.bookmarks.is_empty() {
                            let added =
                                importer::merge_bookmarks(&mut self.bookmarks, &bundle.bookmarks);
                            if added > 0 {
                                storage::save_bookmarks(&self.bookmarks);
                            }
                        }
                        if history && !bundle.history.is_empty() {
                            let added = importer::merge_history(&mut self.history, &bundle.history);
                            if added > 0 {
                                storage::save_history(&self.history);
                            }
                        }
                        if tabs && !bundle.tabs.is_empty() {
                            let ws = self.state.active_workspace_id();
                            for t in &bundle.tabs {
                                self.state
                                    .open_tab(ws, t.title.clone(), t.url.clone(), false);
                            }
                            self.persist_session();
                        }
                        if bookmarks || history || tabs {
                            for (host, w, h, rgba) in importer::import_favicons(&profile) {
                                self.favicons
                                    .store_rgba(&self.egui_ctx, &host, w, h, &rgba);
                            }
                        }
                        let cookies_applied = if cookies && !bundle.cookies.is_empty() {
                            #[cfg(feature = "cef")]
                            {
                                self.cef_host
                                    .as_ref()
                                    .map(|cef| cef.import_cookies(&bundle.cookies))
                            }
                            #[cfg(not(feature = "cef"))]
                            {
                                Some(0)
                            }
                        } else {
                            None
                        };
                        if passwords && !bundle.credentials.is_empty() {
                            let mut existing: std::collections::HashSet<(String, String)> = self
                                .credentials
                                .iter()
                                .map(|c| (c.origin.clone(), c.username.clone()))
                                .collect();
                            let mut added = 0;
                            for c in &bundle.credentials {
                                if existing.insert((c.origin.clone(), c.username.clone())) {
                                    self.credentials.push(c.clone());
                                    added += 1;
                                }
                            }
                            if added > 0 {
                                storage::save_credentials(&self.credentials);
                            }
                        }

                        let mut msg = bundle.summary_line(cookies_applied);
                        if !bundle.warnings.is_empty() {
                            msg.push(' ');
                            msg.push_str(&bundle.warnings.join(" "));
                        }
                        self.page_state.import_status = msg;
                    }
                }
                UiAction::OpenDownloadFile(path) => {
                    #[cfg(target_os = "linux")]
                    let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
                    #[cfg(target_os = "macos")]
                    let _ = std::process::Command::new("open").arg(&path).spawn();
                    #[cfg(target_os = "windows")]
                    let _ = std::process::Command::new("explorer").arg(&path).spawn();
                }
                UiAction::OpenDownloadFolder(path) => {
                    let dir = path.parent().unwrap_or(&path);
                    #[cfg(target_os = "linux")]
                    let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
                    #[cfg(target_os = "macos")]
                    let _ = std::process::Command::new("open").arg(dir).spawn();
                    #[cfg(target_os = "windows")]
                    let _ = std::process::Command::new("explorer").arg(dir).spawn();
                }
                UiAction::CreateProfile { name, color_hex } => {
                    let trimmed = name.trim();
                    if !trimmed.is_empty() {
                        let mut reg = load_profiles();
                        let id = sanitize_profile_id(trimmed, &reg.profiles);
                        reg.profiles.push(ProfileInfo {
                            id,
                            name: trimmed.to_owned(),
                            color_hex,
                        });
                        save_profiles(&reg);
                    }
                }
                UiAction::RenameProfile { id, name } => {
                    let trimmed = name.trim();
                    if !trimmed.is_empty() {
                        let mut reg = load_profiles();
                        if let Some(p) = reg.profiles.iter_mut().find(|pr| pr.id == id) {
                            p.name = trimmed.to_owned();
                            save_profiles(&reg);
                        }
                    }
                }
                UiAction::DeleteProfile(id) => {
                    if id != "default" {
                        let mut reg = load_profiles();
                        if reg.profiles.len() > 1 {
                            reg.profiles.retain(|pr| pr.id != id);
                            if reg.active_profile_id == id {
                                reg.active_profile_id = reg.profiles[0].id.clone();
                            }
                            save_profiles(&reg);
                        }
                    }
                }
                UiAction::SwitchProfile(id) => {
                    let mut reg = load_profiles();
                    if reg.profiles.iter().any(|pr| pr.id == id) {
                        reg.active_profile_id = id;
                        save_profiles(&reg);
                    }
                }
            }
        }

        if changed {
            self.persist_session();
        }
        changed
    }

    fn persist_session(&self) {
        if !should_use_session_persistence(self.is_incognito, self.custom_cache_dir.is_some()) {
            return;
        }
        let mut snap = snapshot_from_state_with_groups(
            &self.state,
            self.config.restore_session,
            false,
            &self.anim.tab_groups,
        );
        if !self.private_tabs.is_empty() {
            let private_urls: std::collections::HashSet<String> = self
                .private_tabs
                .iter()
                .filter_map(|&id| self.state.tab(id).map(|t| t.url.clone()))
                .collect();
            session::strip_private_tabs_from_snapshot(&mut snap, &private_urls);
        }
        save_session(&snap);
    }

    fn persist_session_on_exit(&self) {
        if !should_use_session_persistence(self.is_incognito, self.custom_cache_dir.is_some()) {
            return;
        }
        if let Some(window) = &self.window {
            let mut cfg = self.config.clone();
            cfg.window_fullscreen = window.fullscreen().is_some();
            cfg.window_maximized = window.is_maximized();
            if !cfg.window_fullscreen && !cfg.window_maximized {
                let logical = window.inner_size().to_logical::<f64>(window.scale_factor());
                if logical.width >= 320.0 && logical.height >= 240.0 {
                    cfg.window_width = logical.width.round() as u32;
                    cfg.window_height = logical.height.round() as u32;
                }
            }
            save_settings(&cfg);
        }
        // When exiting normally via closing the last tab, preserve the last closed tab so
        // the next launch can restore it via Ctrl+Shift+T.
        if self.state.tabs().next().is_none() {
            if let Some((_ws, title, url)) = self.recently_closed.last() {
                let snap = storage::SessionSnapshot {
                    workspaces: vec![storage::SessionWorkspace {
                        name: self.state.active_workspace().name.clone(),
                        tabs: vec![storage::SessionTab {
                            title: title.clone(),
                            url: url.clone(),
                            protected: false,
                        }],
                        active_tab_index: Some(0),
                        exempt_from_discard: self.state.active_workspace().exempt_from_discard,
                        tab_groups: Vec::new(),
                    }],
                    active_workspace_index: 0,
                    essentials: Vec::new(),
                    restore_on_startup: self.config.restore_session,
                    clean_exit: true,
                };
                save_session(&snap);
                return;
            }
        }
        save_session(&snapshot_from_state_with_groups(
            &self.state,
            self.config.restore_session,
            true,
            &self.anim.tab_groups,
        ));
    }

    fn persist_credentials(&self) {
        if let Some(pw) = &self.vault_password {
            let cred_path = storage::profile_data_dir().join("credentials.json");
            if let Ok(plain) = serde_json::to_vec(&self.credentials) {
                if let Ok(v) = vault::seal_bytes(&plain, pw, vault::DEFAULT_KDF_ITERS) {
                    let _ = vault::write_vault_file(&cred_path, &v);
                }
            }
        } else if !self.page_state.vault_encrypted {
            storage::save_credentials(&self.credentials);
        }
    }

    fn flush_settings_if_dirty(&mut self, force: bool) {
        if let Some(since) = self.settings_dirty_since {
            if force || since.elapsed() >= Duration::from_millis(250) {
                self.settings_dirty_since = None;
                save_settings(&self.config);
            }
        }
    }

    fn focus_url_bar(&mut self) {
        self.focus_url = true;
        self.webview_focused = false;
        self.omnibox.reset();
        #[cfg(feature = "cef")]
        if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id()) {
            cef.set_focus(tab_id, false);
        }
    }

    #[cfg_attr(not(feature = "cef"), allow(dead_code))]
    fn engage_pointer_lock(&mut self) {
        if let Some(window) = &self.window {
            let _ = window
                .set_cursor_grab(CursorGrabMode::Locked)
                .or_else(|_| window.set_cursor_grab(CursorGrabMode::Confined));
            window.set_cursor_visible(false);
        }
        self.pointer_locked = true;
        self.focus_webview();
    }

    fn release_pointer_lock(&mut self, notify_js: bool) {
        if !self.pointer_locked {
            return;
        }
        self.pointer_locked = false;
        if let Some(window) = &self.window {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            window.set_cursor_visible(true);
        }
        #[cfg(feature = "cef")]
        if notify_js {
            if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id()) {
                cef.exit_pointer_lock(tab_id);
            }
        }
        #[cfg(not(feature = "cef"))]
        let _ = notify_js;
    }

    fn focus_webview(&mut self) {
        self.webview_focused = true;
        self.egui_ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        #[cfg(feature = "cef")]
        if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id()) {
            cef.set_focus(tab_id, true);
        }
    }

    fn activate_cef_for_current_tab(&mut self) {
        let active = self.state.active_tab_id().and_then(|id| {
            self.state
                .tab(id)
                .filter(|t| !t.url.is_empty() && parse_internal_url(&t.url).is_none())
                .map(|t| (id, t.url.clone()))
        });

        let Some((tab_id, url)) = active else {
            self.zoom_percent = self.config.default_zoom_percent;
            #[cfg(feature = "cef")]
            {
                self.clear_cef_texture();
                if let Some(cef) = &self.cef_host {
                    cef.set_active_tab(None);
                }
            }
            return;
        };

        self.zoom_percent = extract_host(&url).map_or(self.config.default_zoom_percent, |h| {
            self.config.zoom_for_host(&h)
        });

        #[cfg(feature = "cef")]
        {
            let is_private = self.is_incognito || self.private_tabs.contains(&tab_id);
            let (was_already_active, cached) = if let Some(cef) = &self.cef_host {
                let already = cef.is_active_tab(tab_id);
                let c = cef.set_active_tab(Some(tab_id));
                if is_private {
                    cef.ensure_private_tab(tab_id, &url);
                } else {
                    cef.ensure_tab(tab_id, &url);
                }
                (already, c)
            } else {
                (false, None)
            };
            if let Some((frame, cursor)) = cached {
                self.webview_cursor = cursor;
                self.upload_osr_frame(&frame);
            } else if !was_already_active {
                self.clear_cef_texture();
            }
        }
        #[cfg(not(feature = "cef"))]
        let _ = (tab_id, url);
    }

    fn sync_url_draft(&mut self) {
        self.url_draft = active_tab_url(&self.state);
    }

    fn cycle_tab(&mut self, forward: bool) {
        let ws = self.state.active_workspace();
        if ws.tab_ids.len() < 2 {
            return;
        }
        let cur_idx = ws
            .active_tab
            .and_then(|id| ws.tab_ids.iter().position(|&t| t == id))
            .unwrap_or(0);
        let next_idx = if forward {
            (cur_idx + 1) % ws.tab_ids.len()
        } else {
            (cur_idx + ws.tab_ids.len() - 1) % ws.tab_ids.len()
        };
        let next_id = ws.tab_ids[next_idx];
        self.apply_actions(vec![UiAction::ActivateTab(next_id)]);
    }

    fn handle_shortcut(&mut self, event: &KeyEvent, window: &Window) -> bool {
        let ctrl = self.modifiers.control_key();
        let shift = self.modifiers.shift_key();
        let alt = self.modifiers.alt_key();

        // Strictly swallow Ctrl+N and Ctrl+Shift+N on both press and release (and repeats)
        // so Chromium never opens a stray stock window alongside Shizu.
        if ctrl && matches!(&event.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("n")) {
            if event.state == ElementState::Pressed && !event.repeat {
                spawn_shizu_window(shift);
            }
            return true;
        }

        if event.state != ElementState::Pressed {
            return false;
        }

        if ctrl {
            match &event.logical_key {
                Key::Character(c) if c.eq_ignore_ascii_case("t") && shift => {
                    if event.repeat {
                        return true;
                    }
                    if reopen_closed_tab_or_session(
                        &mut self.state,
                        &mut self.recently_closed,
                        &mut self.last_closed_session,
                    ) {
                        self.sync_url_draft();
                        self.activate_cef_for_current_tab();
                        self.persist_session();
                        return true;
                    }
                }
                Key::Character(c) if c.eq_ignore_ascii_case("t") => {
                    if event.repeat {
                        return true;
                    }
                    self.apply_actions(vec![UiAction::NewTab]);
                    return true;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("w") => {
                    if event.repeat {
                        return true;
                    }
                    if let Some(tab_id) = self.state.active_tab_id() {
                        if let Some(tab) = self.state.tab(tab_id) {
                            self.anim.closing_tabs.push(ClosingTabAnim {
                                title: tab.title.clone(),
                                started_at: Instant::now(),
                            });
                        }
                        self.apply_actions(vec![UiAction::CloseTab(tab_id)]);
                        return true;
                    }
                }
                Key::Named(NamedKey::Tab) => {
                    self.cycle_tab(!shift);
                    return true;
                }
                Key::Character(c)
                    if c.len() == 1 && ('1'..='9').contains(&c.chars().next().unwrap()) =>
                {
                    let digit = c.chars().next().unwrap().to_digit(10).unwrap() as usize;
                    let ids = &self.state.active_workspace().tab_ids;
                    if !ids.is_empty() {
                        let idx = if digit == 9 {
                            ids.len() - 1
                        } else {
                            (digit - 1).min(ids.len() - 1)
                        };
                        let id = ids[idx];
                        self.apply_actions(vec![UiAction::ActivateTab(id)]);
                        return true;
                    }
                }
                Key::Character(c) if c.eq_ignore_ascii_case("k") => {
                    self.command_palette.toggle();
                    if self.command_palette.open {
                        self.webview_focused = false;
                        #[cfg(feature = "cef")]
                        if let (Some(cef), Some(tab_id)) =
                            (&self.cef_host, self.state.active_tab_id())
                        {
                            cef.set_focus(tab_id, false);
                        }
                    }
                    return true;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("l") => {
                    self.focus_url_bar();
                    return true;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("f") => {
                    if self.find_bar.open {
                        self.find_bar.focus_requested = true;
                    } else {
                        self.find_bar.open = true;
                        self.find_bar.focus_requested = true;
                    }
                    self.webview_focused = false;
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.set_focus(tab_id, false);
                    }
                    return true;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("r") => {
                    if shift {
                        #[cfg(feature = "cef")]
                        if let (Some(cef), Some(tab_id)) =
                            (&self.cef_host, self.state.active_tab_id())
                        {
                            cef.reload_ignore_cache(tab_id);
                        }
                    } else {
                        self.apply_actions(vec![UiAction::Reload]);
                    }
                    return true;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("d") => {
                    if let Some(tab_id) = self.state.active_tab_id() {
                        if let Some(tab) = self.state.tab(tab_id) {
                            if !tab.url.is_empty() {
                                let url = tab.url.clone();
                                let title = tab.title.clone();
                                if self.bookmarks.iter().any(|b| b.url == url) {
                                    self.apply_actions(vec![UiAction::RemoveBookmark(url)]);
                                } else {
                                    self.apply_actions(vec![UiAction::AddBookmark { title, url }]);
                                }
                                return true;
                            }
                        }
                    }
                }
                Key::Character(c) if c.eq_ignore_ascii_case("h") => {
                    self.open_or_focus_internal("browser://history", "History");
                    return true;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("j") => {
                    self.open_or_focus_internal("browser://downloads", "Downloads");
                    return true;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("p") => {
                    #[cfg(feature = "cef")]
                    if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id())
                    {
                        cef.print(tab_id);
                    }
                    return true;
                }
                Key::Character(c) if shift && c.eq_ignore_ascii_case("c") => {
                    if let Some(tab) = self.state.active_tab_id().and_then(|id| self.state.tab(id))
                    {
                        if !tab.url.is_empty() {
                            copy_text_reliable(&self.egui_ctx, &tab.url);
                            return true;
                        }
                    }
                }
                Key::Character(c) if c.eq_ignore_ascii_case("s") && !shift => {
                    self.apply_actions(vec![UiAction::SavePage]);
                    return true;
                }
                Key::Character(c) if c.eq_ignore_ascii_case("p") && !shift => {
                    self.apply_actions(vec![UiAction::PrintPage]);
                    return true;
                }
                Key::Named(NamedKey::Delete) if shift => {
                    self.open_or_focus_internal("browser://settings", "Settings");
                    return true;
                }
                Key::Character(c) if shift && c.eq_ignore_ascii_case("o") => {
                    self.open_or_focus_internal("browser://bookmarks", "Bookmarks");
                    return true;
                }
                Key::Character(c) if shift && c.eq_ignore_ascii_case("b") => {
                    self.apply_actions(vec![UiAction::ToggleBookmarksBar]);
                    return true;
                }
                Key::Character(c) if c == "," => {
                    self.open_or_focus_internal("browser://settings", "Settings");
                    return true;
                }
                Key::Character(c)
                    if c.eq_ignore_ascii_case("b") || (shift && c.eq_ignore_ascii_case("s")) =>
                {
                    self.apply_actions(vec![UiAction::ToggleSidebar]);
                    return true;
                }
                Key::Character(c) if c == "=" || c == "+" => {
                    self.apply_actions(vec![UiAction::ZoomIn]);
                    return true;
                }
                Key::Character(c) if c == "-" => {
                    self.apply_actions(vec![UiAction::ZoomOut]);
                    return true;
                }
                Key::Character(c) if c == "0" => {
                    self.apply_actions(vec![UiAction::ZoomReset]);
                    return true;
                }
                _ => {}
            }
        }

        if alt {
            match &event.logical_key {
                Key::Character(c)
                    if c.len() == 1 && ('1'..='9').contains(&c.chars().next().unwrap()) =>
                {
                    if event.repeat {
                        return true;
                    }
                    let digit = c.chars().next().unwrap().to_digit(10).unwrap() as usize;
                    let ids = &self.state.active_workspace().tab_ids;
                    if !ids.is_empty() {
                        let idx = if digit == 9 {
                            ids.len() - 1
                        } else {
                            (digit - 1).min(ids.len() - 1)
                        };
                        let id = ids[idx];
                        self.apply_actions(vec![UiAction::ActivateTab(id)]);
                        return true;
                    }
                }
                Key::Character(c) if c.eq_ignore_ascii_case("d") => {
                    self.focus_url_bar();
                    return true;
                }
                Key::Named(NamedKey::ArrowLeft) => {
                    self.apply_actions(vec![UiAction::Back]);
                    return true;
                }
                Key::Named(NamedKey::ArrowRight) => {
                    self.apply_actions(vec![UiAction::Forward]);
                    return true;
                }
                _ => {}
            }
        }

        match &event.logical_key {
            Key::Named(NamedKey::F5) => {
                self.apply_actions(vec![UiAction::Reload]);
                return true;
            }
            Key::Named(NamedKey::F9) => {
                self.apply_actions(vec![UiAction::ToggleSidebar]);
                return true;
            }
            Key::Named(NamedKey::F11) => {
                let next = if window.fullscreen().is_some() {
                    None
                } else {
                    Some(Fullscreen::Borderless(None))
                };
                window.set_fullscreen(next);
                return true;
            }
            Key::Named(NamedKey::Escape) => {
                if self.pointer_locked {
                    self.release_pointer_lock(true);
                    return true;
                }
                if self.context_menu.is_some() {
                    self.context_menu = None;
                    return true;
                }
                if self.find_bar.open {
                    self.apply_actions(vec![UiAction::FindClose]);
                    return true;
                }
                if self.menu_open {
                    self.menu_open = false;
                    return true;
                }
                let url_focused = self
                    .egui_ctx
                    .memory(|m| m.has_focus(Id::unique("compact_url_pill")));
                if url_focused {
                    self.focus_webview();
                    return true;
                }
            }
            _ => {}
        }

        false
    }

    fn exit_split_view_and_restore_full_width(&mut self) {
        self.anim.split_secondary_tab = None;
        self.anim.focused_split_pane = session::SplitPane::Primary;
        #[cfg(feature = "cef")]
        {
            if let Some(cef) = &self.cef_host {
                cef.set_secondary_tab(None);
                let ppp = self.egui_ctx.pixels_per_point().max(0.5);
                let w = (self.viewport_rect.width() * ppp).max(1.0).round() as u32;
                let h = (self.viewport_rect.height() * ppp).max(1.0).round() as u32;
                cef.resize(w, h, ppp);
            }
            self.clear_secondary_cef_texture();
        }
    }

    fn handle_viewport_interaction(&mut self, event: &WindowEvent, scale: f32) {
        if self.anim.dragging_tab.is_some()
            || self.anim.dragging_bookmark.is_some()
            || self.anim.dragging_bookmark_folder.is_some()
        {
            if matches!(
                event,
                WindowEvent::CursorMoved { .. } | WindowEvent::MouseInput { .. }
            ) {
                return;
            }
        }
        let (px, py) = self.pointer_pos;
        let ppp = self.egui_ctx.pixels_per_point().max(0.1);
        let logical_pt = egui::pos2(px / ppp, py / ppp);
        let in_viewport = self.viewport_rect.contains(logical_pt);
        let vp_left_px = self.viewport_rect.left() * ppp;
        let vp_top_px = self.viewport_rect.top() * ppp;
        let vx = ((px - vp_left_px) / scale).round() as i32;
        let vy = ((py - vp_top_px) / scale).round() as i32;

        let ctx_menu_hit = if self.context_menu.is_some() {
            self.egui_ctx
                .data(|d| d.get_temp::<Rect>(Id::unique("webview_ctx_menu_rect")))
                .is_some_and(|r| r.contains(logical_pt))
        } else {
            self.egui_ctx
                .data_mut(|d| d.remove::<Rect>(Id::unique("webview_ctx_menu_rect")));
            false
        };

        let browser_menu_hit = if self.menu_open {
            self.egui_ctx
                .data(|d| d.get_temp::<Rect>(Id::unique("browser_menu_rect")))
                .is_some_and(|r| r.contains(logical_pt))
        } else {
            self.egui_ctx
                .data_mut(|d| d.remove::<Rect>(Id::unique("browser_menu_rect")));
            false
        };
        let overlay_hit = ctx_menu_hit || browser_menu_hit;

        if let WindowEvent::MouseInput {
            state: ElementState::Pressed,
            button: MouseButton::Left,
            ..
        } = event
        {
            // Never close menus or forward clicks to CEF when pressing an overlay menu item;
            // let egui process the click release so the button's UiAction fires before dismissal.
            if overlay_hit {
                return;
            }
            self.left_button_down = true;
            #[cfg(feature = "cef")]
            if let Some(cef) = &self.cef_host {
                cef.close_extension_popup_if_unfocused();
            }
            if in_viewport {
                if self.context_menu.is_some() {
                    self.context_menu = None;
                }
                self.focus_webview();
            } else if self.webview_focused {
                self.webview_focused = false;
                #[cfg(feature = "cef")]
                if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id()) {
                    cef.set_focus(tab_id, false);
                }
            }
        } else if let WindowEvent::MouseInput {
            state: ElementState::Pressed,
            button: MouseButton::Right | MouseButton::Middle,
            ..
        } = event
        {
            if overlay_hit {
                return;
            }
            if in_viewport {
                self.focus_webview();
            }
        } else if let WindowEvent::MouseInput {
            state: ElementState::Released,
            button: MouseButton::Left,
            ..
        } = event
        {
            self.left_button_down = false;
            if overlay_hit {
                return;
            }
        }

        if overlay_hit {
            return;
        }

        #[cfg(feature = "cef")]
        {
            let Some(cef) = &self.cef_host else {
                return;
            };
            let (target_tab_opt, vx, vy) = if let Some(sec_id) = self.anim.split_secondary_tab {
                let (pane, lx, ly) = session::route_split_pointer(
                    vp_left_px / scale,
                    vp_top_px / scale,
                    (self.viewport_rect.right() * ppp) / scale,
                    self.anim.split_ratio,
                    px / scale,
                    py / scale,
                );
                if matches!(
                    event,
                    WindowEvent::MouseInput {
                        state: ElementState::Pressed,
                        ..
                    }
                ) && in_viewport
                {
                    self.anim.focused_split_pane = pane;
                    if let Some(pri_id) = self.state.active_tab_id() {
                        cef.set_focus(pri_id, pane == session::SplitPane::Primary);
                        cef.set_focus(sec_id, pane == session::SplitPane::Secondary);
                    }
                }
                let tid = match pane {
                    session::SplitPane::Primary => self.state.active_tab_id(),
                    session::SplitPane::Secondary => Some(sec_id),
                };
                (tid, lx, ly)
            } else {
                (self.state.active_tab_id(), vx, vy)
            };
            let Some(tab_id) = target_tab_opt else {
                return;
            };
            let is_internal = self
                .state
                .tab(tab_id)
                .is_some_and(|t| t.url.is_empty() || parse_internal_url(&t.url).is_some());
            if is_internal {
                return;
            }

            let mods = cef_modifiers(self.modifiers, self.left_button_down);

            match event {
                WindowEvent::CursorMoved { .. } if in_viewport && !self.pointer_locked => {
                    self.mouse_coalescer.record_move(vx, vy, mods);
                }
                WindowEvent::MouseInput { state, button, .. } if in_viewport => {
                    if let Some((mx, my, mmods)) = self.mouse_coalescer.take_move() {
                        cef.send_mouse_move(tab_id, mx, my, mmods);
                    }
                    let btn = match button {
                        MouseButton::Left => cef::MouseButtonType::LEFT,
                        MouseButton::Middle => cef::MouseButtonType::MIDDLE,
                        MouseButton::Right => cef::MouseButtonType::RIGHT,
                        _ => return,
                    };
                    let up = *state == ElementState::Released;
                    let click_count = if !up && *button == MouseButton::Left {
                        let now = Instant::now();
                        let is_double = self.last_click.is_some_and(|(t, lx, ly)| {
                            now.duration_since(t) < Duration::from_millis(400)
                                && (lx - px).abs() < 6.0
                                && (ly - py).abs() < 6.0
                        });
                        self.last_click = Some((now, px, py));
                        if is_double {
                            2
                        } else {
                            1
                        }
                    } else {
                        1
                    };
                    cef.send_mouse_click(tab_id, vx, vy, btn, up, click_count, mods);
                }
                WindowEvent::MouseWheel { delta, .. } if in_viewport => {
                    if let Some((mx, my, mmods)) = self.mouse_coalescer.take_move() {
                        cef.send_mouse_move(tab_id, mx, my, mmods);
                    }
                    let (dx, dy) = match delta {
                        MouseScrollDelta::LineDelta(x, y) => {
                            ((*x * 120.0).round() as i32, (*y * 120.0).round() as i32)
                        }
                        MouseScrollDelta::PixelDelta(p) => {
                            let sx = p.x / scale as f64;
                            let sy = p.y / scale as f64;
                            let rx = if sx.abs() > 0.0 && sx.round() == 0.0 {
                                sx.signum() as i32
                            } else {
                                sx.round() as i32
                            };
                            let ry = if sy.abs() > 0.0 && sy.round() == 0.0 {
                                sy.signum() as i32
                            } else {
                                sy.round() as i32
                            };
                            (rx, ry)
                        }
                    };
                    if self.modifiers.control_key() && dy != 0 {
                        let action = if dy > 0 {
                            UiAction::ZoomIn
                        } else {
                            UiAction::ZoomOut
                        };
                        self.apply_actions(vec![action]);
                        if let Some(w) = &self.window {
                            w.request_redraw();
                        }
                    } else if let Some(nav_back) = self.swipe_nav.feed(dx, dy, Instant::now()) {
                        let action = if nav_back {
                            UiAction::Back
                        } else {
                            UiAction::Forward
                        };
                        self.apply_actions(vec![action]);
                    } else {
                        cef.send_mouse_wheel(tab_id, vx, vy, dx, dy, mods);
                    }
                }
                WindowEvent::KeyboardInput { event: key_ev, .. }
                    if self.pointer_locked
                        || (self.webview_focused
                            && !self.command_palette.open
                            && !self.find_bar.open
                            && self.anim.bookmark_folder_dialog.is_none()
                            && !self
                                .egui_ctx
                                .memory(|m| m.has_focus(Id::unique("compact_url_pill")))) =>
                {
                    let pressed = key_ev.state == ElementState::Pressed;
                    let is_ctrl_v = pressed
                        && self.modifiers.control_key()
                        && !self.modifiers.shift_key()
                        && !self.modifiers.alt_key()
                        && matches!(&key_ev.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v"));
                    if is_ctrl_v && !self.pointer_locked {
                        self.spawn_smart_paste(tab_id);
                        return;
                    }
                    let is_ctrl_shift_v = pressed
                        && self.modifiers.control_key()
                        && self.modifiers.shift_key()
                        && !self.modifiers.alt_key()
                        && matches!(&key_ev.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v"));
                    if is_ctrl_shift_v && !self.pointer_locked {
                        cef.edit_paste_plain(tab_id);
                        return;
                    }
                    let vk = winit_key_to_vk(&key_ev.logical_key);
                    if is_swallowed_cef_shortcut(self.modifiers.control_key(), vk) {
                        return;
                    }
                    let is_ctrl_cx = pressed
                        && self.modifiers.control_key()
                        && !self.modifiers.shift_key()
                        && !self.modifiers.alt_key()
                        && matches!(&key_ev.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("c") || c.eq_ignore_ascii_case("x"));
                    let native_code = winit_physical_key_to_x11_keycode(&key_ev.physical_key);
                    let key_mods = cef_key_modifiers(
                        self.modifiers,
                        self.left_button_down,
                        &key_ev.physical_key,
                        pressed,
                    );
                    let ch = if is_pure_modifier_key(&key_ev.logical_key, &key_ev.physical_key) {
                        None
                    } else {
                        key_ev
                            .text
                            .as_ref()
                            .and_then(|s| s.chars().next())
                            .filter(|c| !c.is_control() || *c == '\r' || *c == '\n')
                    };
                    cef.send_key_event(tab_id, pressed, vk, native_code, ch, key_mods);
                    if is_ctrl_cx {
                        bridge_x11_clipboard_to_wayland();
                    }
                }
                WindowEvent::Ime(ime_ev) if self.webview_focused => match ime_ev {
                    Ime::Preedit(text, cursor) => {
                        if text.is_empty() {
                            cef.ime_cancel_composition(tab_id);
                        } else {
                            let range = cursor.unwrap_or((text.len(), text.len()));
                            cef.ime_set_composition(tab_id, text, range.0, range.1);
                        }
                    }
                    Ime::Commit(text) => {
                        cef.ime_commit_text(tab_id, text);
                    }
                    Ime::Disabled => {
                        cef.ime_cancel_composition(tab_id);
                    }
                    Ime::Enabled => {}
                },
                WindowEvent::DroppedFile(path) => {
                    if let Some(p) = path.to_str() {
                        cef.send_drag_file(tab_id, p, vx, vy);
                    }
                }
                _ => {}
            }
        }

        #[cfg(not(feature = "cef"))]
        {
            let _ = (in_viewport, vx, vy, MouseScrollDelta::LineDelta(0.0, 0.0));
        }
    }
}

impl ApplicationHandler<AppEvent> for BrowserApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        #[allow(unused_mut)]
        let mut attrs = WindowAttributes::default()
            .with_title(if self.is_incognito {
                "Shizu (Incognito)"
            } else {
                "Shizu"
            })
            .with_window_icon(load_shizu_window_icon())
            .with_decorations(false)
            .with_transparent(self.config.window_blur)
            .with_inner_size(LogicalSize::new(
                self.config.window_width.max(320) as f64,
                self.config.window_height.max(240) as f64,
            ));
        #[cfg(target_os = "linux")]
        {
            use egui_winit::winit::platform::wayland::WindowAttributesExtWayland;
            attrs = attrs.with_name("shizu", "shizu");
        }

        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("failed to create winit window"),
        );
        if self.config.window_fullscreen {
            window.set_fullscreen(Some(Fullscreen::Borderless(None)));
        } else if self.config.window_maximized {
            window.set_maximized(true);
        }

        pollster::block_on(
            self.painter
                .set_window(ViewportId::ROOT, Some(Arc::clone(&window))),
        )
        .expect("failed to initialize wgpu surface");

        let egui_state = egui_winit::State::new(
            self.egui_ctx.clone(),
            ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );

        #[cfg(feature = "cef")]
        {
            let size = window.inner_size();
            let scale = window.scale_factor() as f32;
            match CefHost::new(
                Arc::clone(&self.adblock),
                self.proxy.clone(),
                size.width.saturating_sub(248),
                size.height,
                scale,
                self.dmabuf_enabled,
                self.is_incognito,
                self.custom_cache_dir.as_deref(),
            ) {
                Ok(host) => {
                    let detected_fps = if self.dmabuf_enabled {
                        window
                            .current_monitor()
                            .and_then(|m| m.refresh_rate_millihertz())
                            .map(|mhz| ((mhz as f32) / 1000.0).round() as i32)
                            .unwrap_or(144)
                            .clamp(60, 240)
                    } else {
                        // Avoid saturating CEF's GPU process with 144Hz CPU readback.
                        60
                    };
                    host.set_target_fps(detected_fps);
                    host.update_settings_snapshot(&self.config);
                    for ext in &self.config.unpacked_extensions {
                        if std::path::Path::new(ext).join("manifest.json").is_file() {
                            host.load_unpacked_extension(ext);
                        }
                    }
                    self.cef_host = Some(host);
                    self.activate_cef_for_current_tab();
                }
                Err(err) => eprintln!("CEF initialization error: {err}"),
            }
        }

        self.egui_state = Some(egui_state);
        if self.screenshot_out.is_some() {
            self.screenshot_deadline =
                Some(Instant::now() + Duration::from_millis(self.screenshot_delay_ms));
        }
        window.request_redraw();
        self.window = Some(window);
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            #[cfg(feature = "cef")]
            AppEvent::CefDirty => {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            AppEvent::IpcWake => {
                #[cfg(unix)]
                let urls = self
                    .ipc_server
                    .as_ref()
                    .map(ipc::IpcServer::drain_urls)
                    .unwrap_or_default();
                #[cfg(not(unix))]
                let urls: Vec<String> = Vec::new();
                if !urls.is_empty() {
                    let ws = self.state.active_workspace_id();
                    for url in urls {
                        let title = display_title_from_url(&url);
                        self.state.open_tab(ws, title, url, true);
                    }
                    self.sync_url_draft();
                    self.activate_cef_for_current_tab();
                    self.persist_session();
                    if let Some(window) = &self.window {
                        window.focus_window();
                        window.request_redraw();
                    }
                }
            }
        }
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        #[cfg(feature = "cef")]
        if self.pointer_locked && self.webview_focused {
            if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
                self.mouse_coalescer.record_locked_delta(dx, dy);
            }
        }
        #[cfg(not(feature = "cef"))]
        let _ = event;
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(window) = self.window.as_ref().map(Arc::clone) else {
            return;
        };

        if let WindowEvent::ModifiersChanged(new_mods) = &event {
            self.modifiers = new_mods.state();
        }
        if let WindowEvent::CursorMoved { position, .. } = &event {
            self.pointer_pos = (position.x as f32, position.y as f32);
        }

        if let WindowEvent::KeyboardInput { event: key_ev, .. } = &event {
            if self.handle_shortcut(key_ev, &window) {
                if self.should_exit {
                    self.persist_session_on_exit();
                    #[cfg(feature = "cef")]
                    if let Some(cef) = self.cef_host.take() {
                        cef.shutdown();
                    }
                    event_loop.exit();
                    return;
                }
                window.request_redraw();
                return;
            }
        }

        let mut needs_redraw = false;
        let skip_egui_for_pointer_lock =
            self.pointer_locked && matches!(event, WindowEvent::KeyboardInput { .. });
        if !skip_egui_for_pointer_lock {
            if let Some(egui_state) = self.egui_state.as_mut() {
                let resp = egui_state.on_window_event(&window, &event);
                needs_redraw |= resp.repaint;
            }
        }

        self.handle_viewport_interaction(&event, window.scale_factor() as f32);

        match event {
            WindowEvent::CloseRequested => {
                self.flush_settings_if_dirty(true);
                if self.scratchpad_dirty_since.take().is_some() {
                    storage::save_scratchpad(&self.scratchpad_text);
                }
                self.persist_session_on_exit();
                #[cfg(feature = "cef")]
                if let Some(cef) = self.cef_host.take() {
                    cef.shutdown();
                }
                event_loop.exit();
                return;
            }
            WindowEvent::Resized(size) => {
                if let (Some(w), Some(h)) =
                    (NonZeroU32::new(size.width), NonZeroU32::new(size.height))
                {
                    self.painter.on_window_resized(ViewportId::ROOT, w, h);
                }
                needs_redraw = true;
            }
            WindowEvent::Focused(false) => {
                if self.pointer_locked {
                    self.release_pointer_lock(true);
                }
            }
            WindowEvent::RedrawRequested => {
                let frame_start = self.frame_stats.as_ref().map(|_| Instant::now());
                #[cfg(feature = "cef")]
                if let (Some(cef), Some(tab_id)) = (&self.cef_host, self.state.active_tab_id()) {
                    if self.pointer_locked {
                        if let Some((dx, dy)) = self.mouse_coalescer.take_locked_delta() {
                            cef.send_pointer_lock_motion(tab_id, dx, dy);
                        }
                    } else if let Some((mx, my, mmods)) = self.mouse_coalescer.take_move() {
                        cef.send_mouse_move(tab_id, mx, my, mmods);
                    }
                }
                self.drain_bg_tasks();
                self.poll_cef_updates();
                self.favicons.drain_pending(&self.egui_ctx);

                let Some(egui_state) = self.egui_state.as_mut() else {
                    return;
                };
                let raw_input = egui_state.take_egui_input(&window);
                let mut actions = Vec::new();
                #[cfg(feature = "cef")]
                let tex_info = self.cef_texture.as_ref().map(|t| (t.id, t.width, t.height));
                #[cfg(not(feature = "cef"))]
                let tex_info: Option<(TextureId, u32, u32)> = None;

                let has_fx_theme = self.egui_ctx.data(|d| {
                    d.get_temp::<Arc<fx_theme::FxTheme>>(Id::unique("active_fx_theme"))
                        .is_some()
                });
                let is_fullscreen = window.fullscreen().is_some();
                let active_zoom_pct = self.zoom_percent;
                self.egui_ctx.data_mut(|d| {
                    d.insert_temp(Id::unique("active_tab_zoom_pct"), active_zoom_pct);
                });
                let full_output = self.egui_ctx.run_ui(raw_input, |ui| {
                    if !has_fx_theme && self.config.theme != config::ThemeMode::Light {
                        let grad_alpha = if self.config.window_blur { 232 } else { 255 };
                        let is_web_page = self
                            .state
                            .active_tab_id()
                            .and_then(|id| self.state.tab(id))
                            .is_some_and(|t| {
                                !t.url.is_empty() && parse_internal_url(&t.url).is_none()
                            });
                        if self.config.adaptive_gradient && is_web_page {
                            if let Some(target) = self.adaptive_target {
                                let now = Instant::now();
                                let dt = now
                                    .duration_since(self.adaptive_last_tick)
                                    .as_secs_f32()
                                    .clamp(0.0, 0.08);
                                self.adaptive_last_tick = now;
                                let alpha_t = 1.0 - (-dt * 4.5).exp();
                                let mut max_diff = 0.0f32;
                                for i in 0..9 {
                                    for c in 0..3 {
                                        let diff = target[i][c] - self.adaptive_current[i][c];
                                        if diff.abs() > max_diff {
                                            max_diff = diff.abs();
                                        }
                                        self.adaptive_current[i][c] += diff * alpha_t;
                                    }
                                }
                                if max_diff > 1.5 {
                                    ui.ctx().request_repaint_after(Duration::from_millis(16));
                                }
                            }
                            let center = self.adaptive_current[4];
                            ui.ctx().data_mut(|d| {
                                d.insert_temp(
                                    Id::unique("adaptive_current_rgb"),
                                    [
                                        center[0].clamp(0.0, 255.0).round() as u8,
                                        center[1].clamp(0.0, 255.0).round() as u8,
                                        center[2].clamp(0.0, 255.0).round() as u8,
                                    ],
                                );
                            });
                            paint_adaptive_gradient(ui.ctx(), &self.adaptive_current, grad_alpha);
                        } else {
                            paint_zen_gradient_with_custom(
                                ui.ctx(),
                                self.config.gradient_theme,
                                &self.config.custom_gradient,
                                self.config.theme != config::ThemeMode::Light,
                                grad_alpha,
                            );
                        }
                        if !is_fullscreen {
                            ui::stickers::paint_stickers_backdrop(
                                ui.ctx(),
                                &self.config,
                                self.viewport_rect,
                            );
                        }
                    }
                    if !is_fullscreen {
                        match self.config.tab_layout {
                            TabLayout::VerticalSidebar => {
                                show_sidebar(
                                    ui,
                                    &self.state,
                                    &self.config,
                                    &self.adblock,
                                    &mut self.favicons,
                                    &self.favicon_urls,
                                    &self.bookmarks,
                                    &self.history,
                                    &self.downloads,
                                    &mut self.url_draft,
                                    &mut self.focus_url,
                                    &mut self.omnibox,
                                    &mut self.menu_open,
                                    self.zoom_percent,
                                    &mut self.anim,
                                    &mut actions,
                                );
                            }
                            TabLayout::TopbarWithVerticalTabs => {
                                show_topbar(
                                    ui,
                                    &self.state,
                                    &self.config,
                                    &self.adblock,
                                    &mut self.favicons,
                                    &self.favicon_urls,
                                    &self.bookmarks,
                                    &self.history,
                                    &self.downloads,
                                    &mut self.url_draft,
                                    &mut self.focus_url,
                                    &mut self.omnibox,
                                    &mut self.menu_open,
                                    self.zoom_percent,
                                    &mut self.anim,
                                    &mut actions,
                                );
                                show_vertical_tab_rail(
                                    ui,
                                    &self.state,
                                    &self.config,
                                    &mut self.favicons,
                                    &self.favicon_urls,
                                    &self.downloads,
                                    &mut self.anim,
                                    &mut actions,
                                );
                            }
                            TabLayout::HorizontalTopBar => {
                                show_topbar(
                                    ui,
                                    &self.state,
                                    &self.config,
                                    &self.adblock,
                                    &mut self.favicons,
                                    &self.favicon_urls,
                                    &self.bookmarks,
                                    &self.history,
                                    &self.downloads,
                                    &mut self.url_draft,
                                    &mut self.focus_url,
                                    &mut self.omnibox,
                                    &mut self.menu_open,
                                    self.zoom_percent,
                                    &mut self.anim,
                                    &mut actions,
                                );
                            }
                        }
                        crate::ui::sidebar::show_bookmarks_side_panel(
                            ui,
                            &self.config,
                            &self.bookmarks,
                            &mut self.favicons,
                            &mut actions,
                        );
                    }
                    self.viewport_rect = show_viewport(
                        ui,
                        &self.state,
                        &self.config,
                        &self.adblock,
                        tex_info,
                        #[cfg(feature = "cef")]
                        self.cef_secondary_texture
                            .as_ref()
                            .map(|t| (t.id, t.width, t.height)),
                        #[cfg(not(feature = "cef"))]
                        None,
                        self.webview_cursor,
                        is_fullscreen,
                        &self.bookmarks,
                        &self.history,
                        &self.downloads,
                        &self.credentials,
                        &mut self.page_state,
                        &mut self.anim,
                        &mut self.invaders,
                        &mut self.audio,
                        &mut self.find_bar,
                        &mut self.context_menu,
                        &mut actions,
                    );

                    let modal_palette = Palette::for_ctx(ui.ctx(), &self.config);
                    if !is_fullscreen {
                        ui::stickers::show_stickers_edit_overlay(
                            ui.ctx(),
                            &self.config,
                            &modal_palette,
                            &mut actions,
                        );
                    }
                    // Floating hover-only top-right window controls in VerticalSidebar mode.
                    if !is_fullscreen && self.config.tab_layout == TabLayout::VerticalSidebar {
                        let bounds = ui.ctx().content_rect();
                        let hover_zone = Rect::from_min_max(
                            egui::pos2(bounds.right() - 148.0, bounds.top()),
                            egui::pos2(bounds.right(), bounds.top() + 52.0),
                        );
                        let near = ui
                            .ctx()
                            .pointer_latest_pos()
                            .is_some_and(|pt| hover_zone.contains(pt));
                        let fade = ui.ctx().animate_bool_with_time(
                            Id::unique("floating_win_ctrl_fade"),
                            near,
                            0.14,
                        );
                        if fade > 0.02 {
                            egui::Area::new(Id::unique("floating_win_controls"))
                                .order(egui::Order::Tooltip)
                                .fixed_pos(egui::pos2(bounds.right() - 14.0, bounds.top() + 14.0))
                                .pivot(egui::Align2::RIGHT_TOP)
                                .show(ui.ctx(), |ui| {
                                    ui.set_opacity(fade);
                                    egui::Frame::new()
                                        .fill(modal_palette.popover_bg)
                                        .stroke(egui::Stroke::new(1.0, modal_palette.border))
                                        .corner_radius(egui::CornerRadius::same(10))
                                        .inner_margin(egui::Margin::symmetric(6, 3))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                ui::sidebar::render_window_controls(
                                                    ui,
                                                    &modal_palette,
                                                    self.config.window_controls_style,
                                                    self.config.window_controls_position,
                                                    false,
                                                    &mut actions,
                                                );
                                            });
                                        });
                                });
                        }
                    }
                    if let Some(prompt) = &self.permission_prompt {
                        let anchor = egui::pos2(
                            (self.viewport_rect.left() + 16.0).round(),
                            (self.viewport_rect.top() + 12.0).round(),
                        );
                        show_permission_prompt_popover(
                            ui.ctx(),
                            &modal_palette,
                            prompt,
                            anchor,
                            &mut actions,
                        );
                    }
                    if let Some(dlg) = &mut self.js_dialog {
                        show_js_dialog_modal(ui.ctx(), &modal_palette, dlg, &mut actions);
                    }
                    if let Some(ext_url) = &self.external_protocol_url {
                        show_external_protocol_modal(
                            ui.ctx(),
                            &modal_palette,
                            ext_url,
                            &mut actions,
                        );
                    }
                    if let Some(err) = &self.cert_error {
                        show_cert_error_modal(ui.ctx(), &modal_palette, err, &mut actions);
                    }
                    if let Some(auth) = &mut self.auth_prompt {
                        show_auth_prompt_modal(ui.ctx(), &modal_palette, auth, &mut actions);
                    }
                    if let Some(active_id) = self.state.active_tab_id() {
                        if let Some(reason) = self.crashed_tabs.get(&active_id) {
                            show_crashed_tab_overlay(
                                ui.ctx(),
                                &modal_palette,
                                active_id,
                                reason,
                                &mut actions,
                            );
                        }
                    }
                    ui::command_palette::show_command_palette(
                        ui.ctx(),
                        &modal_palette,
                        &self.state,
                        &self.recently_closed,
                        &mut self.command_palette,
                        &mut actions,
                    );
                    if self.scratchpad_open {
                        egui::Area::new(Id::unique("shizu_scratchpad"))
                            .order(egui::Order::Foreground)
                            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -16.0))
                            .show(ui.ctx(), |ui| {
                                egui::Frame::new()
                                    .fill(modal_palette.popover_bg)
                                    .stroke(egui::Stroke::new(1.0, modal_palette.border_contrast))
                                    .corner_radius(egui::CornerRadius::same(theme::MODAL_RADIUS))
                                    .inner_margin(egui::Margin::same(12))
                                    .show(ui, |ui| {
                                        ui.set_width(300.0);
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                egui::RichText::new("Scratchpad")
                                                    .size(13.0)
                                                    .strong()
                                                    .color(modal_palette.text_primary),
                                            );
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    if ui.small_button("Close").clicked() {
                                                        self.scratchpad_open = false;
                                                    }
                                                },
                                            );
                                        });
                                        ui.add_space(6.0);
                                        let resp = ui.add(
                                            egui::TextEdit::multiline(&mut self.scratchpad_text)
                                                .desired_rows(8)
                                                .desired_width(f32::INFINITY)
                                                .hint_text("Quick notes (auto-saved locally)..."),
                                        );
                                        if resp.changed() {
                                            self.scratchpad_dirty_since = Some(Instant::now());
                                        }
                                    });
                            });
                    }
                    ui::glance::show_glance_modal(
                        ui.ctx(),
                        &modal_palette,
                        &mut self.glance,
                        &mut actions,
                    );
                });

                #[cfg(feature = "cef")]
                if let Some(cef) = &self.cef_host {
                    let scale = window.scale_factor() as f32;
                    let ppp = self.egui_ctx.pixels_per_point().max(0.1);
                    let left_px = (self.viewport_rect.left() * ppp).round();
                    let top_px = (self.viewport_rect.top() * ppp).round();
                    let right_px = (self.viewport_rect.right() * ppp).round();
                    let bottom_px = (self.viewport_rect.bottom() * ppp).round();
                    let w = (right_px - left_px).max(1.0) as u32;
                    let h = (bottom_px - top_px).max(1.0) as u32;
                    let now = Instant::now();
                    let sidebar_anim = self.anim.prune_and_is_active(now);
                    let pointer_down = self.egui_ctx.input(|i| i.pointer.primary_down());
                    let is_resizing = pointer_down
                        && self.egui_ctx.data(|d| {
                            d.get_temp::<bool>(Id::unique("sidebar_drag_resizing"))
                                .unwrap_or(false)
                        });
                    if !pointer_down {
                        self.egui_ctx.data_mut(|d| {
                            d.insert_temp(Id::unique("sidebar_drag_resizing"), false)
                        });
                    }
                    // Keep the cached texture pinned during sidebar drag/animation; for normal
                    // window resizes, throttle CEF updates to ~30Hz so resizing stays snappy and never blanks out.
                    let width_anim_active = self.egui_ctx.data(|d| {
                        d.get_temp::<bool>(Id::unique("sidebar_width_anim_active"))
                            .unwrap_or(false)
                    });
                    let pin_active = sidebar_anim || is_resizing || width_anim_active;
                    self.egui_ctx.data_mut(|d| {
                        d.insert_temp(Id::unique("viewport_resize_pin"), pin_active);
                    });
                    if let Some((rw, rh, rscale)) = self.cef_resize.poll(
                        (w, h, scale),
                        pin_active,
                        now,
                        Duration::from_millis(32),
                    ) {
                        if let Some(sec_id) = self.anim.split_secondary_tab {
                            let ratio = session::clamp_split_ratio(self.anim.split_ratio);
                            let pri_w = ((rw as f32 * ratio).round() as u32).max(1);
                            let sec_w = rw.saturating_sub(pri_w).max(1);
                            cef.resize(pri_w, rh, rscale);
                            cef.resize_tab(sec_id, sec_w, rh, rscale);
                        } else {
                            cef.resize(rw, rh, rscale);
                        }
                    }
                    let fade_alpha = self.cef_resize.fade_alpha(now);
                    self.egui_ctx.data_mut(|d| {
                        d.insert_temp(Id::unique("viewport_resize_fade"), fade_alpha);
                    });
                    if self.cef_resize.has_pending() {
                        self.egui_ctx
                            .request_repaint_after(Duration::from_millis(30));
                    } else if fade_alpha > 0.005 {
                        self.egui_ctx.request_repaint();
                    }
                }

                let mut platform_output = full_output.platform_output;
                // Keep the cursor hidden during pointer lock so egui_winit never re-shows it
                // on Wayland/Hyprland by applying a non-None cursor icon every frame.
                platform_output.cursor_icon =
                    effective_cursor_icon(self.pointer_locked, platform_output.cursor_icon);
                if self.pointer_locked {
                    self.egui_ctx.set_cursor_icon(CursorIcon::None);
                    window.set_cursor_visible(false);
                }
                egui_state.handle_platform_output(&window, platform_output);

                let tess_start = self.frame_stats.as_ref().map(|_| Instant::now());
                let clipped = self
                    .egui_ctx
                    .tessellate(full_output.shapes, full_output.pixels_per_point);
                if let (Some(stats), Some(fs), Some(ts)) =
                    (&mut self.frame_stats, frame_start, tess_start)
                {
                    stats.record_frame(fs.elapsed(), ts.elapsed());
                }
                let mut textures_delta = full_output.textures_delta;
                let clear = Palette::for_ctx(&self.egui_ctx, &self.config).clear_rgba;

                let mut capture_callbacks = Vec::new();
                if let (Some(out_path), Some(deadline)) =
                    (&self.screenshot_out, self.screenshot_deadline)
                {
                    if Instant::now() >= deadline && !self.screenshot_in_flight {
                        self.screenshot_in_flight = true;
                        let path_clone = out_path.clone();
                        let done_flag = Arc::clone(&self.screenshot_done);
                        let proxy = self.proxy.clone();
                        let _ = proxy;
                        capture_callbacks.push(egui::ScreenshotCallback::new(move |img| {
                            if let Some(parent) = path_clone.parent() {
                                let _ = std::fs::create_dir_all(parent);
                            }
                            let w = img.resolution()[0] as u32;
                            let h = img.resolution()[1] as u32;
                            let raw: Vec<u8> =
                                img.pixels().iter().flat_map(|c| c.to_array()).collect();
                            if let Err(err) =
                                image::save_buffer(&path_clone, &raw, w, h, image::ColorType::Rgba8)
                            {
                                eprintln!(
                                    "failed to save screenshot {}: {err}",
                                    path_clone.display()
                                );
                            }
                            done_flag.store(true, Ordering::SeqCst);
                        }));
                    }
                }

                self.painter.paint_and_update_textures(
                    ViewportId::ROOT,
                    full_output.pixels_per_point,
                    clear,
                    &clipped,
                    &mut textures_delta,
                    capture_callbacks,
                    &window,
                );

                if self.screenshot_done.load(Ordering::SeqCst) {
                    #[cfg(feature = "cef")]
                    if let Some(cef) = self.cef_host.take() {
                        cef.shutdown();
                    }
                    event_loop.exit();
                    return;
                }

                let state_changed = self.apply_actions(actions);
                if self.should_exit {
                    self.persist_session_on_exit();
                    #[cfg(feature = "cef")]
                    if let Some(cef) = self.cef_host.take() {
                        cef.shutdown();
                    }
                    event_loop.exit();
                    return;
                }
                let anim_active = self.anim.prune_and_is_active(Instant::now());
                let repaint_delay = full_output
                    .viewport_output
                    .get(&ViewportId::ROOT)
                    .map_or(Duration::MAX, |v| v.repaint_delay);

                if let Some(deadline) = self.screenshot_deadline {
                    if Instant::now() < deadline {
                        self.next_repaint_at = Some(deadline);
                        event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                        return;
                    } else if !self.screenshot_done.load(Ordering::SeqCst) {
                        window.request_redraw();
                        return;
                    }
                }

                if state_changed || anim_active || repaint_delay.is_zero() {
                    self.next_repaint_at = None;
                    window.request_redraw();
                } else if repaint_delay < Duration::from_secs(1) {
                    let deadline = Instant::now() + repaint_delay;
                    self.next_repaint_at = Some(deadline);
                    event_loop.set_control_flow(ControlFlow::WaitUntil(deadline));
                } else {
                    self.next_repaint_at = None;
                    event_loop.set_control_flow(ControlFlow::Wait);
                }
                return;
            }
            _ => {}
        }

        if needs_redraw {
            window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let mut next_wake: Option<Instant> = None;

        if let Some(since) = self.settings_dirty_since {
            let flush_at = since + Duration::from_millis(250);
            if now >= flush_at {
                self.flush_settings_if_dirty(true);
            } else {
                next_wake = Some(next_wake.map_or(flush_at, |w| w.min(flush_at)));
            }
        }
        if let Some(since) = self.scratchpad_dirty_since {
            let flush_at = since + Duration::from_millis(400);
            if now >= flush_at {
                self.scratchpad_dirty_since = None;
                storage::save_scratchpad(&self.scratchpad_text);
            } else {
                next_wake = Some(next_wake.map_or(flush_at, |w| w.min(flush_at)));
            }
        }
        if self.config.vault_auto_lock_minutes > 0 {
            if let Some(unlocked_at) = self.vault_unlocked_at {
                let lock_at = unlocked_at
                    + Duration::from_secs(u64::from(self.config.vault_auto_lock_minutes) * 60);
                if now >= lock_at {
                    self.credentials.clear();
                    self.vault_password = None;
                    self.vault_unlocked_at = None;
                    self.page_state.vault_locked = true;
                    self.page_state.vault_status = "Auto-locked".to_owned();
                    if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                } else {
                    next_wake = Some(next_wake.map_or(lock_at, |w| w.min(lock_at)));
                }
            }
        }
        if let Some(deadline) = self.next_repaint_at {
            if now >= deadline {
                self.next_repaint_at = None;
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            } else {
                next_wake = Some(next_wake.map_or(deadline, |w| w.min(deadline)));
            }
        }
        if let Some(wake) = next_wake {
            event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
        } else {
            event_loop.set_control_flow(ControlFlow::Wait);
        }
    }
}

fn pick_image_file_native() -> Option<String> {
    platform::pick_open_files(
        "Choose New Tab Background",
        "",
        false,
        Some("Images"),
        Some("*.png *.jpg *.jpeg *.webp"),
    )
    .into_iter()
    .next()
}

fn apply_fx_theme_to_ctx(ctx: &Context, path: &str) -> bool {
    if path.trim().is_empty() {
        return false;
    }
    match fx_theme::FxTheme::load_from_path(std::path::Path::new(path)) {
        Ok(theme) => {
            ctx.data_mut(|d| d.insert_temp(Id::unique("active_fx_theme"), Arc::new(theme)));
            true
        }
        Err(err) => {
            eprintln!("theme load error ({path}): {err}");
            false
        }
    }
}

fn load_shizu_window_icon() -> Option<Icon> {
    let bytes = include_bytes!("../../../assets/shizu.png");
    let img = image::load_from_memory(bytes).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Icon::from_rgba(img.into_raw(), width, height).ok()
}

/// Picks the best non-text clipboard MIME type from `wl-paste --list-types` / `xclip TARGETS`.
#[allow(dead_code)]
pub(crate) fn select_clipboard_mime(types_output: &str) -> Option<&'static str> {
    for mime in [
        "image/png",
        "image/jpeg",
        "image/webp",
        "image/gif",
        "text/uri-list",
    ] {
        if types_output.lines().any(|l| l.trim() == mime) {
            return Some(mime);
        }
    }
    None
}

/// Parses local filesystem paths from a `text/uri-list` payload (`file://...`).
#[allow(dead_code)]
pub(crate) fn parse_uri_list_paths(uri_list: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in uri_list.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("file://") {
            let decoded = rest.replace("%20", " ").replace("%25", "%");
            let p = PathBuf::from(decoded);
            if p.is_file() {
                out.push(p);
            }
        }
    }
    out
}

#[cfg(feature = "cef")]
fn guess_mime_from_path(path: &std::path::Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("pdf") => "application/pdf",
        Some("txt" | "md" | "rs" | "toml" | "json") => "text/plain",
        _ => "application/octet-stream",
    }
}

#[cfg(feature = "cef")]
fn read_clipboard_files() -> Vec<(String, String, Vec<u8>)> {
    #[cfg(target_os = "linux")]
    {
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let read_with_cmd = |list_bin: &str,
                             list_args: &[&str],
                             read_bin: &str,
                             read_args: &[&str]|
         -> Option<Vec<(String, String, Vec<u8>)>> {
            let types_out = std::process::Command::new(list_bin)
                .args(list_args)
                .output()
                .ok()?;
            if !types_out.status.success() {
                return None;
            }
            let list = String::from_utf8_lossy(&types_out.stdout);
            let mime = select_clipboard_mime(&list)?;
            let mut cmd = std::process::Command::new(read_bin);
            cmd.args(read_args).arg(mime);
            let data_out = cmd.output().ok()?;
            if !data_out.status.success() || data_out.stdout.is_empty() {
                eprintln!("[shizu clipboard] wl-paste/xclip returned empty data for {mime}");
                return None;
            }
            if mime == "text/uri-list" {
                let uri_str = String::from_utf8_lossy(&data_out.stdout);
                let mut files = Vec::new();
                for path in parse_uri_list_paths(&uri_str) {
                    if let Ok(bytes) = std::fs::read(&path) {
                        if !bytes.is_empty() && bytes.len() <= 24 * 1024 * 1024 {
                            let fname = path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("pasted-file")
                                .to_owned();
                            let fmime = guess_mime_from_path(&path).to_owned();
                            files.push((fname, fmime, bytes));
                        }
                    }
                }
                return Some(files);
            }
            let ext = match mime {
                "image/jpeg" => "jpg",
                "image/webp" => "webp",
                "image/gif" => "gif",
                _ => "png",
            };
            Some(vec![(
                format!("pasted-image.{ext}"),
                mime.to_owned(),
                data_out.stdout,
            )])
        };

        if has_wayland {
            if let Some(files) =
                read_with_cmd("wl-paste", &["--list-types"], "wl-paste", &["--type"])
            {
                if !files.is_empty() {
                    return files;
                }
            }
        }
        if let Some(files) = read_with_cmd(
            "xclip",
            &["-o", "-selection", "clipboard", "-t", "TARGETS"],
            "xclip",
            &["-o", "-selection", "clipboard", "-t"],
        ) {
            if !files.is_empty() {
                return files;
            }
        }
        Vec::new()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

#[allow(dead_code)]
pub(crate) fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Copies text via `egui` and also invokes `wl-copy` / `xclip` on Linux so Wayland/Hyprland
/// clipboards are always populated reliably.
pub(crate) fn copy_text_reliable(ctx: &egui::Context, text: &str) {
    ctx.copy_text(text.to_owned());
    #[cfg(target_os = "linux")]
    {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let text_owned = text.to_owned();
        std::thread::spawn(move || {
            let mut spawned = if has_wayland {
                Command::new("wl-copy")
                    .args(["--type", "text/plain;charset=utf-8"])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok()
            } else {
                None
            };
            if spawned.is_none() {
                spawned = Command::new("xclip")
                    .args(["-selection", "clipboard"])
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .ok();
            }
            if let Some(mut child) = spawned {
                if let Some(mut stdin) = child.stdin.take() {
                    if let Err(e) = stdin.write_all(text_owned.as_bytes()) {
                        if std::env::var("SHIZU_DEBUG_CLIPBOARD").as_deref() == Ok("1") {
                            eprintln!("[shizu clipboard] wl-copy/xclip stdin write failed: {e}");
                        }
                    }
                    let _ = stdin.flush();
                }
                let _ = child.wait();
            } else if std::env::var("SHIZU_DEBUG_CLIPBOARD").as_deref() == Ok("1") {
                eprintln!("[shizu clipboard] neither wl-copy nor xclip could be spawned");
            }
        });
    }
}

/// Bridges the X11 clipboard (written by CEF running under Ozone/X11) to the Wayland
/// clipboard so copied text from web pages persists in native Wayland apps.
#[cfg(feature = "cef")]
fn bridge_x11_clipboard_to_wayland() {
    #[cfg(target_os = "linux")]
    {
        let has_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
        let has_x11 = std::env::var_os("DISPLAY").is_some_and(|v| !v.is_empty());
        if !has_wayland || !has_x11 {
            return;
        }
        std::thread::spawn(move || {
            use std::io::Write;
            use std::process::{Command, Stdio};
            static WARNED_MISSING_CLIP: AtomicBool = AtomicBool::new(false);
            std::thread::sleep(Duration::from_millis(45));
            let x11_out = Command::new("xclip")
                .args(["-o", "-selection", "clipboard"])
                .output()
                .or_else(|_| Command::new("xsel").arg("-ob").output());
            let Ok(out) = x11_out else {
                if !WARNED_MISSING_CLIP.swap(true, Ordering::Relaxed) {
                    eprintln!(
                        "[shizu clipboard] install xclip or xsel for XWayland->Wayland clipboard sync"
                    );
                }
                return;
            };
            if !out.status.success() || out.stdout.is_empty() {
                return;
            }
            if let Ok(mut child) = Command::new("wl-copy")
                .args(["--type", "text/plain;charset=utf-8"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(&out.stdout);
                    let _ = stdin.flush();
                }
                let _ = child.wait();
            }
        });
    }
}

/// Returns `true` when CLI arguments include `--incognito`.
#[must_use]
pub(crate) fn has_incognito_flag(args: &[String]) -> bool {
    args.iter().any(|a| a == "--incognito")
}

/// Spawns an independent top-level Shizu browser window process (optionally incognito).
/// Secondary normal windows receive a unique temporary `--cache-dir` so Chromium's
/// `SingletonLock` never collides with the primary window's `root_cache_path`.
fn spawn_shizu_window(incognito: bool) {
    static NEXT_WIN_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    if let Ok(exe) = std::env::current_exe() {
        let mut cmd = std::process::Command::new(exe);
        if incognito {
            cmd.arg("--incognito");
        } else {
            let seq = NEXT_WIN_ID.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("shizu-win-{}-{seq}", std::process::id()));
            cmd.arg("--cache-dir").arg(dir);
        }
        let _ = cmd.spawn();
    }
}

/// Returns `true` for shortcuts that must NEVER be forwarded to CEF (`Ctrl+N` / `Ctrl+Shift+N`).
#[cfg_attr(not(feature = "cef"), allow(dead_code))]
#[must_use]
pub(crate) fn is_swallowed_cef_shortcut(ctrl: bool, vk: i32) -> bool {
    ctrl && vk == 0x4E // VK_N
}

/// Computes screen-space extension popup bounds anchored to the parent window's monitor,
/// clamping strictly inside that monitor's bounds so popups open on the active display.
#[cfg_attr(not(feature = "cef"), allow(dead_code))]
#[must_use]
pub(crate) fn compute_extension_popup_bounds(
    anchor_local: (i32, i32),
    window_origin: (i32, i32),
    monitor_origin: (i32, i32),
    monitor_size: (i32, i32),
    popup_size: (i32, i32),
    scale: f32,
) -> (i32, i32, i32, i32) {
    let s = scale.max(1.0);
    let pw = ((popup_size.0 as f32) * s).round() as i32;
    let ph = ((popup_size.1 as f32) * s).round() as i32;
    let ax = ((anchor_local.0 as f32) * s).round() as i32;
    let ay = ((anchor_local.1 as f32) * s).round() as i32;
    let pad = 8;
    let min_x = monitor_origin.0 + pad;
    let min_y = monitor_origin.1 + pad;
    let max_x = (monitor_origin.0 + monitor_size.0 - pw - pad).max(min_x);
    let max_y = (monitor_origin.1 + monitor_size.1 - ph - pad).max(min_y);
    let x = (window_origin.0 + ax - pw + (28.0 * s).round() as i32).clamp(min_x, max_x);
    let y = (window_origin.1 + ay).clamp(min_y, max_y);
    (x, y, pw, ph)
}

/// Detects horizontal two-finger touchpad back/forward swipes with threshold & cooldown
/// so normal horizontal page scrolling is never disrupted.
#[cfg_attr(not(feature = "cef"), allow(dead_code))]
#[derive(Default, Debug)]
pub(crate) struct SwipeNavState {
    accum_x: f32,
    last_event: Option<Instant>,
    cooldown_until: Option<Instant>,
}

#[cfg_attr(not(feature = "cef"), allow(dead_code))]
impl SwipeNavState {
    const THRESHOLD: f32 = 160.0;
    const COOLDOWN: Duration = Duration::from_millis(450);
    const RESET_GAP: Duration = Duration::from_millis(180);

    /// Returns `Some(true)` for Back (swipe right / positive `dx`), `Some(false)` for Forward
    /// (swipe left / negative `dx`), or `None` when below threshold / cooling down.
    pub(crate) fn feed(&mut self, dx: i32, dy: i32, now: Instant) -> Option<bool> {
        if self.cooldown_until.is_some_and(|until| now < until) {
            return None;
        }
        // Only track predominantly horizontal gestures.
        if dx == 0 || (dy.abs() as f32) > (dx.abs() as f32) * 0.6 {
            if self
                .last_event
                .is_some_and(|t| now.duration_since(t) > Self::RESET_GAP)
            {
                self.accum_x = 0.0;
            }
            return None;
        }
        if self
            .last_event
            .is_some_and(|t| now.duration_since(t) > Self::RESET_GAP)
        {
            self.accum_x = 0.0;
        }
        self.last_event = Some(now);
        self.accum_x += dx as f32;
        if self.accum_x >= Self::THRESHOLD {
            self.accum_x = 0.0;
            self.cooldown_until = Some(now + Self::COOLDOWN);
            Some(true)
        } else if self.accum_x <= -Self::THRESHOLD {
            self.accum_x = 0.0;
            self.cooldown_until = Some(now + Self::COOLDOWN);
            Some(false)
        } else {
            None
        }
    }
}

/// Coalesces high-polling-rate mouse moves and pointer-lock deltas per frame so
/// CEF's UI/IPC thread isn't flooded by 500–1000 Hz micro-events.
#[cfg_attr(not(feature = "cef"), allow(dead_code))]
#[derive(Default, Debug)]
pub(crate) struct MouseMoveCoalescer {
    pending_move: Option<(i32, i32, u32)>,
    pending_locked_delta: (f64, f64),
}

#[cfg_attr(not(feature = "cef"), allow(dead_code))]
impl MouseMoveCoalescer {
    pub(crate) fn record_move(&mut self, x: i32, y: i32, mods: u32) {
        self.pending_move = Some((x, y, mods));
    }

    pub(crate) fn take_move(&mut self) -> Option<(i32, i32, u32)> {
        self.pending_move.take()
    }

    pub(crate) fn record_locked_delta(&mut self, dx: f64, dy: f64) {
        self.pending_locked_delta.0 += dx;
        self.pending_locked_delta.1 += dy;
    }

    pub(crate) fn take_locked_delta(&mut self) -> Option<(f64, f64)> {
        let (dx, dy) = self.pending_locked_delta;
        if dx == 0.0 && dy == 0.0 {
            return None;
        }
        self.pending_locked_delta = (0.0, 0.0);
        Some((dx, dy))
    }
}

/// Suppresses cursor icon updates while pointer lock is active so Wayland/Hyprland
/// never pops the cursor back into view.
#[must_use]
pub(crate) fn effective_cursor_icon(pointer_locked: bool, requested: CursorIcon) -> CursorIcon {
    if pointer_locked {
        CursorIcon::None
    } else {
        requested
    }
}

/// Opt-in (`SHIZU_FRAME_STATS=1`) rolling 120-frame timing telemetry.
struct FrameStats {
    frame_ms: Vec<f32>,
    tess_ms: Vec<f32>,
    last_print: Instant,
}

impl FrameStats {
    fn new() -> Self {
        Self {
            frame_ms: Vec::with_capacity(120),
            tess_ms: Vec::with_capacity(120),
            last_print: Instant::now(),
        }
    }

    fn record_frame(&mut self, total: Duration, tess: Duration) {
        if self.frame_ms.len() >= 120 {
            self.frame_ms.remove(0);
            self.tess_ms.remove(0);
        }
        self.frame_ms.push(total.as_secs_f32() * 1000.0);
        self.tess_ms.push(tess.as_secs_f32() * 1000.0);
        if self.last_print.elapsed() >= Duration::from_secs(1) && !self.frame_ms.is_empty() {
            let mut sorted = self.frame_ms.clone();
            sorted.sort_by(|a, b| a.total_cmp(b));
            let n = sorted.len();
            let avg = sorted.iter().sum::<f32>() / n as f32;
            let p95 = sorted[((n - 1) * 95) / 100];
            let p99 = sorted[((n - 1) * 99) / 100];
            let max = sorted[n - 1];
            let tess_avg = self.tess_ms.iter().sum::<f32>() / n as f32;
            eprintln!(
                "[shizu-stats] n={n} frame_ms(avg={avg:.2} p95={p95:.2} p99={p99:.2} max={max:.2}) tess_avg={tess_avg:.2}"
            );
            self.last_print = Instant::now();
        }
    }
}

pub(crate) fn should_forget_host_on_close(
    state: &BrowserState,
    host: &str,
    forget_enabled: bool,
) -> bool {
    if !forget_enabled || host.trim().is_empty() {
        return false;
    }
    let needle = host.trim().to_ascii_lowercase();
    !state
        .tabs()
        .any(|t| extract_host(&t.url).is_some_and(|h| h.eq_ignore_ascii_case(&needle)))
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        let line = format!("[shizu-panic] {info}\n{bt}\n");
        eprint!("{line}");
        let log_path = storage::profile_data_dir().join("crash.log");
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
        {
            use std::io::Write;
            let _ = f.write_all(line.as_bytes());
        }
    }));
}

fn main() {
    #[cfg(feature = "cef")]
    if let Some(exit_code) = cef_host::try_execute_subprocess() {
        std::process::exit(exit_code);
    }
    install_panic_hook();

    #[cfg(feature = "cef")]
    if std::env::args().any(|a| a == "--raw-cef") {
        let mut raw_url = "https://openai.com/index/introducing-gpt-6-3-astra/".to_owned();
        let mut it = std::env::args().skip(1);
        while let Some(arg) = it.next() {
            if let Some(u) = arg.strip_prefix("--url=") {
                raw_url = u.to_owned();
            } else if arg == "--url" {
                if let Some(u) = it.next() {
                    raw_url = u;
                }
            }
        }
        cef_host::run_raw_window(&raw_url);
        return;
    }

    #[cfg(unix)]
    {
        let cli_url = std::env::args().skip(1).find_map(|arg| {
            if let Some(u) = arg.strip_prefix("--url=") {
                ipc::validate_ipc_url(u)
            } else if !arg.starts_with('-') {
                ipc::validate_ipc_url(&arg)
            } else {
                None
            }
        });
        if let Some(url) = cli_url {
            let sock = ipc::socket_path(storage::active_profile_id());
            if ipc::try_forward_to_existing(&sock, &url) {
                return;
            }
        }
    }

    let event_loop = EventLoop::<AppEvent>::with_user_event()
        .build()
        .expect("failed to create winit event loop");
    event_loop.set_control_flow(ControlFlow::Wait);

    let proxy = event_loop.create_proxy();
    let mut app = BrowserApp::new(proxy);
    event_loop.run_app(&mut app).expect("event loop failed");
}

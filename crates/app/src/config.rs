//! Lightweight UI and browser preferences kept strictly in `crates/app`.

use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Flat/translucent color theme mode.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    /// Crisp `#000000` pure-black translucent dark mode (default).
    #[default]
    PureBlack,
    /// Neutral translucent dark mode (`#0E0E10`).
    Dark,
    /// Flat light mode (`#F5F5F7`).
    Light,
}

impl ThemeMode {
    /// Cycles through `PureBlack -> Dark -> Light -> PureBlack`.
    #[allow(dead_code)]
    pub fn cycle(&mut self) {
        *self = match self {
            Self::PureBlack => Self::Dark,
            Self::Dark => Self::Light,
            Self::Light => Self::PureBlack,
        };
    }

    /// Short display label.
    #[allow(dead_code)]
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::PureBlack => "Pure Black",
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

/// UI spacing density mode.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiDensity {
    Tight,
    #[default]
    Normal,
    Relaxed,
}

impl UiDensity {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tight => "Compact",
            Self::Normal => "Default",
            Self::Relaxed => "Comfortable",
        }
    }
}

/// UI font family preference (falls back safely to bundled font if unavailable).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiFontFamily {
    #[default]
    SystemDefault,
    DepartureMono,
    Monospace,
    SansSerif,
}

impl UiFontFamily {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::SystemDefault => "System Default",
            Self::DepartureMono => "Departure Mono",
            Self::Monospace => "Monospace",
            Self::SansSerif => "Sans-serif",
        }
    }
}

fn default_true_flag() -> bool {
    true
}

fn default_rounding_scale_px() -> u8 {
    8
}

fn default_chrome_opacity_pct() -> u8 {
    94
}

fn default_ui_font_size_px() -> u8 {
    13
}

/// Highlight accent preset for active indicators, focus rings, toggles, and progress bars.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccentPreset {
    /// Cool blue (`#5E9BFF`).
    #[default]
    #[serde(alias = "Default")]
    Blue,
    /// Warm amber (`#FF9A1F`).
    #[serde(alias = "EvaAmber")]
    Amber,
    /// Indigo (`#6366F1`).
    Indigo,
    /// Violet (`#A78BFA`).
    Violet,
    /// Rose (`#F43F5E`).
    Rose,
    /// Emerald (`#10B981`).
    Emerald,
    /// Cyan (`#06B6D4`).
    Cyan,
    /// Neutral slate (`#94A3B8`).
    Slate,
    /// User-defined `#RRGGBB` hex color from `UiConfig::custom_accent_hex`.
    Custom,
}

impl AccentPreset {
    pub const ALL_SWATCHES: &'static [Self] = &[
        Self::Amber,
        Self::Blue,
        Self::Indigo,
        Self::Violet,
        Self::Rose,
        Self::Emerald,
        Self::Cyan,
        Self::Slate,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Blue => "Blue",
            Self::Amber => "Amber",
            Self::Indigo => "Indigo",
            Self::Violet => "Violet",
            Self::Rose => "Rose",
            Self::Emerald => "Emerald",
            Self::Cyan => "Cyan",
            Self::Slate => "Slate",
            Self::Custom => "Custom",
        }
    }

    #[must_use]
    pub fn rgb(self, is_dark: bool, custom_hex: &str) -> [u8; 3] {
        match self {
            Self::Blue if is_dark => [0x5E, 0x9B, 0xFF],
            Self::Blue => [0x25, 0x63, 0xEB],
            Self::Amber => [0xFF, 0x9A, 0x1F],
            Self::Indigo => [0x63, 0x66, 0xF1],
            Self::Violet if is_dark => [0xA7, 0x8B, 0xFA],
            Self::Violet => [0x7C, 0x3A, 0xED],
            Self::Rose => [0xF4, 0x3F, 0x5E],
            Self::Emerald => [0x10, 0xB9, 0x81],
            Self::Cyan => [0x06, 0xB6, 0xD4],
            Self::Slate if is_dark => [0x94, 0xA3, 0xB8],
            Self::Slate => [0x47, 0x55, 0x69],
            Self::Custom => parse_accent_hex(custom_hex).unwrap_or(if is_dark {
                [0x5E, 0x9B, 0xFF]
            } else {
                [0x25, 0x63, 0xEB]
            }),
        }
    }
}

/// Parses a `#RRGGBB` or `RRGGBB` hex string into `[r, g, b]`.
#[must_use]
pub fn parse_accent_hex(input: &str) -> Option<[u8; 3]> {
    let s = input.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some([r, g, b])
}

/// Zen-style multi-stop background gradient theme rendered via GPU vertex mesh (zero blur cost).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GradientTheme {
    /// Warm dusk sepia/amber wash inspired by Zen dark themes.
    WarmDusk,
    /// Soft dusty lavender-slate inspired by Zen muted themes.
    SlateLavender,
    /// Cool arctic blue-slate.
    #[default]
    NordFrost,
    /// Muted sage-forest green.
    Moss,
    /// Deep velvet rosewood.
    Rosewood,
    /// Subtle neutral charcoal gradient.
    Obsidian,
    /// Flat solid background with no gradient.
    None,
}

/// Which side of the chrome hosts window controls (Minimize / Maximize / Close).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WindowControlsPosition {
    Left,
    #[default]
    Right,
}

impl WindowControlsPosition {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }
}

/// Visual style for in-window titlebar controls.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WindowControlsStyle {
    #[default]
    Standard,
    TrafficLights,
    CloseOnly,
    None,
}

impl WindowControlsStyle {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::TrafficLights => "macOS Traffic Lights",
            Self::CloseOnly => "Close Only",
            Self::None => "None (hidden)",
        }
    }

    /// Returns the horizontal width reserved for this window control style (in logical px).
    #[must_use]
    pub const fn reserved_width(self) -> f32 {
        match self {
            Self::Standard => 86.0,
            Self::TrafficLights => 66.0,
            Self::CloseOnly => 30.0,
            Self::None => 0.0,
        }
    }
}

impl GradientTheme {
    pub const ALL: &'static [Self] = &[
        Self::WarmDusk,
        Self::SlateLavender,
        Self::NordFrost,
        Self::Moss,
        Self::Rosewood,
        Self::Obsidian,
        Self::None,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WarmDusk => "Warm Dusk",
            Self::SlateLavender => "Slate Lavender",
            Self::NordFrost => "Nord Frost",
            Self::Moss => "Moss",
            Self::Rosewood => "Rosewood",
            Self::Obsidian => "Obsidian",
            Self::None => "None (solid)",
        }
    }

    /// 3-stop preview colors `[top_left, center, bottom_right]` for Settings swatch chips.
    #[must_use]
    pub const fn swatch(self) -> [[u8; 3]; 3] {
        match self {
            Self::WarmDusk => [[0x5A, 0x4F, 0x56], [0x6E, 0x45, 0x32], [0x2A, 0x22, 0x24]],
            Self::SlateLavender => [[0x7F, 0x76, 0x90], [0x6D, 0x67, 0x7E], [0x4E, 0x49, 0x5E]],
            Self::NordFrost => [[0x42, 0x50, 0x66], [0x2E, 0x39, 0x4A], [0x1C, 0x23, 0x2E]],
            Self::Moss => [[0x42, 0x52, 0x49], [0x2D, 0x3B, 0x34], [0x1C, 0x25, 0x21]],
            Self::Rosewood => [[0x62, 0x42, 0x4E], [0x47, 0x2E, 0x39], [0x29, 0x1C, 0x22]],
            Self::Obsidian => [[0x24, 0x25, 0x2D], [0x18, 0x19, 0x1F], [0x10, 0x11, 0x15]],
            Self::None => [[0x14, 0x14, 0x18], [0x14, 0x14, 0x18], [0x14, 0x14, 0x18]],
        }
    }
}

/// Interactive multi-dot custom gradient state inspired by BetterZenGradientPicker.
/// Stored as integer fixed-point values so `UiConfig` derives `Eq` cleanly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomGradient {
    /// Whether the custom gradient overrides the preset `GradientTheme`.
    pub enabled: bool,
    /// Up to 6 normalized pad positions `[x, y]` in `0..=1000`.
    pub dots: Vec<[u16; 2]>,
    /// Wash intensity / contrast (`0..=100`).
    pub intensity_pct: u8,
    /// Rotation angle in degrees (`0..=359`).
    pub angle_deg: u16,
}

impl Default for CustomGradient {
    fn default() -> Self {
        Self {
            enabled: false,
            dots: vec![[220, 260], [780, 420], [520, 780]],
            intensity_pct: 62,
            angle_deg: 212,
        }
    }
}

/// Tab bar layout mode.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabLayout {
    /// Unified vertical left sidebar (no topbar).
    VerticalSidebar,
    /// Full-width pill topbar with slim vertical tab rail underneath.
    #[default]
    TopbarWithVerticalTabs,
    /// Full-width pill topbar with horizontal tab strip underneath.
    HorizontalTopBar,
}

impl TabLayout {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::VerticalSidebar => "Vertical Sidebar",
            Self::TopbarWithVerticalTabs => "Top bar + vertical tabs",
            Self::HorizontalTopBar => "Top bar + horizontal tabs",
        }
    }
}

/// Bookmarks bar visibility mode.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BookmarksBarMode {
    Always,
    NewTabOnly,
    #[default]
    Never,
}

impl BookmarksBarMode {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Always => "Always show",
            Self::NewTabOnly => "Only on New Tab",
            Self::Never => "Never",
        }
    }
}

/// Linux Ozone platform override for Chromium/CEF.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum OzonePlatform {
    #[default]
    Auto,
    X11,
    Wayland,
}

impl OzonePlatform {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::X11 => "X11 (recommended for Vulkan WebGPU)",
            Self::Wayland => "Wayland",
        }
    }
}

/// Startup behavior when launching the browser.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupBehavior {
    NewTab,
    #[default]
    RestoreSession,
    SpecificUrl,
}

impl StartupBehavior {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::NewTab => "Open New Tab page",
            Self::RestoreSession => "Restore previous session",
            Self::SpecificUrl => "Open a specific page",
        }
    }
}

/// Default search engine for non-URL queries in the URL pill.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SearchEngine {
    DuckDuckGo,
    BraveSearch,
    Startpage,
    #[default]
    Google,
    Custom,
}

impl SearchEngine {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::DuckDuckGo => "DuckDuckGo",
            Self::BraveSearch => "Brave Search",
            Self::Startpage => "Startpage",
            Self::Google => "Google",
            Self::Custom => "Custom",
        }
    }

    #[must_use]
    pub fn search_url_with_template(self, encoded_query: &str, custom_template: &str) -> String {
        match self {
            Self::DuckDuckGo => format!("https://duckduckgo.com/?q={encoded_query}"),
            Self::BraveSearch => format!("https://search.brave.com/search?q={encoded_query}"),
            Self::Startpage => format!("https://www.startpage.com/sp/search?query={encoded_query}"),
            Self::Google => format!("https://www.google.com/search?q={encoded_query}"),
            Self::Custom => {
                if custom_template.contains("{q}") {
                    custom_template.replace("{q}", encoded_query)
                } else if !custom_template.trim().is_empty() {
                    format!("{}{}", custom_template.trim(), encoded_query)
                } else {
                    format!("https://duckduckgo.com/?q={encoded_query}")
                }
            }
        }
    }

    #[must_use]
    pub fn search_url(self, encoded_query: &str) -> String {
        self.search_url_with_template(encoded_query, "")
    }
}

/// Per-origin permission decision.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionDecision {
    Allow,
    Block,
}

/// Memory Saver aggressiveness preset.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemorySaverMode {
    /// Longer timeout, more resident tabs.
    Moderate,
    /// Recommended balance between RAM savings and tab reload frequency.
    #[default]
    Balanced,
    /// Shorter timeout, aggressive tab discarding.
    Maximum,
}

impl MemorySaverMode {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Moderate => "Moderate",
            Self::Balanced => "Balanced (recommended)",
            Self::Maximum => "Maximum",
        }
    }

    #[must_use]
    pub const fn description(self) -> &'static str {
        match self {
            Self::Moderate => "Get moderate memory savings. Your tabs become inactive after a longer period of time.",
            Self::Balanced => "Get balanced memory savings. Your tabs become inactive after an optimal period of time.",
            Self::Maximum => "Get maximum memory savings. Your tabs become inactive after a shorter period of time.",
        }
    }

    #[must_use]
    pub const fn discard_minutes(self) -> u32 {
        match self {
            Self::Moderate => 60,
            Self::Balanced => 30,
            Self::Maximum => 10,
        }
    }

    #[must_use]
    pub const fn max_live_tabs(self) -> usize {
        match self {
            Self::Moderate => 10,
            Self::Balanced => 6,
            Self::Maximum => 3,
        }
    }
}

/// Optional override for the reported CPU performance tier.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CpuPerfTierOverride {
    #[default]
    Auto,
    Tier1Low,
    Tier2Mid,
    Tier3High,
    Tier4Ultra,
}

impl CpuPerfTierOverride {
    pub const ALL: &'static [Self] = &[
        Self::Auto,
        Self::Tier1Low,
        Self::Tier2Mid,
        Self::Tier3High,
        Self::Tier4Ultra,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "Don't override",
            Self::Tier1Low => "Tier 1: LOW",
            Self::Tier2Mid => "Tier 2: MID",
            Self::Tier3High => "Tier 3: HIGH",
            Self::Tier4Ultra => "Tier 4: ULTRA",
        }
    }
}

/// Metadata parsed from an unpacked extension's `manifest.json`.
#[derive(Clone, Debug, Default)]
pub struct ExtensionManifestInfo {
    pub name: String,
    pub version: String,
    pub description: String,
    pub manifest_version: u32,
    pub host_permissions: Vec<String>,
    pub has_content_scripts: bool,
    pub default_popup: Option<String>,
    pub options_page: Option<String>,
    pub extension_id: Option<String>,
    pub icon_path: Option<String>,
    #[allow(dead_code)]
    pub valid: bool,
}

/// Returns `true` if `url` should prompt to open an external OS application.
/// Internal, web, and `chrome-extension://` URLs always return `false`.
#[cfg_attr(not(feature = "cef"), allow(dead_code))]
#[must_use]
pub fn is_external_protocol_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.is_empty() || !lower.contains(':') {
        return false;
    }
    let is_internal_or_web = lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("browser://")
        || lower.starts_with("chrome://")
        || lower.starts_with("chrome-extension://")
        || lower.starts_with("file://")
        || lower.starts_with("data:")
        || lower.starts_with("blob:")
        || lower.starts_with("about:")
        || lower.starts_with("javascript:");
    !is_internal_or_web
}

/// Picks the best relative icon path from a parsed `manifest.json`.
/// Checks `action.default_icon`, `browser_action.default_icon`, and `icons`,
/// handling both string paths and size-map objects (`48`, `32`, `64`, `128`, `16`).
#[must_use]
pub fn parse_extension_icon_rel_path(val: &serde_json::Value) -> Option<String> {
    fn pick_from_value(v: &serde_json::Value) -> Option<String> {
        if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            return Some(s.trim_start_matches('/').to_owned());
        }
        let obj = v.as_object()?;
        for preferred in ["48", "32", "64", "128", "24", "16", "256"] {
            if let Some(s) = obj
                .get(preferred)
                .and_then(|p| p.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                return Some(s.trim_start_matches('/').to_owned());
            }
        }
        obj.values()
            .find_map(|p| p.as_str().map(str::trim).filter(|s| !s.is_empty()))
            .map(|s| s.trim_start_matches('/').to_owned())
    }

    val.get("action")
        .and_then(|a| a.get("default_icon"))
        .and_then(pick_from_value)
        .or_else(|| {
            val.get("browser_action")
                .and_then(|a| a.get("default_icon"))
                .and_then(pick_from_value)
        })
        .or_else(|| val.get("icons").and_then(pick_from_value))
}

/// Action to take when clicking an extension toolbar icon or popover row.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ExtensionClickAction {
    OpenPopup,
    TriggerAction,
    OpenContextMenu,
}

/// Pure routing helper for extension toolbar icon clicks.
#[must_use]
pub const fn resolve_extension_click_action(
    has_popup: bool,
    is_secondary: bool,
) -> ExtensionClickAction {
    if is_secondary {
        ExtensionClickAction::OpenContextMenu
    } else if has_popup {
        ExtensionClickAction::OpenPopup
    } else {
        ExtensionClickAction::TriggerAction
    }
}

impl ExtensionManifestInfo {
    /// Returns `chrome-extension://<id>/<default_popup>` when both ID and popup path are known.
    #[allow(dead_code)]
    #[must_use]
    pub fn popup_url(&self) -> Option<String> {
        let id = self.extension_id.as_deref()?;
        let popup = self.default_popup.as_deref()?.trim_start_matches('/');
        if popup.is_empty() {
            return None;
        }
        Some(format!("chrome-extension://{id}/{popup}"))
    }

    /// Returns `chrome-extension://<id>/<options_page>` when both ID and options page are known.
    #[must_use]
    pub fn options_url(&self) -> Option<String> {
        let id = self.extension_id.as_deref()?;
        let page = self.options_page.as_deref()?.trim_start_matches('/');
        if page.is_empty() {
            return None;
        }
        Some(format!("chrome-extension://{id}/{page}"))
    }

    /// Returns true if this extension declares access to `url`.
    #[must_use]
    pub fn accesses_url(&self, url: &str) -> bool {
        if url.is_empty() || url.starts_with("browser://") || url.starts_with("chrome://") {
            return false;
        }
        let host = url
            .split("://")
            .nth(1)
            .unwrap_or(url)
            .split(['/', '?', '#'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if host.is_empty() {
            return false;
        }
        for pat in &self.host_permissions {
            let p = pat.to_ascii_lowercase();
            if p == "<all_urls>" || p == "*://*/*" || p == "https://*/*" || p == "http://*/*" {
                return true;
            }
            if p.contains(&host) {
                return true;
            }
        }
        self.has_content_scripts && !self.host_permissions.is_empty()
    }
}

/// Minimal zero-dependency SHA-256 implementation for Chromium extension ID derivation.
pub(crate) fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    let mut out = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn decode_base64_key(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let cleaned: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if cleaned.is_empty() || cleaned.len() % 4 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    for chunk in cleaned.chunks_exact(4) {
        let b0 = val(chunk[0])?;
        let b1 = val(chunk[1])?;
        out.push((b0 << 2) | (b1 >> 4));
        if chunk[2] != b'=' {
            let b2 = val(chunk[2])?;
            out.push((b1 << 4) | (b2 >> 2));
            if chunk[3] != b'=' {
                let b3 = val(chunk[3])?;
                out.push((b2 << 6) | b3);
            }
        }
    }
    Some(out)
}

fn digest_to_chromium_ext_id(digest: &[u8; 32]) -> String {
    let mut id = String::with_capacity(32);
    for &byte in &digest[..16] {
        id.push((b'a' + ((byte >> 4) & 0x0f)) as char);
        id.push((b'a' + (byte & 0x0f)) as char);
    }
    id
}

/// Computes Chromium's exact 32-char unpacked extension ID:
/// - If `manifest.json` contains a base64 `"key"`, hashes the decoded DER public key.
/// - Otherwise hashes the canonicalized absolute filesystem path (matching `crx_file::id_util::GenerateIdForPath`).
#[must_use]
pub fn compute_chromium_extension_id(dir_path: &str, manifest: &serde_json::Value) -> String {
    if let Some(key_b64) = manifest.get("key").and_then(|v| v.as_str()) {
        if let Some(key_bytes) = decode_base64_key(key_b64) {
            return digest_to_chromium_ext_id(&sha256_bytes(&key_bytes));
        }
    }
    let canonical = std::fs::canonicalize(dir_path)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| dir_path.to_owned());
    digest_to_chromium_ext_id(&sha256_bytes(canonical.as_bytes()))
}

/// Reads and parses `manifest.json` from an unpacked extension directory.
#[must_use]
pub fn read_extension_manifest(dir_path: &str) -> ExtensionManifestInfo {
    let manifest_path = std::path::Path::new(dir_path).join("manifest.json");
    let fallback_name = std::path::Path::new(dir_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Extension")
        .to_owned();
    let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
        return ExtensionManifestInfo {
            name: fallback_name,
            valid: false,
            ..Default::default()
        };
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
        return ExtensionManifestInfo {
            name: fallback_name,
            valid: false,
            ..Default::default()
        };
    };
    let name = val
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.starts_with("__MSG_"))
        .unwrap_or(&fallback_name)
        .to_owned();
    let version = val
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("0.0.0")
        .to_owned();
    let description = val
        .get("description")
        .and_then(|v| v.as_str())
        .filter(|s| !s.starts_with("__MSG_"))
        .unwrap_or("")
        .to_owned();
    let manifest_version = val
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(3) as u32;
    let mut host_permissions = Vec::new();
    if let Some(arr) = val.get("host_permissions").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                host_permissions.push(s.to_owned());
            }
        }
    }
    if let Some(arr) = val.get("permissions").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                if s == "<all_urls>" || s.contains("://") {
                    host_permissions.push(s.to_owned());
                }
            }
        }
    }
    let has_content_scripts = val
        .get("content_scripts")
        .and_then(|v| v.as_array())
        .is_some_and(|a| !a.is_empty());
    let default_popup = val
        .get("action")
        .and_then(|a| a.get("default_popup"))
        .or_else(|| {
            val.get("browser_action")
                .and_then(|a| a.get("default_popup"))
        })
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let options_page = val
        .get("options_ui")
        .and_then(|o| o.get("page"))
        .or_else(|| val.get("options_page"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned);
    let extension_id = Some(compute_chromium_extension_id(dir_path, &val));
    let icon_path = parse_extension_icon_rel_path(&val).and_then(|rel| {
        let candidate = std::path::Path::new(dir_path).join(rel);
        candidate
            .is_file()
            .then(|| candidate.to_string_lossy().into_owned())
    });
    ExtensionManifestInfo {
        name,
        version,
        description,
        manifest_version,
        host_permissions,
        has_content_scripts,
        default_popup,
        options_page,
        extension_id,
        icon_path,
        valid: true,
    }
}

/// Extracts a 32-character Chrome Web Store extension ID (`a`–`p`) from either a raw ID
/// or a `chromewebstore.google.com` / `chrome.google.com/webstore` URL.
#[must_use]
pub fn extract_webstore_extension_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let is_ext_id =
        |s: &str| s.len() == 32 && s.bytes().all(|b| matches!(b, b'a'..=b'p' | b'A'..=b'P'));
    if is_ext_id(trimmed) {
        return Some(trimmed.to_ascii_lowercase());
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("chromewebstore.google.com")
        || lower.contains("chrome.google.com/webstore")
        || lower.contains("clients2.google.com/service/update2/crx")
        || lower.starts_with("shizu://install-ext/")
    {
        if let Some(after_id) = lower
            .split("id%3d")
            .nth(1)
            .or_else(|| lower.split("id=").nth(1))
        {
            let cand: String = after_id.chars().take(32).collect();
            if is_ext_id(&cand) {
                return Some(cand);
            }
        }
        let path_part = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
        for seg in path_part.split('/').rev() {
            if is_ext_id(seg) {
                return Some(seg.to_ascii_lowercase());
            }
        }
    }
    None
}

/// Parses a CRX2 or CRX3 header and returns the byte offset where the ZIP payload (`PK\x03\x04`) starts.
pub fn parse_crx_zip_offset(bytes: &[u8]) -> Result<usize, String> {
    if bytes.len() < 16 {
        return Err("CRX payload too short".to_owned());
    }
    let offset = if &bytes[0..4] == b"Cr24" {
        let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        match version {
            2 => {
                let pub_len =
                    u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
                let sig_len =
                    u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
                16usize
                    .checked_add(pub_len)
                    .and_then(|v| v.checked_add(sig_len))
                    .ok_or_else(|| "CRX2 header overflow".to_owned())?
            }
            3 => {
                let hdr_len =
                    u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
                12usize
                    .checked_add(hdr_len)
                    .ok_or_else(|| "CRX3 header overflow".to_owned())?
            }
            other => return Err(format!("Unsupported CRX version {other}")),
        }
    } else if &bytes[0..4] == b"PK\x03\x04" {
        0
    } else {
        return Err("Invalid CRX magic (expected Cr24)".to_owned());
    };

    if offset + 4 <= bytes.len() && &bytes[offset..offset + 4] == b"PK\x03\x04" {
        return Ok(offset);
    }
    // Fallback scan within the first 64 KiB for a ZIP local file header.
    let scan_end = bytes.len().min(65_536);
    if let Some(pos) = bytes[..scan_end]
        .windows(4)
        .position(|w| w == b"PK\x03\x04")
    {
        return Ok(pos);
    }
    Err("Could not locate ZIP payload inside CRX archive".to_owned())
}

/// Downloads a Chrome Web Store `.crx`, unpacks it into `<profile>/extensions/<id>/`,
/// validates `manifest.json` (requiring MV3 for CEF 158), and returns `(dir_path, info)`.
pub fn install_crx_from_webstore(
    id_or_url: &str,
) -> Result<(String, ExtensionManifestInfo), String> {
    let ext_id = extract_webstore_extension_id(id_or_url)
        .ok_or_else(|| "Invalid Chrome Web Store URL or 32-character extension ID".to_owned())?;

    let crx_url = format!(
        "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=134.0.6998.0&acceptformat=crx2,crx3&x=id%3D{ext_id}%26installsource%3Dondemand%26uc"
    );
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(30)))
        .build()
        .new_agent();
    let resp = agent
        .get(&crx_url)
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36")
        .call()
        .map_err(|e| format!("Failed to download CRX for {ext_id}: {e}"))?;

    let mut crx_bytes = Vec::new();
    use std::io::Read;
    resp.into_body()
        .into_reader()
        .take(64 * 1024 * 1024)
        .read_to_end(&mut crx_bytes)
        .map_err(|e| format!("Failed reading CRX response: {e}"))?;

    let zip_offset = parse_crx_zip_offset(&crx_bytes)?;
    let zip_slice = &crx_bytes[zip_offset..];

    let dest_dir = crate::storage::profile_data_dir()
        .join("extensions")
        .join(&ext_id);
    if dest_dir.exists() {
        let _ = std::fs::remove_dir_all(&dest_dir);
    }
    std::fs::create_dir_all(&dest_dir)
        .map_err(|e| format!("Failed to create {}: {e}", dest_dir.display()))?;

    let tmp_zip = std::env::temp_dir().join(format!("shizu-ext-{ext_id}.zip"));
    std::fs::write(&tmp_zip, zip_slice).map_err(|e| format!("Failed to write temp zip: {e}"))?;

    let unpack_res = unpack_zip_to_dir(&tmp_zip, &dest_dir);
    let _ = std::fs::remove_file(&tmp_zip);
    unpack_res?;

    let dest_str = dest_dir.to_string_lossy().into_owned();
    let info = read_extension_manifest(&dest_str);
    if !info.valid {
        let _ = std::fs::remove_dir_all(&dest_dir);
        return Err("Unpacked extension does not contain a valid manifest.json".to_owned());
    }
    if info.manifest_version < 3 {
        let _ = std::fs::remove_dir_all(&dest_dir);
        return Err(format!(
            "'{}' uses Manifest V{} (MV2). CEF 158 / Chrome 151+ only supports Manifest V3 (MV3) extensions.",
            info.name, info.manifest_version
        ));
    }

    Ok((dest_str, info))
}

fn unpack_zip_to_dir(zip_path: &std::path::Path, dest_dir: &std::path::Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = std::process::Command::new("unzip")
            .args(["-q", "-o", "--"])
            .arg(zip_path)
            .arg("-d")
            .arg(dest_dir)
            .output()
        {
            if out.status.success() {
                return Ok(());
            }
        }
        if let Ok(out) = std::process::Command::new("python3")
            .args(["-m", "zipfile", "-e"])
            .arg(zip_path)
            .arg(dest_dir)
            .output()
        {
            if out.status.success() {
                return Ok(());
            }
        }
        Err("Failed to unpack extension archive (requires `unzip` or `python3`)".to_owned())
    }
    #[cfg(target_os = "windows")]
    {
        let out = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Expand-Archive -LiteralPath $env:SHIZU_ZIP_PATH -DestinationPath $env:SHIZU_DEST_DIR -Force",
            ])
            .env("SHIZU_ZIP_PATH", zip_path)
            .env("SHIZU_DEST_DIR", dest_dir)
            .output()
            .map_err(|e| format!("Failed to invoke powershell Expand-Archive: {e}"))?;
        if out.status.success() {
            Ok(())
        } else {
            Err("PowerShell Expand-Archive failed".to_owned())
        }
    }
}

/// Opens a native folder picker for selecting an unpacked extension directory.
#[must_use]
pub fn pick_extension_folder_native() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--directory",
                "--title=Select Unpacked Extension Folder",
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        if let Ok(out) = std::process::Command::new("kdialog")
            .args(["--getexistingdirectory", "."])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Detects host CPU model name, logical core count, and nominal performance tier.
#[must_use]
pub fn host_cpu_info() -> (String, usize, &'static str) {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    let model = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split(':').nth(1))
                .map(|s| s.trim().to_owned())
        })
        .unwrap_or_else(|| "Unknown CPU".to_owned());
    let tier = if cores >= 12 {
        "Tier 4: ULTRA"
    } else if cores >= 8 {
        "Tier 3: HIGH"
    } else if cores >= 4 {
        "Tier 2: MID"
    } else {
        "Tier 1: LOW"
    };
    (model, cores, tier)
}

/// Per-site tracker/ad blocking mode used by the site shields popover.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackerBlockMode {
    Allow,
    #[default]
    Standard,
    Aggressive,
}

impl TrackerBlockMode {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Allow => "Allow",
            Self::Standard => "Standard",
            Self::Aggressive => "Aggressive",
        }
    }
}

/// Per-origin Shields overrides persisted inside `settings.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteShields {
    #[serde(default = "default_true_shield")]
    pub enabled: bool,
    #[serde(default)]
    pub trackers_mode: TrackerBlockMode,
    #[serde(default)]
    pub block_scripts: bool,
    /// Enforces request-level fingerprinting/beacon blocking (full Blink canvas/audio noise
    /// is not exposed by CEF 158's Alloy API).
    #[serde(default)]
    pub block_fingerprinting: bool,
    #[serde(default)]
    pub block_third_party_cookies: bool,
    #[serde(default)]
    pub forget_on_close: bool,
}

const fn default_true_shield() -> bool {
    true
}

impl Default for SiteShields {
    fn default() -> Self {
        Self {
            enabled: true,
            trackers_mode: TrackerBlockMode::Standard,
            block_scripts: false,
            block_fingerprinting: false,
            block_third_party_cookies: false,
            forget_on_close: false,
        }
    }
}

impl SiteShields {
    /// Returns `true` when every field matches the default configuration.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Persisted UI & browser settings (`settings.json`).
/// A user-placed chrome-only image sticker overlay (never enters the webpage area).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChromeSticker {
    pub path: String,
    /// Normalized center X position relative to the window (`0..=1000`).
    pub x_milli: u16,
    /// Normalized center Y position relative to the window (`0..=1000`).
    pub y_milli: u16,
    /// Rendered width in logical pixels (`24..=1200`).
    pub width_px: u16,
    /// Opacity percentage (`10..=100`).
    pub opacity_pct: u8,
    /// When set, pins the sticker center at a fixed pixel offset from the left or right edge
    /// (so resizing/tiling the window never makes the sticker drift).
    #[serde(default)]
    pub right_anchored: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_offset_px: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_offset_px: Option<i32>,
    /// Window width (logical px) when the sticker was last placed or resized,
    /// used for deterministic proportional scaling across restarts and tiling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ref_win_w: Option<u16>,
}

/// Network proxy routing mode for CEF.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProxyMode {
    #[default]
    System,
    Custom,
    Tor,
}

impl ProxyMode {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Custom => "Custom Proxy",
            Self::Tor => "Tor (127.0.0.1:9050)",
        }
    }
}

#[cfg_attr(not(any(feature = "cef", test)), allow(dead_code))]
pub const TOR_PROXY_ADDR: &str = "socks5://127.0.0.1:9050";

/// Normalizes a user-entered proxy string so CEF accepts host:port or full schemes.
#[cfg_attr(not(any(feature = "cef", test)), allow(dead_code))]
#[must_use]
pub fn normalize_proxy_address(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        format!("socks5://{trimmed}")
    }
}

/// Builds CEF command-line `(switch, value)` pairs for the active proxy mode.
/// Adds `host-resolver-rules` for SOCKS5/Tor so DNS queries do not leak locally.
#[cfg_attr(not(any(feature = "cef", test)), allow(dead_code))]
#[must_use]
pub fn format_proxy_cli_args(mode: ProxyMode, custom_addr: &str) -> Vec<(String, String)> {
    match mode {
        ProxyMode::System => Vec::new(),
        ProxyMode::Tor => vec![
            ("proxy-server".to_owned(), TOR_PROXY_ADDR.to_owned()),
            (
                "host-resolver-rules".to_owned(),
                "MAP * ~NOTFOUND , EXCLUDE 127.0.0.1".to_owned(),
            ),
        ],
        ProxyMode::Custom => {
            let norm = normalize_proxy_address(custom_addr);
            if norm.is_empty() {
                return Vec::new();
            }
            let mut args = vec![("proxy-server".to_owned(), norm.clone())];
            let lower = norm.to_ascii_lowercase();
            if lower.starts_with("socks5://") || lower.starts_with("socks5h://") {
                args.push((
                    "host-resolver-rules".to_owned(),
                    "MAP * ~NOTFOUND , EXCLUDE 127.0.0.1".to_owned(),
                ));
            }
            args
        }
    }
}

/// Fast non-fatal probe checking whether a local Tor SOCKS5 daemon is listening on `127.0.0.1:9050`.
#[must_use]
pub fn is_tor_daemon_listening() -> bool {
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;
    let addr = SocketAddr::from(([127, 0, 0, 1], 9050));
    TcpStream::connect_timeout(&addr, Duration::from_millis(180)).is_ok()
}

fn default_ui_scale() -> f32 {
    1.0
}

/// Clamps global UI scale factor to `0.75..=2.0`, falling back to `1.0` for non-finite values.
#[must_use]
pub fn clamp_ui_scale(scale: f32) -> f32 {
    if scale.is_finite() {
        scale.clamp(0.75, 2.0)
    } else {
        1.0
    }
}

fn default_window_width() -> u32 {
    1280
}

fn default_window_height() -> u32 {
    800
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub theme: ThemeMode,
    pub accent: AccentPreset,
    pub custom_accent_hex: String,
    pub gradient_theme: GradientTheme,
    pub adaptive_gradient: bool,
    pub custom_gradient: CustomGradient,
    #[serde(default)]
    pub stickers: Vec<ChromeSticker>,
    pub new_tab_bg_path: String,
    pub new_tab_bg_dim: u8,
    pub custom_theme_path: String,
    pub onboarding_completed: bool,
    #[serde(default = "default_true_flag")]
    pub auto_update: bool,
    pub tab_layout: TabLayout,
    pub startup_behavior: StartupBehavior,
    pub startup_url: String,
    pub show_bookmarks_bar: bool,
    pub bookmarks_bar_mode: BookmarksBarMode,
    pub show_home_button: bool,
    #[serde(default = "default_true_flag")]
    pub show_sidebar_button: bool,
    pub autocomplete_enabled: bool,
    pub autocomplete_history: bool,
    pub autocomplete_bookmarks: bool,
    pub autocomplete_open_tabs: bool,
    pub always_show_full_urls: bool,
    pub wide_address_bar: bool,
    pub default_zoom_percent: i32,
    pub compact_mode: bool,
    pub window_blur: bool,
    #[serde(default = "default_rounding_scale_px")]
    pub rounding_scale_px: u8,
    #[serde(default = "default_chrome_opacity_pct")]
    pub chrome_opacity_pct: u8,
    #[serde(default)]
    pub ui_font_family: UiFontFamily,
    #[serde(default = "default_ui_font_size_px")]
    pub ui_font_size_px: u8,
    #[serde(default = "default_ui_scale")]
    pub ui_scale: f32,
    #[serde(default)]
    pub ui_density: UiDensity,
    pub window_controls_position: WindowControlsPosition,
    pub window_controls_style: WindowControlsStyle,
    pub search_engine: SearchEngine,
    pub custom_search_url: String,
    pub search_suggestions: bool,
    pub preferred_language: String,
    pub lru_max_live_tabs: usize,
    pub memory_saver_enabled: bool,
    pub memory_saver_mode: MemorySaverMode,
    pub preload_pages: bool,
    pub cpu_perf_tier_override: CpuPerfTierOverride,
    pub auto_discard_minutes: u32,
    pub restore_session: bool,
    pub sidebar_collapsed: bool,
    pub sidebar_width_px: u16,
    #[serde(default)]
    pub layout_locked: bool,
    #[serde(default)]
    pub window_maximized: bool,
    #[serde(default)]
    pub window_fullscreen: bool,
    #[serde(default = "default_window_width")]
    pub window_width: u32,
    #[serde(default = "default_window_height")]
    pub window_height: u32,
    pub adblock_enabled: bool,
    pub cosmetic_filtering: bool,
    pub do_not_track: bool,
    pub https_first: bool,
    pub strict_site_isolation: bool,
    pub custom_download_dir: String,
    pub ask_where_to_save: bool,
    #[serde(default = "default_true_flag")]
    pub parallel_downloads: bool,
    #[serde(default)]
    pub proxy_mode: ProxyMode,
    #[serde(default)]
    pub proxy_address: String,
    pub hardware_accel: bool,
    pub experimental_webgpu: bool,
    pub ozone_platform: OzonePlatform,
    pub background_throttling: bool,
    pub unpacked_extensions: Vec<String>,
    pub pinned_extensions: Vec<String>,
    pub disabled_extensions: Vec<String>,
    pub site_permissions: HashMap<String, HashMap<String, PermissionDecision>>,
    #[serde(default)]
    pub site_shields: HashMap<String, SiteShields>,
    #[serde(default)]
    pub shields_advanced_expanded: bool,
    pub site_zoom: HashMap<String, i32>,
    #[serde(default)]
    pub custom_adblock_rules: Vec<String>,
    #[serde(default)]
    pub adblock_extra_lists: Vec<String>,
    #[serde(default)]
    pub vault_auto_lock_minutes: u32,
    #[serde(default)]
    pub installed_mods: Vec<String>,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::PureBlack,
            accent: AccentPreset::Blue,
            custom_accent_hex: String::from("#5E9BFF"),
            gradient_theme: GradientTheme::NordFrost,
            adaptive_gradient: false,
            custom_gradient: CustomGradient::default(),
            stickers: Vec::new(),
            new_tab_bg_path: String::new(),
            new_tab_bg_dim: 35,
            custom_theme_path: String::new(),
            onboarding_completed: false,
            auto_update: true,
            tab_layout: TabLayout::TopbarWithVerticalTabs,
            startup_behavior: StartupBehavior::RestoreSession,
            startup_url: String::new(),
            show_bookmarks_bar: false,
            bookmarks_bar_mode: BookmarksBarMode::Never,
            show_home_button: false,
            show_sidebar_button: true,
            autocomplete_enabled: true,
            autocomplete_history: true,
            autocomplete_bookmarks: true,
            autocomplete_open_tabs: true,
            always_show_full_urls: false,
            wide_address_bar: false,
            default_zoom_percent: 100,
            compact_mode: false,
            window_blur: true,
            rounding_scale_px: 8,
            chrome_opacity_pct: 94,
            ui_font_family: UiFontFamily::SystemDefault,
            ui_font_size_px: 13,
            ui_scale: 1.0,
            ui_density: UiDensity::Normal,
            window_controls_position: WindowControlsPosition::Right,
            window_controls_style: WindowControlsStyle::Standard,
            search_engine: SearchEngine::DuckDuckGo,
            custom_search_url: String::from("https://duckduckgo.com/?q={q}"),
            search_suggestions: true,
            preferred_language: String::from("en-US,en;q=0.9"),
            lru_max_live_tabs: 6,
            memory_saver_enabled: true,
            memory_saver_mode: MemorySaverMode::Balanced,
            preload_pages: false,
            cpu_perf_tier_override: CpuPerfTierOverride::Auto,
            auto_discard_minutes: 30,
            restore_session: true,
            sidebar_collapsed: false,
            sidebar_width_px: 224,
            layout_locked: false,
            window_maximized: false,
            window_fullscreen: false,
            window_width: 1280,
            window_height: 800,
            adblock_enabled: true,
            cosmetic_filtering: true,
            do_not_track: false,
            https_first: false,
            strict_site_isolation: false,
            custom_download_dir: String::new(),
            ask_where_to_save: false,
            parallel_downloads: true,
            proxy_mode: ProxyMode::System,
            proxy_address: String::new(),
            hardware_accel: true,
            experimental_webgpu: true,
            ozone_platform: OzonePlatform::Auto,
            background_throttling: true,
            unpacked_extensions: Vec::new(),
            pinned_extensions: Vec::new(),
            disabled_extensions: Vec::new(),
            site_permissions: HashMap::new(),
            site_shields: HashMap::new(),
            shields_advanced_expanded: false,
            site_zoom: HashMap::new(),
            custom_adblock_rules: Vec::new(),
            adblock_extra_lists: Vec::new(),
            vault_auto_lock_minutes: 15,
            installed_mods: Vec::new(),
        }
    }
}

impl UiConfig {
    /// Returns the effective Shields settings for `host`, falling back to defaults.
    #[must_use]
    pub fn shields_for_host(&self, host: &str) -> SiteShields {
        let key = host.trim().to_ascii_lowercase();
        self.site_shields.get(&key).cloned().unwrap_or_default()
    }

    /// Updates per-host Shields overrides, pruning entries that return to defaults.
    pub fn set_shields_for_host(&mut self, host: &str, shields: SiteShields) {
        let key = host.trim().to_ascii_lowercase();
        if key.is_empty() {
            return;
        }
        if shields.is_default() {
            self.site_shields.remove(&key);
        } else {
            self.site_shields.insert(key, shields);
        }
    }
    /// Clamps appearance customization fields into safe display bounds.
    #[allow(dead_code)]
    pub fn clamp_appearance(&mut self) {
        self.rounding_scale_px = self.rounding_scale_px.clamp(0, 16);
        self.chrome_opacity_pct = self.chrome_opacity_pct.clamp(50, 100);
        self.ui_font_size_px = self.ui_font_size_px.clamp(11, 16);
    }

    /// Resets appearance customization sliders/pickers back to defaults.
    pub fn reset_appearance_defaults(&mut self) {
        self.rounding_scale_px = default_rounding_scale_px();
        self.chrome_opacity_pct = default_chrome_opacity_pct();
        self.ui_font_family = UiFontFamily::SystemDefault;
        self.ui_font_size_px = default_ui_font_size_px();
        self.ui_density = UiDensity::Normal;
        self.accent = AccentPreset::Blue;
        self.custom_accent_hex = String::from("#5E9BFF");
        self.compact_mode = false;
        self.window_blur = true;
    }

    /// Looks up a persisted permission decision for `origin` and `perm_key`.
    #[cfg_attr(not(feature = "cef"), allow(dead_code))]
    #[must_use]
    pub fn get_site_permission(&self, origin: &str, perm_key: &str) -> Option<PermissionDecision> {
        self.site_permissions
            .get(origin)
            .and_then(|m| m.get(perm_key).copied())
    }

    /// Saves a per-origin permission decision.
    pub fn set_site_permission(
        &mut self,
        origin: &str,
        perm_key: &str,
        decision: PermissionDecision,
    ) {
        if origin.is_empty() || perm_key.is_empty() {
            return;
        }
        self.site_permissions
            .entry(origin.to_owned())
            .or_default()
            .insert(perm_key.to_owned(), decision);
    }

    /// Removes a specific permission entry for `origin`.
    pub fn revoke_site_permission(&mut self, origin: &str, perm_key: &str) {
        if let Some(map) = self.site_permissions.get_mut(origin) {
            map.remove(perm_key);
            if map.is_empty() {
                self.site_permissions.remove(origin);
            }
        }
    }

    /// Returns whether the bookmarks bar should be rendered for the current tab state.
    #[must_use]
    pub fn is_bookmarks_bar_visible(&self, is_new_tab: bool) -> bool {
        match self.bookmarks_bar_mode {
            BookmarksBarMode::Always => true,
            BookmarksBarMode::NewTabOnly => is_new_tab,
            BookmarksBarMode::Never => self.show_bookmarks_bar,
        }
    }
    /// Returns the effective zoom percentage for `host`, falling back to `default_zoom_percent`.
    #[must_use]
    pub fn zoom_for_host(&self, host: &str) -> i32 {
        if !host.is_empty() {
            if let Some(&z) = self.site_zoom.get(host) {
                return z.clamp(25, 300);
            }
        }
        self.default_zoom_percent.clamp(25, 300)
    }

    /// Sets per-host zoom percentage (removes override if equal to `default_zoom_percent`).
    pub fn set_zoom_for_host(&mut self, host: &str, percent: i32) {
        let clamped = percent.clamp(25, 300);
        if host.is_empty() {
            return;
        }
        if clamped == self.default_zoom_percent {
            self.site_zoom.remove(host);
        } else {
            self.site_zoom.insert(host.to_owned(), clamped);
        }
    }

    /// Converts a zoom percentage (e.g. `100`, `125`) to CEF's logarithmic `zoom_level` (`1.2^level = pct/100`).
    #[allow(dead_code)]
    #[must_use]
    pub fn percent_to_cef_zoom(percent: i32) -> f64 {
        let ratio = (percent.clamp(25, 300) as f64) / 100.0;
        ratio.log(1.2)
    }
}

/// Loads `UiConfig` from `path`, falling back cleanly to defaults if missing or invalid JSON.
#[must_use]
pub fn load_settings_from(path: &Path) -> UiConfig {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return UiConfig::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

/// Persists `UiConfig` as pretty JSON to `path`.
pub fn save_settings_to(path: &Path, config: &UiConfig) {
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    if let Ok(json) = serde_json::to_string(config) {
        let _ = std::fs::write(path, json);
    }
}

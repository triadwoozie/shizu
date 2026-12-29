//! Persistent user profile data (bookmarks, high score, session history/downloads, profiles).

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// A saved bookmark entry persisted to `bookmarks.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
    #[serde(default = "default_pinned_to_bar")]
    pub pinned_to_bar: bool,
    #[serde(default)]
    pub icon_only: bool,
}

const fn default_pinned_to_bar() -> bool {
    true
}

/// Strips leading unread notification counters like `(2) Instagram` -> `Instagram`.
#[must_use]
pub fn sanitize_bookmark_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(after_open) = trimmed.strip_prefix('(') {
        if let Some(close_idx) = after_open.find(')') {
            let inside = &after_open[..close_idx];
            if !inside.is_empty() && inside.bytes().all(|b| b.is_ascii_digit()) {
                let rest = after_open[close_idx + 1..].trim_start();
                if !rest.is_empty() {
                    return rest.to_owned();
                }
            }
        }
    }
    trimmed.to_owned()
}

/// A browsing history entry persisted to `history.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub timestamp_unix: u64,
}

/// Download lifecycle status.
#[allow(dead_code)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadState {
    InProgress,
    Completed,
    Canceled,
}

/// A session download entry tracked from `cef::DownloadHandler` and persisted to `downloads.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadEntry {
    pub id: u32,
    pub filename: String,
    pub url: String,
    pub path: PathBuf,
    pub received_bytes: i64,
    pub total_bytes: i64,
    pub speed_bps: i64,
    pub is_paused: bool,
    pub state: DownloadState,
    #[serde(default)]
    pub timestamp_unix: u64,
}

impl DownloadEntry {
    #[allow(dead_code)]
    #[must_use]
    pub fn percent(&self) -> f32 {
        if self.total_bytes <= 0 {
            0.0
        } else {
            ((self.received_bytes as f32 / self.total_bytes as f32) * 100.0).clamp(0.0, 100.0)
        }
    }

    /// Returns true if a completed download's file is no longer present on disk.
    #[must_use]
    pub fn is_deleted(&self) -> bool {
        self.state == DownloadState::Completed
            && !self.path.as_os_str().is_empty()
            && !self.path.exists()
    }
}

/// Current UNIX timestamp in seconds.
#[must_use]
pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Formats a UNIX timestamp into a human-readable date header (e.g. `"December 25, 2026"`).
#[must_use]
pub fn format_date_header(unix_secs: u64) -> String {
    if unix_secs == 0 {
        return "Recent".to_owned();
    }
    let days = (unix_secs / 86_400) as i64;
    // Howard Hinnant's civil_from_days algorithm (Gregorian calendar).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    let month_name = match m {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "Unknown",
    };
    format!("{month_name} {d}, {year}")
}

/// Formats a UNIX timestamp into `"Today - Friday, December 25, 2026"` or `"Wednesday, December 23, 2026"`.
#[must_use]
pub fn format_history_date_header(unix_secs: u64) -> String {
    if unix_secs == 0 {
        return "Recent".to_owned();
    }
    let days = (unix_secs / 86_400) as i64;
    let today_days = (now_unix_secs() / 86_400) as i64;
    // 1970-01-01 was Thursday (4 with Sun=0)
    let weekday = match (days + 4).rem_euclid(7) {
        0 => "Sunday",
        1 => "Monday",
        2 => "Tuesday",
        3 => "Wednesday",
        4 => "Thursday",
        5 => "Friday",
        _ => "Saturday",
    };
    let date_part = format_date_header(unix_secs);
    if days == today_days {
        format!("Today - {weekday}, {date_part}")
    } else if days + 1 == today_days {
        format!("Yesterday - {weekday}, {date_part}")
    } else {
        format!("{weekday}, {date_part}")
    }
}

/// Formats the time-of-day portion of a UNIX timestamp as `"6:36 PM"` (UTC-relative if no TZ crate).
#[must_use]
pub fn format_time_12h(unix_secs: u64) -> String {
    if unix_secs == 0 {
        return String::new();
    }
    let secs_in_day = unix_secs % 86_400;
    let hour24 = secs_in_day / 3_600;
    let min = (secs_in_day % 3_600) / 60;
    let (hour12, suffix) = match hour24 {
        0 => (12, "AM"),
        1..=11 => (hour24, "AM"),
        12 => (12, "PM"),
        _ => (hour24 - 12, "PM"),
    };
    format!("{hour12}:{min:02} {suffix}")
}

/// Loads persisted history entries from `<profile_data_dir>/history.json`.
#[must_use]
pub fn load_history() -> Vec<HistoryEntry> {
    let path = profile_data_dir().join("history.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

/// Persists history entries (capped at the most recent 1000) to `<profile_data_dir>/history.json`.
pub fn save_history(history: &[HistoryEntry]) {
    let dir = profile_data_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let slice = if history.len() > 1000 {
        &history[history.len() - 1000..]
    } else {
        history
    };
    if let Ok(json) = serde_json::to_string(slice) {
        let _ = std::fs::write(dir.join("history.json"), json);
    }
}

/// A browser profile entry stored in `profiles.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
    #[serde(default = "default_profile_color")]
    pub color_hex: String,
}

fn default_profile_color() -> String {
    "#5E9BFF".to_owned()
}

/// Registry of browser profiles stored at `<base_data_dir>/profiles.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRegistry {
    pub active_profile_id: String,
    pub profiles: Vec<ProfileInfo>,
}

impl Default for ProfileRegistry {
    fn default() -> Self {
        Self {
            active_profile_id: "default".to_owned(),
            profiles: vec![ProfileInfo {
                id: "default".to_owned(),
                name: "Default".to_owned(),
                color_hex: default_profile_color(),
            }],
        }
    }
}

/// Palette swatches offered when creating a profile.
pub const PROFILE_COLOR_SWATCHES: &[&str] = &[
    "#5E9BFF", // Blue
    "#FF9A1F", // Amber
    "#F06A8A", // Rose
    "#52C48A", // Mint
    "#B07CFF", // Violet
    "#E6A85C", // Warm Gold
];

static ACTIVE_PROFILE_ID: OnceLock<String> = OnceLock::new();

/// Resolves the platform Downloads directory (`$XDG_DOWNLOAD_DIR`, `$HOME/Downloads`, or `%USERPROFILE%\Downloads`).
#[allow(dead_code)]
#[must_use]
pub fn downloads_dir() -> PathBuf {
    static CACHE: OnceLock<PathBuf> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            if let Some(xdg) = std::env::var_os("XDG_DOWNLOAD_DIR").filter(|v| !v.is_empty()) {
                return PathBuf::from(xdg);
            }
            if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                return PathBuf::from(home).join("Downloads");
            }
            if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
                return PathBuf::from(profile).join("Downloads");
            }
            std::env::temp_dir()
        })
        .clone()
}

/// Generates a non-colliding file path inside `dir` (e.g. `file (1).zip`).
#[allow(dead_code)]
#[must_use]
pub fn unique_download_path(dir: &std::path::Path, suggested_name: &str) -> PathBuf {
    let clean_name = std::path::Path::new(suggested_name)
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("download.bin");
    let candidate = dir.join(clean_name);
    if !candidate.exists() {
        return candidate;
    }

    let p = std::path::Path::new(clean_name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("download");
    let ext = p.extension().and_then(|e| e.to_str());
    for i in 1..10_000 {
        let name = match ext {
            Some(e) => format!("{stem} ({i}).{e}"),
            None => format!("{stem} ({i})"),
        };
        let next = dir.join(name);
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{stem}-overflow"))
}

/// Base profile directory (`$XDG_DATA_HOME/browser-profile` on Linux,
/// `~/Library/Application Support/browser-profile` on macOS,
/// `%LOCALAPPDATA%\browser-profile` on Windows).
#[must_use]
pub fn base_profile_data_dir() -> PathBuf {
    static CACHE: OnceLock<PathBuf> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            #[cfg(target_os = "macos")]
            if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("browser-profile");
            }
            if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
                return PathBuf::from(xdg).join("browser-profile");
            }
            if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                return PathBuf::from(home).join(".local/share/browser-profile");
            }
            if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
                return PathBuf::from(local).join("browser-profile");
            }
            std::env::temp_dir().join("browser-profile")
        })
        .clone()
}

/// Base CEF cache directory (`$XDG_DATA_HOME/browser-cef-profile` on Linux,
/// `~/Library/Caches/browser-cef-profile` on macOS,
/// `%LOCALAPPDATA%\browser-cef-profile` on Windows).
#[must_use]
pub fn base_cef_profile_dir() -> PathBuf {
    static CACHE: OnceLock<PathBuf> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            #[cfg(target_os = "macos")]
            if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Caches")
                    .join("browser-cef-profile");
            }
            if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
                return PathBuf::from(xdg).join("browser-cef-profile");
            }
            if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
                return PathBuf::from(home).join(".local/share/browser-cef-profile");
            }
            if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
                return PathBuf::from(local).join("browser-cef-profile");
            }
            std::env::temp_dir().join("browser-cef-profile")
        })
        .clone()
}

/// Loads the profile registry from `<base_profile_data_dir>/profiles.json`.
#[must_use]
pub fn load_profiles() -> ProfileRegistry {
    let path = base_profile_data_dir().join("profiles.json");
    let mut reg: ProfileRegistry = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if reg.profiles.is_empty() {
        reg = ProfileRegistry::default();
    }
    if !reg.profiles.iter().any(|p| p.id == reg.active_profile_id) {
        reg.active_profile_id = reg.profiles[0].id.clone();
    }
    reg
}

/// Persists the profile registry to `<base_profile_data_dir>/profiles.json`.
pub fn save_profiles(registry: &ProfileRegistry) {
    let dir = base_profile_data_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(registry) {
        let _ = std::fs::write(dir.join("profiles.json"), json);
    }
}

/// Returns the active profile ID locked for this process lifetime.
#[must_use]
pub fn active_profile_id() -> &'static str {
    ACTIVE_PROFILE_ID.get_or_init(|| load_profiles().active_profile_id)
}

/// Generates a filesystem-safe unique profile ID from a display name.
#[must_use]
pub fn sanitize_profile_id(name: &str, existing: &[ProfileInfo]) -> String {
    let base: String = name
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_owned();
    let base = if base.is_empty() {
        "profile".to_owned()
    } else {
        base.chars().take(32).collect()
    };
    if !existing.iter().any(|p| p.id == base) {
        return base;
    }
    for i in 2..1000 {
        let candidate = format!("{base}-{i}");
        if !existing.iter().any(|p| p.id == candidate) {
            return candidate;
        }
    }
    format!("{base}-{}", now_unix_secs())
}

/// Returns the data directory for the active profile.
/// The `"default"` profile stays at `base_profile_data_dir()` to preserve existing user data.
#[must_use]
pub fn profile_data_dir() -> PathBuf {
    let id = active_profile_id();
    if id == "default" {
        base_profile_data_dir()
    } else {
        base_profile_data_dir().join("profiles").join(id)
    }
}

/// Returns the CEF cache directory for the active profile.
/// The `"default"` profile stays at `base_cef_profile_dir()` to preserve existing cookies/logins.
#[allow(dead_code)]
#[must_use]
pub fn cef_profile_dir() -> PathBuf {
    let id = active_profile_id();
    if id == "default" {
        base_cef_profile_dir()
    } else {
        let base = base_cef_profile_dir();
        let parent = base.parent().unwrap_or_else(|| std::path::Path::new("."));
        parent.join(format!("browser-cef-profile-{id}"))
    }
}

/// Parses a `#RRGGBB` hex string into an `egui::Color32`.
#[must_use]
pub fn parse_hex_color(hex: &str) -> egui::Color32 {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&h[0..2], 16),
            u8::from_str_radix(&h[2..4], 16),
            u8::from_str_radix(&h[4..6], 16),
        ) {
            return egui::Color32::from_rgb(r, g, b);
        }
    }
    egui::Color32::from_rgb(0x5E, 0x9B, 0xFF)
}

/// Loads downloads history from `<profile_data_dir>/downloads.json`.
#[must_use]
pub fn load_downloads() -> Vec<DownloadEntry> {
    let path = profile_data_dir().join("downloads.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries: Vec<DownloadEntry> = serde_json::from_str(&raw).unwrap_or_default();
    // Any transfer that was still in progress when the app exited becomes canceled.
    for entry in &mut entries {
        if entry.state == DownloadState::InProgress {
            entry.state = DownloadState::Canceled;
            entry.is_paused = false;
            entry.speed_bps = 0;
        }
    }
    entries
}

/// Persists downloads history to `<profile_data_dir>/downloads.json`.
pub fn save_downloads(downloads: &[DownloadEntry]) {
    let dir = profile_data_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(downloads) {
        let _ = std::fs::write(dir.join("downloads.json"), json);
    }
}

/// Loads `UiConfig` from `$XDG_DATA_HOME/browser-profile/settings.json`.
#[must_use]
pub fn load_settings() -> crate::config::UiConfig {
    crate::config::load_settings_from(&profile_data_dir().join("settings.json"))
}

/// Saves `UiConfig` to `$XDG_DATA_HOME/browser-profile/settings.json`.
pub fn save_settings(config: &crate::config::UiConfig) {
    crate::config::save_settings_to(&profile_data_dir().join("settings.json"), config);
}

#[must_use]
pub fn load_bookmarks() -> Vec<Bookmark> {
    let path = profile_data_dir().join("bookmarks.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_bookmarks(bookmarks: &[Bookmark]) {
    let dir = profile_data_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(bookmarks) {
        let _ = std::fs::write(dir.join("bookmarks.json"), json);
    }
}

#[must_use]
pub fn load_high_score() -> u32 {
    let path = profile_data_dir().join("invaders_highscore.txt");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// A saved tab in `session.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionTab {
    pub title: String,
    pub url: String,
    pub protected: bool,
}

/// A saved workspace in `session.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionWorkspace {
    pub name: String,
    pub tabs: Vec<SessionTab>,
    pub active_tab_index: Option<usize>,
    #[serde(default)]
    pub exempt_from_discard: bool,
}

/// A saved Essential slot in `session.json`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionEssential {
    pub index: usize,
    pub title: String,
    pub url: String,
}

/// Persistent browser session snapshot (`session.json`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionSnapshot {
    pub workspaces: Vec<SessionWorkspace>,
    pub active_workspace_index: usize,
    pub essentials: Vec<SessionEssential>,
    pub restore_on_startup: bool,
}

#[must_use]
pub fn load_session() -> Option<SessionSnapshot> {
    let path = profile_data_dir().join("session.json");
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn save_session(snapshot: &SessionSnapshot) {
    let dir = profile_data_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(json) = serde_json::to_string_pretty(snapshot) {
        let _ = std::fs::write(dir.join("session.json"), json);
    }
}

/// Exports a `SessionSnapshot` as portable pretty-printed JSON to `path`.
#[allow(dead_code)]
pub fn export_session_to_path(
    path: &std::path::Path,
    snapshot: &SessionSnapshot,
) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    }
    let json =
        serde_json::to_string_pretty(snapshot).map_err(|e| format!("serialize failed: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("write failed: {e}"))
}

/// Imports a `SessionSnapshot` from a portable JSON file at `path`.
#[allow(dead_code)]
pub fn import_session_from_path(path: &std::path::Path) -> Result<SessionSnapshot, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("read failed: {e}"))?;
    serde_json::from_str(&raw).map_err(|e| format!("parse failed: {e}"))
}

pub fn save_high_score(score: u32) {
    let dir = profile_data_dir();
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let _ = std::fs::write(dir.join("invaders_highscore.txt"), score.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_header_formats_known_timestamps() {
        assert_eq!(format_date_header(0), "Recent");
        // 2026-11-14 12:00:00 UTC
        assert_eq!(format_date_header(1_794_657_600), "November 14, 2026");
        // 2026-10-19 00:00:00 UTC
        assert_eq!(format_date_header(1_792_368_000), "October 19, 2026");
    }

    #[test]
    fn sanitize_profile_id_deduplicates_and_cleans() {
        let existing = vec![
            ProfileInfo {
                id: "work".to_owned(),
                name: "Work".to_owned(),
                color_hex: "#5E9BFF".to_owned(),
            },
            ProfileInfo {
                id: "work-2".to_owned(),
                name: "Work 2".to_owned(),
                color_hex: "#FF9A1F".to_owned(),
            },
        ];
        assert_eq!(sanitize_profile_id("Work", &existing), "work-3");
        assert_eq!(sanitize_profile_id("My Profile!", &existing), "my-profile");
        assert_eq!(sanitize_profile_id("   ", &existing), "profile");
    }

    #[test]
    fn parse_hex_color_parses_rgb_and_falls_back() {
        assert_eq!(
            parse_hex_color("#FF9A1F"),
            egui::Color32::from_rgb(0xFF, 0x9A, 0x1F)
        );
        assert_eq!(
            parse_hex_color("invalid"),
            egui::Color32::from_rgb(0x5E, 0x9B, 0xFF)
        );
    }
}

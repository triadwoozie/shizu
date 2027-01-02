//! Direct browser data importer for Firefox/Gecko (Firefox, Zen, LibreWolf) and
//! Chromium-family (Helium, Chrome, Chromium, Brave, Vivaldi) profiles.
//!
//! All reads are strictly non-destructive: SQLite databases (plus `-wal`/`-shm`
//! sidecars) are copied to a temporary directory before querying and cleaned up
//! immediately afterwards. OS-keyring / NSS encrypted entries are detected and
//! reported cleanly without corrupting data or crashing.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::storage::{Bookmark, HistoryEntry, SavedCredential};

const WEBKIT_EPOCH_DIFF_SECS: i64 = 11_644_473_600;
const MOZL4_MAGIC: &[u8; 8] = b"mozLz40\0";
const MAX_IMPORT_HISTORY: usize = 5_000;
const MAX_IMPORT_TABS: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BrowserKind {
    Chromium,
    Firefox,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserProfile {
    pub browser_name: String,
    pub profile_name: String,
    pub kind: BrowserKind,
    pub path: PathBuf,
}

impl BrowserProfile {
    #[must_use]
    pub fn display_label(&self) -> String {
        if self.profile_name.is_empty() {
            self.browser_name.clone()
        } else {
            format!("{} — {}", self.browser_name, self.profile_name)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ImportOptions {
    pub bookmarks: bool,
    pub history: bool,
    pub tabs: bool,
    pub cookies: bool,
    pub passwords: bool,
}

impl Default for ImportOptions {
    fn default() -> Self {
        Self {
            bookmarks: true,
            history: true,
            tabs: true,
            cookies: true,
            passwords: true,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImportedTab {
    pub url: String,
    pub title: String,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct ImportedCookie {
    pub host: String,
    pub name: String,
    pub value: String,
    pub path: String,
    pub secure: bool,
    pub http_only: bool,
    pub expires_unix: Option<i64>,
    pub same_site: i32,
}

#[derive(Clone, Debug, Default)]
pub struct ImportBundle {
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<HistoryEntry>,
    pub tabs: Vec<ImportedTab>,
    pub cookies: Vec<ImportedCookie>,
    pub cookies_encrypted: usize,
    pub credentials: Vec<SavedCredential>,
    pub credentials_encrypted: usize,
    pub warnings: Vec<String>,
}

impl ImportBundle {
    #[must_use]
    pub fn summary_line(&self, cookies_applied: Option<usize>) -> String {
        let mut parts = Vec::new();
        if !self.bookmarks.is_empty() {
            parts.push(format!("{} bookmarks", self.bookmarks.len()));
        }
        if !self.history.is_empty() {
            parts.push(format!("{} history", self.history.len()));
        }
        if !self.tabs.is_empty() {
            parts.push(format!("{} tabs", self.tabs.len()));
        }
        let cookie_count = cookies_applied.unwrap_or(self.cookies.len());
        if cookie_count > 0 || self.cookies_encrypted > 0 {
            if self.cookies_encrypted > 0 {
                parts.push(format!(
                    "{cookie_count} cookies ({} keyring-encrypted)",
                    self.cookies_encrypted
                ));
            } else {
                parts.push(format!("{cookie_count} cookies"));
            }
        }
        if !self.credentials.is_empty() || self.credentials_encrypted > 0 {
            if self.credentials_encrypted > 0 {
                parts.push(format!(
                    "{} logins ({} encrypted)",
                    self.credentials.len(),
                    self.credentials_encrypted
                ));
            } else {
                parts.push(format!("{} logins", self.credentials.len()));
            }
        }
        if parts.is_empty() {
            "Nothing new found to import.".to_owned()
        } else {
            format!("Imported: {}.", parts.join(", "))
        }
    }
}

/// RAII temp directory for copied SQLite files so nothing is left behind on disk.
struct TempDbDir {
    path: PathBuf,
}

impl TempDbDir {
    fn new() -> Result<Self, String> {
        let pid = std::process::id();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!("shizu-import-{pid}-{nanos}"));
        std::fs::create_dir_all(&path).map_err(|e| format!("failed to create temp dir: {e}"))?;
        Ok(Self { path })
    }

    fn copy_sqlite(&self, src: &Path, dst_name: &str) -> Result<PathBuf, String> {
        let dst = self.path.join(dst_name);
        std::fs::copy(src, &dst).map_err(|e| format!("failed to copy {}: {e}", src.display()))?;
        for ext in ["-wal", "-shm"] {
            let sidecar = PathBuf::from(format!("{}{ext}", src.display()));
            if sidecar.exists() {
                let dst_sidecar = PathBuf::from(format!("{}{ext}", dst.display()));
                let _ = std::fs::copy(&sidecar, &dst_sidecar);
            }
        }
        Ok(dst)
    }
}

impl Drop for TempDbDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Discovers installed Chromium-family and Firefox/Gecko-family profiles on the local machine.
#[must_use]
pub fn detect_browser_profiles() -> Vec<BrowserProfile> {
    let mut out = Vec::new();
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return out;
    };
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));

    // Chromium-family browsers
    let chromium_roots = [
        ("Helium", config_dir.join("net.imput.helium")),
        ("Google Chrome", config_dir.join("google-chrome")),
        ("Chromium", config_dir.join("chromium")),
        ("Brave", config_dir.join("BraveSoftware/Brave-Browser")),
        ("Vivaldi", config_dir.join("vivaldi")),
    ];
    for (name, root) in chromium_roots {
        if !root.is_dir() {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut profiles = Vec::new();
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let fname = entry.file_name().to_string_lossy().to_string();
            if fname != "Default" && !fname.starts_with("Profile ") {
                continue;
            }
            let has_data = ["Bookmarks", "History", "Cookies", "Login Data", "Sessions"]
                .iter()
                .any(|f| p.join(f).exists());
            if has_data {
                profiles.push(BrowserProfile {
                    browser_name: name.to_owned(),
                    profile_name: fname,
                    kind: BrowserKind::Chromium,
                    path: p,
                });
            }
        }
        profiles.sort_by(|a, b| a.profile_name.cmp(&b.profile_name));
        out.extend(profiles);
    }

    // Firefox / Gecko-family browsers (includes Fedora/XDG ~/.config/mozilla/firefox)
    let gecko_roots = [
        ("Zen", config_dir.join("zen")),
        ("Firefox", config_dir.join("mozilla/firefox")),
        ("Firefox", home.join(".mozilla/firefox")),
        ("LibreWolf", home.join(".librewolf")),
    ];
    for (name, root) in gecko_roots {
        let ini = root.join("profiles.ini");
        if ini.is_file() {
            out.extend(parse_firefox_profiles_ini(name, &root, &ini));
        }
    }

    out
}

fn parse_firefox_profiles_ini(
    browser_name: &str,
    root: &Path,
    ini_path: &Path,
) -> Vec<BrowserProfile> {
    let Ok(raw) = std::fs::read_to_string(ini_path) else {
        return Vec::new();
    };
    let mut profiles = Vec::new();
    let mut in_profile = false;
    let mut cur_name = String::new();
    let mut cur_path = String::new();
    let mut is_relative = true;

    let flush = |profiles: &mut Vec<BrowserProfile>, name: &str, path: &str, rel: bool| {
        if path.is_empty() {
            return;
        }
        let full = if rel {
            root.join(path)
        } else {
            PathBuf::from(path)
        };
        if !full.is_dir() {
            return;
        }
        let has_data = [
            "places.sqlite",
            "cookies.sqlite",
            "logins.json",
            "sessionstore-backups",
        ]
        .iter()
        .any(|f| full.join(f).exists());
        if has_data {
            profiles.push(BrowserProfile {
                browser_name: browser_name.to_owned(),
                profile_name: name.to_owned(),
                kind: BrowserKind::Firefox,
                path: full,
            });
        }
    };

    for line in raw.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            if in_profile {
                flush(&mut profiles, &cur_name, &cur_path, is_relative);
            }
            in_profile = line.starts_with("[Profile");
            cur_name.clear();
            cur_path.clear();
            is_relative = true;
            continue;
        }
        if !in_profile {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            match k.trim() {
                "Name" => cur_name = v.trim().to_owned(),
                "Path" => cur_path = v.trim().to_owned(),
                "IsRelative" => is_relative = v.trim() != "0",
                _ => {}
            }
        }
    }
    if in_profile {
        flush(&mut profiles, &cur_name, &cur_path, is_relative);
    }
    profiles
}

/// Reads selected data types from `profile` without modifying the source profile.
pub fn import_from_profile(profile: &BrowserProfile, opts: ImportOptions) -> ImportBundle {
    let mut bundle = ImportBundle::default();
    let Ok(tmp) = TempDbDir::new() else {
        bundle
            .warnings
            .push("Failed to create temporary directory for safe DB read.".to_owned());
        return bundle;
    };

    match profile.kind {
        BrowserKind::Chromium => {
            if opts.bookmarks {
                import_chromium_bookmarks(&profile.path, &mut bundle);
            }
            if opts.history {
                import_chromium_history(&profile.path, &tmp, &mut bundle);
            }
            if opts.tabs {
                import_chromium_tabs(&profile.path, &mut bundle);
            }
            if opts.cookies {
                import_chromium_cookies(&profile.path, &tmp, &mut bundle);
            }
            if opts.passwords {
                import_chromium_logins(&profile.path, &tmp, &mut bundle);
            }
        }
        BrowserKind::Firefox => {
            if opts.bookmarks || opts.history {
                import_firefox_places(
                    &profile.path,
                    &tmp,
                    opts.bookmarks,
                    opts.history,
                    &mut bundle,
                );
            }
            if opts.tabs {
                import_firefox_tabs(&profile.path, &mut bundle);
            }
            if opts.cookies {
                import_firefox_cookies(&profile.path, &tmp, &mut bundle);
            }
            if opts.passwords {
                import_firefox_logins(&profile.path, &mut bundle);
            }
        }
    }

    bundle
}

fn run_python_json(script: &str, db_path: &Path) -> Result<Value, String> {
    let output = Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(db_path)
        .output()
        .map_err(|e| format!("failed to run python3: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(stderr.trim().to_owned());
    }
    serde_json::from_slice(&output.stdout).map_err(|e| format!("invalid json output: {e}"))
}

// ---------------------------------------------------------------------------
// Chromium-family importers
// ---------------------------------------------------------------------------

fn import_chromium_bookmarks(profile_dir: &Path, bundle: &mut ImportBundle) {
    let path = profile_dir.join("Bookmarks");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(root) = serde_json::from_str::<Value>(&raw) else {
        bundle
            .warnings
            .push("Could not parse Chromium Bookmarks JSON.".to_owned());
        return;
    };
    let Some(roots) = root.get("roots").and_then(Value::as_object) else {
        return;
    };
    for key in ["bookmark_bar", "other", "synced"] {
        if let Some(node) = roots.get(key) {
            let folder_prefix = match key {
                "other" => Some("Other bookmarks"),
                "synced" => Some("Synced bookmarks"),
                _ => None,
            };
            collect_chromium_bookmark_node(node, folder_prefix, &mut bundle.bookmarks);
        }
    }
}

fn collect_chromium_bookmark_node(node: &Value, folder: Option<&str>, out: &mut Vec<Bookmark>) {
    let node_type = node.get("type").and_then(Value::as_str).unwrap_or("");
    match node_type {
        "url" => {
            if let Some(url) = node.get("url").and_then(Value::as_str) {
                if url.starts_with("http://") || url.starts_with("https://") {
                    let title = node
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(url)
                        .to_owned();
                    out.push(Bookmark {
                        title: if title.trim().is_empty() {
                            url.to_owned()
                        } else {
                            title
                        },
                        url: url.to_owned(),
                        pinned_to_bar: false,
                        icon_only: false,
                        folder: folder.map(str::to_owned),
                    });
                }
            }
        }
        "folder" => {
            let name = node
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let next_folder = match (folder, name) {
                (Some(parent), n) if !n.is_empty() && parent != n => format!("{parent}/{n}"),
                (Some(parent), _) => parent.to_owned(),
                (None, n) if !n.is_empty() && n != "Bookmarks bar" && n != "Bookmarks Bar" => {
                    n.to_owned()
                }
                _ => String::new(),
            };
            let next_opt = if next_folder.is_empty() {
                None
            } else {
                Some(next_folder.as_str())
            };
            if let Some(children) = node.get("children").and_then(Value::as_array) {
                for child in children {
                    collect_chromium_bookmark_node(child, next_opt, out);
                }
            }
        }
        _ => {}
    }
}

fn import_chromium_history(profile_dir: &Path, tmp: &TempDbDir, bundle: &mut ImportBundle) {
    let src = profile_dir.join("History");
    if !src.is_file() {
        return;
    }
    let Ok(db) = tmp.copy_sqlite(&src, "chromium_history.db") else {
        bundle
            .warnings
            .push("Could not copy Chromium History database.".to_owned());
        return;
    };
    let script = r#"
import sqlite3, json, sys
con = sqlite3.connect(sys.argv[1])
rows = con.execute(
    "SELECT url, title, visit_count, last_visit_time FROM urls "
    "WHERE url LIKE 'http%' ORDER BY last_visit_time DESC LIMIT 5000"
).fetchall()
print(json.dumps(rows))
"#;
    match run_python_json(script, &db) {
        Ok(Value::Array(rows)) => {
            for row in rows {
                let Some(arr) = row.as_array() else { continue };
                let Some(url) = arr.first().and_then(Value::as_str) else {
                    continue;
                };
                let title = arr.get(1).and_then(Value::as_str).unwrap_or("");
                let _visit_count = arr.get(2).and_then(Value::as_u64).unwrap_or(1) as u32;
                let wk_us = arr.get(3).and_then(Value::as_i64).unwrap_or(0);
                let unix = (wk_us / 1_000_000) - WEBKIT_EPOCH_DIFF_SECS;
                bundle.history.push(HistoryEntry {
                    url: url.to_owned(),
                    title: if title.trim().is_empty() {
                        url.to_owned()
                    } else {
                        title.to_owned()
                    },
                    timestamp_unix: unix.max(0) as u64,
                });
            }
        }
        Ok(_) => {}
        Err(e) => bundle.warnings.push(format!("History import error: {e}")),
    }
}

fn import_chromium_cookies(profile_dir: &Path, tmp: &TempDbDir, bundle: &mut ImportBundle) {
    let src = profile_dir.join("Cookies");
    if !src.is_file() {
        return;
    }
    let Ok(db) = tmp.copy_sqlite(&src, "chromium_cookies.db") else {
        return;
    };
    let script = r#"
import sqlite3, json, sys, subprocess, hashlib

def get_key(prefix):
    try:
        from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
    except Exception:
        return None
    if prefix == b"v10":
        secret = b"peanuts"
    else:
        secret = None
        for app in ("chrome", "chromium", "brave", "vivaldi", "helium"):
            try:
                out = subprocess.check_output(
                    ["secret-tool", "lookup", "application", app],
                    stderr=subprocess.DEVNULL, timeout=3
                ).strip()
                if out:
                    secret = out
                    break
            except Exception:
                continue
        if not secret:
            for lbl in ("Chrome Safe Storage", "Chromium Safe Storage", "Brave Safe Storage", "Vivaldi Safe Storage", "Helium Safe Storage"):
                try:
                    out = subprocess.check_output(
                        ["secret-tool", "lookup", "xdg:schema", "chrome_libsecret_os_crypt_password_v2", "application", lbl],
                        stderr=subprocess.DEVNULL, timeout=3
                    ).strip()
                    if out:
                        secret = out
                        break
                except Exception:
                    continue
    if not secret:
        return None
    return hashlib.pbkdf2_hmac("sha1", secret, b"saltysalt", 1, 16)

def decrypt_val(enc, keys):
    if not enc or len(enc) < 4:
        return None
    pfx = enc[:3]
    if pfx not in (b"v10", b"v11"):
        return None
    key = keys.get(pfx)
    if key is None:
        key = get_key(pfx)
        keys[pfx] = key
    if not key:
        return None
    try:
        from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
        dec = Cipher(algorithms.AES(key), modes.CBC(b" " * 16)).decryptor()
        raw = dec.update(enc[3:]) + dec.finalize()
        pad = raw[-1]
        if 1 <= pad <= 16:
            raw = raw[:-pad]
        # Chromium >=130 prepends a 32-byte SHA256 domain hash to cookie values.
        if len(raw) > 32:
            try:
                return raw.decode("utf-8")
            except UnicodeDecodeError:
                return raw[32:].decode("utf-8", errors="ignore")
        return raw.decode("utf-8", errors="ignore")
    except Exception:
        return None

con = sqlite3.connect(sys.argv[1])
keys = {}
rows = con.execute(
    "SELECT host_key, name, value, path, is_secure, is_httponly, expires_utc, samesite, encrypted_value "
    "FROM cookies"
).fetchall()
out = []
for host, name, val, path, sec, ho, exp, ss, enc in rows:
    if not val and enc:
        dv = decrypt_val(bytes(enc), keys)
        if dv:
            out.append([host, name, dv, path, sec, ho, exp, ss, 0])
        else:
            out.append([host, name, "", path, sec, ho, exp, ss, len(enc)])
    else:
        out.append([host, name, val, path, sec, ho, exp, ss, 0])
print(json.dumps(out))
"#;
    match run_python_json(script, &db) {
        Ok(Value::Array(rows)) => {
            for row in rows {
                let Some(arr) = row.as_array() else { continue };
                let host = arr.first().and_then(Value::as_str).unwrap_or("");
                let name = arr.get(1).and_then(Value::as_str).unwrap_or("");
                let value = arr.get(2).and_then(Value::as_str).unwrap_or("");
                let path = arr.get(3).and_then(Value::as_str).unwrap_or("/");
                let secure = arr.get(4).and_then(Value::as_i64).unwrap_or(0) != 0;
                let http_only = arr.get(5).and_then(Value::as_i64).unwrap_or(0) != 0;
                let exp_wk = arr.get(6).and_then(Value::as_i64).unwrap_or(0);
                let same_site = arr.get(7).and_then(Value::as_i64).unwrap_or(-1) as i32;
                let enc_len = arr.get(8).and_then(Value::as_u64).unwrap_or(0);

                if !value.is_empty() && !host.is_empty() && !name.is_empty() {
                    let expires_unix = if exp_wk > 0 {
                        Some(((exp_wk / 1_000_000) - WEBKIT_EPOCH_DIFF_SECS).max(0))
                    } else {
                        None
                    };
                    bundle.cookies.push(ImportedCookie {
                        host: host.to_owned(),
                        name: name.to_owned(),
                        value: value.to_owned(),
                        path: path.to_owned(),
                        secure,
                        http_only,
                        expires_unix,
                        same_site,
                    });
                } else if enc_len > 0 {
                    bundle.cookies_encrypted += 1;
                }
            }
            if bundle.cookies_encrypted > 0 && bundle.cookies.is_empty() {
                bundle.warnings.push(
                    "Chromium cookies are encrypted with the OS keyring (v10/v11) and cannot be read directly without keyring decryption."
                        .to_owned(),
                );
            }
        }
        Ok(_) => {}
        Err(e) => bundle.warnings.push(format!("Cookies import error: {e}")),
    }
}

fn import_chromium_logins(profile_dir: &Path, tmp: &TempDbDir, bundle: &mut ImportBundle) {
    let src = profile_dir.join("Login Data");
    if !src.is_file() {
        return;
    }
    let Ok(db) = tmp.copy_sqlite(&src, "chromium_logins.db") else {
        return;
    };
    let script = r#"
import sqlite3, json, sys
con = sqlite3.connect(sys.argv[1])
rows = con.execute(
    "SELECT origin_url, username_value, length(password_value) FROM logins WHERE blacklisted_by_user = 0"
).fetchall()
print(json.dumps(rows))
"#;
    match run_python_json(script, &db) {
        Ok(Value::Array(rows)) => {
            for row in rows {
                let Some(arr) = row.as_array() else { continue };
                let enc_len = arr.get(2).and_then(Value::as_u64).unwrap_or(0);
                if enc_len > 0 {
                    bundle.credentials_encrypted += 1;
                }
            }
            if bundle.credentials_encrypted > 0 {
                bundle.warnings.push(
                    "Chromium passwords are encrypted with the OS keyring (v10/v11). Export a CSV from the browser to import plaintext logins."
                        .to_owned(),
                );
            }
        }
        Ok(_) => {}
        Err(e) => bundle.warnings.push(format!("Logins import error: {e}")),
    }
}

fn import_chromium_tabs(profile_dir: &Path, bundle: &mut ImportBundle) {
    let sessions_dir = profile_dir.join("Sessions");
    if !sessions_dir.is_dir() {
        return;
    }
    let Ok(entries) = std::fs::read_dir(&sessions_dir) else {
        return;
    };
    let mut files: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("Tabs_") || name.starts_with("Session_") {
                Some((name, e.path()))
            } else {
                None
            }
        })
        .collect();
    // Prefer `Session_*` (currently open windows/tabs) over `Tabs_*` (recently closed tabs).
    // Within each group, pick the newest timestamp first.
    files.sort_by(|a, b| {
        let a_is_session = a.0.starts_with("Session_");
        let b_is_session = b.0.starts_with("Session_");
        b_is_session
            .cmp(&a_is_session)
            .then_with(|| b.0.cmp(&a.0))
    });

    let mut seen = HashSet::new();
    for (name, path) in files {
        if !(name.starts_with("Tabs_") || name.starts_with("Session_")) {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        for url in extract_urls_from_snss(&bytes) {
            if seen.insert(url.clone()) {
                bundle.tabs.push(ImportedTab {
                    title: crate::session::display_title_from_url(&url),
                    url,
                });
                if bundle.tabs.len() >= MAX_IMPORT_TABS {
                    return;
                }
            }
        }
        if !bundle.tabs.is_empty() && name.starts_with("Session_") {
            break;
        }
    }
}

fn extract_urls_from_snss(bytes: &[u8]) -> Vec<String> {
    let mut urls = Vec::new();
    let mut i = 0;
    while i + 8 < bytes.len() {
        if bytes[i..].starts_with(b"https://") || bytes[i..].starts_with(b"http://") {
            let start = i;
            let mut end = i;
            while end < bytes.len() && end - start < 2048 {
                let b = bytes[end];
                if (0x21..=0x7e).contains(&b)
                    && !matches!(
                        b,
                        b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}'
                    )
                {
                    end += 1;
                } else {
                    break;
                }
            }
            if let Ok(s) = std::str::from_utf8(&bytes[start..end]) {
                let clean = s.trim_end_matches(['.', ',', ';', ')', ']']);
                if clean.len() > 10
                    && !clean.contains("chrome-extension://")
                    && !clean.contains("favicon")
                    && !clean.contains("googleusercontent.com/favicon")
                {
                    urls.push(clean.to_owned());
                }
            }
            i = end;
        } else {
            i += 1;
        }
    }
    urls
}

// ---------------------------------------------------------------------------
// Firefox / Zen importers
// ---------------------------------------------------------------------------

fn import_firefox_places(
    profile_dir: &Path,
    tmp: &TempDbDir,
    want_bookmarks: bool,
    want_history: bool,
    bundle: &mut ImportBundle,
) {
    let src = profile_dir.join("places.sqlite");
    if !src.is_file() {
        return;
    }
    let Ok(db) = tmp.copy_sqlite(&src, "places.sqlite") else {
        bundle
            .warnings
            .push("Could not copy Firefox/Zen places.sqlite.".to_owned());
        return;
    };

    if want_bookmarks {
        let script = r#"
import sqlite3, json, sys
con = sqlite3.connect(sys.argv[1])
folders = {r[0]: (r[1], r[2]) for r in con.execute("SELECT id, parent, title FROM moz_bookmarks WHERE type = 2").fetchall()}
def folder_path(fid):
    parts = []
    cur = fid
    for _ in range(16):
        if cur not in folders:
            break
        parent, title = folders[cur]
        if title and title.lower() not in ("", "root", "bookmarks menu", "bookmarks toolbar", "toolbar", "menu"):
            parts.append(title)
        if parent == cur or parent == 0:
            break
        cur = parent
    return "/".join(reversed(parts))

rows = con.execute(
    "SELECT b.title, p.url, b.parent FROM moz_bookmarks b "
    "JOIN moz_places p ON b.fk = p.id "
    "WHERE b.type = 1 AND p.url LIKE 'http%'"
).fetchall()
out = [[t or "", u, folder_path(pid)] for t, u, pid in rows]
print(json.dumps(out))
"#;
        match run_python_json(script, &db) {
            Ok(Value::Array(rows)) => {
                for row in rows {
                    let Some(arr) = row.as_array() else { continue };
                    let title = arr.first().and_then(Value::as_str).unwrap_or("");
                    let Some(url) = arr.get(1).and_then(Value::as_str) else {
                        continue;
                    };
                    let folder = arr.get(2).and_then(Value::as_str).unwrap_or("");
                    bundle.bookmarks.push(Bookmark {
                        title: if title.trim().is_empty() {
                            url.to_owned()
                        } else {
                            title.to_owned()
                        },
                        url: url.to_owned(),
                        pinned_to_bar: false,
                        icon_only: false,
                        folder: if folder.is_empty() {
                            None
                        } else {
                            Some(folder.to_owned())
                        },
                    });
                }
            }
            Ok(_) => {}
            Err(e) => bundle.warnings.push(format!("Bookmarks import error: {e}")),
        }
    }

    if want_history {
        let script = r#"
import sqlite3, json, sys
con = sqlite3.connect(sys.argv[1])
rows = con.execute(
    "SELECT url, title, visit_count, last_visit_date FROM moz_places "
    "WHERE visit_count > 0 AND url LIKE 'http%' "
    "ORDER BY last_visit_date DESC LIMIT 5000"
).fetchall()
print(json.dumps(rows))
"#;
        match run_python_json(script, &db) {
            Ok(Value::Array(rows)) => {
                for row in rows {
                    let Some(arr) = row.as_array() else { continue };
                    let Some(url) = arr.first().and_then(Value::as_str) else {
                        continue;
                    };
                    let title = arr.get(1).and_then(Value::as_str).unwrap_or("");
                    let _visit_count = arr.get(2).and_then(Value::as_u64).unwrap_or(1) as u32;
                    let pr_us = arr.get(3).and_then(Value::as_i64).unwrap_or(0);
                    let unix = (pr_us / 1_000_000).max(0) as u64;
                    bundle.history.push(HistoryEntry {
                        url: url.to_owned(),
                        title: if title.trim().is_empty() {
                            url.to_owned()
                        } else {
                            title.to_owned()
                        },
                        timestamp_unix: unix,
                    });
                }
            }
            Ok(_) => {}
            Err(e) => bundle.warnings.push(format!("History import error: {e}")),
        }
    }
}

fn import_firefox_cookies(profile_dir: &Path, tmp: &TempDbDir, bundle: &mut ImportBundle) {
    let src = profile_dir.join("cookies.sqlite");
    if !src.is_file() {
        return;
    }
    let Ok(db) = tmp.copy_sqlite(&src, "cookies.sqlite") else {
        bundle
            .warnings
            .push("Could not copy Firefox/Zen cookies.sqlite.".to_owned());
        return;
    };
    let script = r#"
import sqlite3, json, sys
con = sqlite3.connect(sys.argv[1])
rows = con.execute(
    "SELECT host, name, value, path, isSecure, isHttpOnly, expiry, sameSite FROM moz_cookies"
).fetchall()
print(json.dumps(rows))
"#;
    match run_python_json(script, &db) {
        Ok(Value::Array(rows)) => {
            for row in rows {
                let Some(arr) = row.as_array() else { continue };
                let host = arr.first().and_then(Value::as_str).unwrap_or("");
                let name = arr.get(1).and_then(Value::as_str).unwrap_or("");
                let value = arr.get(2).and_then(Value::as_str).unwrap_or("");
                let path = arr.get(3).and_then(Value::as_str).unwrap_or("/");
                let secure = arr.get(4).and_then(Value::as_i64).unwrap_or(0) != 0;
                let http_only = arr.get(5).and_then(Value::as_i64).unwrap_or(0) != 0;
                let expiry = arr.get(6).and_then(Value::as_i64).unwrap_or(0);
                let same_site = arr.get(7).and_then(Value::as_i64).unwrap_or(0) as i32;
                if !host.is_empty() && !name.is_empty() {
                    bundle.cookies.push(ImportedCookie {
                        host: host.to_owned(),
                        name: name.to_owned(),
                        value: value.to_owned(),
                        path: path.to_owned(),
                        secure,
                        http_only,
                        expires_unix: (expiry > 0).then_some(expiry),
                        same_site,
                    });
                }
            }
        }
        Ok(_) => {}
        Err(e) => bundle.warnings.push(format!("Cookies import error: {e}")),
    }
}

fn import_firefox_logins(profile_dir: &Path, bundle: &mut ImportBundle) {
    let path = profile_dir.join("logins.json");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return;
    };
    let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
        return;
    };
    let count = doc
        .get("logins")
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    if count > 0 {
        bundle.credentials_encrypted += count;
        bundle.warnings.push(format!(
            "{count} Firefox/Zen login(s) are NSS-encrypted (key4.db). Export a CSV from Password Manager to import plaintext logins."
        ));
    }
}

fn import_firefox_tabs(profile_dir: &Path, bundle: &mut ImportBundle) {
    let candidates = [
        profile_dir.join("sessionstore-backups/recovery.jsonlz4"),
        profile_dir.join("sessionstore-backups/recovery.baklz4"),
        profile_dir.join("sessionstore-backups/previous.jsonlz4"),
        profile_dir.join("zen-sessions.jsonlz4"),
    ];
    let mut seen = HashSet::new();
    for path in candidates {
        if !path.is_file() {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let Ok(json_bytes) = decode_mozlz4(&bytes) else {
            continue;
        };
        let Ok(doc) = serde_json::from_slice::<Value>(&json_bytes) else {
            continue;
        };
        let before = bundle.tabs.len();
        collect_firefox_session_tabs(&doc, &mut seen, &mut bundle.tabs);
        if bundle.tabs.len() > before {
            break;
        }
    }
}

fn collect_firefox_session_tabs(
    doc: &Value,
    seen: &mut HashSet<String>,
    out: &mut Vec<ImportedTab>,
) {
    let mut push_tab = |tab: &Value| {
        if out.len() >= MAX_IMPORT_TABS {
            return;
        }
        let Some(entries) = tab.get("entries").and_then(Value::as_array) else {
            return;
        };
        if entries.is_empty() {
            return;
        }
        let idx = tab
            .get("index")
            .and_then(Value::as_u64)
            .map(|i| (i as usize).saturating_sub(1))
            .unwrap_or(entries.len() - 1)
            .min(entries.len() - 1);
        let entry = &entries[idx];
        let Some(url) = entry.get("url").and_then(Value::as_str) else {
            return;
        };
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        if seen.insert(url.to_owned()) {
            let title = entry
                .get("title")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| crate::session::display_title_from_url(url));
            out.push(ImportedTab {
                url: url.to_owned(),
                title,
            });
        }
    };

    if let Some(windows) = doc.get("windows").and_then(Value::as_array) {
        for win in windows {
            if let Some(tabs) = win.get("tabs").and_then(Value::as_array) {
                for tab in tabs {
                    push_tab(tab);
                }
            }
        }
    }
    if let Some(tabs) = doc.get("tabs").and_then(Value::as_array) {
        for tab in tabs {
            push_tab(tab);
        }
    }
}

/// Pure-Rust decoder for Firefox/Zen `mozLz40\0` session files.
pub fn decode_mozlz4(input: &[u8]) -> Result<Vec<u8>, String> {
    if input.len() < 12 || &input[..8] != MOZL4_MAGIC {
        return Err("invalid mozLz40 header".to_owned());
    }
    let expected_len = u32::from_le_bytes([input[8], input[9], input[10], input[11]]) as usize;
    if expected_len > 64 * 1024 * 1024 {
        return Err("mozLz40 payload exceeds 64 MiB limit".to_owned());
    }
    let src = &input[12..];
    let mut dst = Vec::with_capacity(expected_len);
    let mut ip = 0usize;

    while ip < src.len() {
        let token = src[ip];
        ip += 1;

        let mut lit_len = (token >> 4) as usize;
        if lit_len == 15 {
            loop {
                if ip >= src.len() {
                    return Err("truncated mozLz40 literal length".to_owned());
                }
                let b = src[ip] as usize;
                ip += 1;
                lit_len += b;
                if b != 255 {
                    break;
                }
            }
        }
        if ip + lit_len > src.len() {
            return Err("truncated mozLz40 literal bytes".to_owned());
        }
        dst.extend_from_slice(&src[ip..ip + lit_len]);
        ip += lit_len;

        if ip >= src.len() {
            break;
        }
        if ip + 2 > src.len() {
            return Err("truncated mozLz40 match offset".to_owned());
        }
        let offset = u16::from_le_bytes([src[ip], src[ip + 1]]) as usize;
        ip += 2;
        if offset == 0 || offset > dst.len() {
            return Err("invalid mozLz40 match offset".to_owned());
        }

        let mut match_len = ((token & 0x0f) as usize) + 4;
        if (token & 0x0f) == 15 {
            loop {
                if ip >= src.len() {
                    return Err("truncated mozLz40 match length".to_owned());
                }
                let b = src[ip] as usize;
                ip += 1;
                match_len += b;
                if b != 255 {
                    break;
                }
            }
        }
        for _ in 0..match_len {
            let b = dst[dst.len() - offset];
            dst.push(b);
        }
    }

    Ok(dst)
}

// ---------------------------------------------------------------------------
// Merge helpers (deduplicated)
// ---------------------------------------------------------------------------

/// Extracts cached site favicons directly from Zen/Firefox (`favicons.sqlite`) or
/// Chromium/Helium (`Favicons` SQLite) as `(host, width, height, rgba_bytes)`.
pub fn import_favicons(profile: &BrowserProfile) -> Vec<(String, u32, u32, Vec<u8>)> {
    let Ok(tmp) = TempDbDir::new() else {
        return Vec::new();
    };
    let (src_name, dst_name, script) = match profile.kind {
        BrowserKind::Firefox => (
            "favicons.sqlite",
            "fx_favicons.db",
            r#"
import sqlite3, json, sys, base64
from urllib.parse import urlparse
con = sqlite3.connect(sys.argv[1])
rows = con.execute(
    "SELECT p.page_url, i.data FROM moz_pages_w_icons p "
    "JOIN moz_icons_to_pages m ON p.id = m.page_id "
    "JOIN moz_icons i ON m.icon_id = i.id "
    "WHERE i.data IS NOT NULL AND length(i.data) > 0 AND length(i.data) < 262144 "
    "ORDER BY i.width DESC"
).fetchall()
seen = set()
out = []
for page_url, blob in rows:
    host = (urlparse(page_url).hostname or "").lower()
    if host.startswith("www."):
        host = host[4:]
    if not host or host in seen:
        continue
    seen.add(host)
    out.append([host, base64.b64encode(bytes(blob)).decode("ascii")])
    if len(out) >= 400:
        break
print(json.dumps(out))
"#,
        ),
        BrowserKind::Chromium => (
            "Favicons",
            "cr_favicons.db",
            r#"
import sqlite3, json, sys, base64
from urllib.parse import urlparse
con = sqlite3.connect(sys.argv[1])
rows = con.execute(
    "SELECT m.page_url, b.image_data FROM icon_mapping m "
    "JOIN favicon_bitmaps b ON m.icon_id = b.icon_id "
    "WHERE b.image_data IS NOT NULL AND length(b.image_data) > 0 AND length(b.image_data) < 262144 "
    "ORDER BY b.width DESC"
).fetchall()
seen = set()
out = []
for page_url, blob in rows:
    host = (urlparse(page_url).hostname or "").lower()
    if host.startswith("www."):
        host = host[4:]
    if not host or host in seen:
        continue
    seen.add(host)
    out.append([host, base64.b64encode(bytes(blob)).decode("ascii")])
    if len(out) >= 400:
        break
print(json.dumps(out))
"#,
        ),
    };

    let src = profile.path.join(src_name);
    if !src.is_file() {
        return Vec::new();
    }
    let Ok(db) = tmp.copy_sqlite(&src, dst_name) else {
        return Vec::new();
    };
    let Ok(Value::Array(rows)) = run_python_json(script, &db) else {
        return Vec::new();
    };

    use base64::Engine as _;
    let mut out = Vec::new();
    for row in rows {
        let Some(arr) = row.as_array() else { continue };
        let Some(host) = arr.first().and_then(Value::as_str) else {
            continue;
        };
        let Some(b64) = arr.get(1).and_then(Value::as_str) else {
            continue;
        };
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64) else {
            continue;
        };
        let Ok(img) = image::load_from_memory(&bytes) else {
            continue;
        };
        let rgba = img.into_rgba8();
        let (w, h) = rgba.dimensions();
        if w > 0 && h > 0 {
            out.push((host.to_owned(), w, h, rgba.into_raw()));
        }
    }
    out
}

pub fn merge_bookmarks(existing: &mut Vec<Bookmark>, imported: &[Bookmark]) -> usize {
    let mut seen: HashSet<String> = existing.iter().map(|b| b.url.clone()).collect();
    let mut added = 0;
    for b in imported {
        if seen.insert(b.url.clone()) {
            existing.push(b.clone());
            added += 1;
        }
    }
    added
}

pub fn merge_history(existing: &mut Vec<HistoryEntry>, imported: &[HistoryEntry]) -> usize {
    let mut seen: HashSet<String> = existing.iter().map(|h| h.url.clone()).collect();
    let mut added = 0;
    for h in imported {
        if seen.insert(h.url.clone()) {
            existing.push(h.clone());
            added += 1;
        }
    }
    existing.sort_by(|a, b| b.timestamp_unix.cmp(&a.timestamp_unix));
    if existing.len() > MAX_IMPORT_HISTORY {
        existing.truncate(MAX_IMPORT_HISTORY);
    }
    added
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mozlz4_decodes_literals_and_backref() {
        // Encode "hello hello!" as literal "hello " (len 6) + match(offset=6, len=5) + final literal "!"
        // Token 1: lit=6, match_extra=1 (len=5) => 0x61
        let mut payload = Vec::new();
        payload.extend_from_slice(MOZL4_MAGIC);
        payload.extend_from_slice(&12u32.to_le_bytes());
        payload.push(0x61);
        payload.extend_from_slice(b"hello ");
        payload.extend_from_slice(&6u16.to_le_bytes());
        payload.push(0x10);
        payload.push(b'!');
        let out = decode_mozlz4(&payload).unwrap();
        assert_eq!(out, b"hello hello!");
    }

    #[test]
    fn snss_extracts_http_urls() {
        let blob = b"\x00\x00https://example.com/page\x00\x00chrome-extension://abc/x.html\x00http://rust-lang.org\x00";
        let urls = extract_urls_from_snss(blob);
        assert_eq!(
            urls,
            vec!["https://example.com/page", "http://rust-lang.org"]
        );
    }

    #[test]
    #[ignore = "reads local user Helium and Zen profiles"]
    fn dry_run_local_helium_and_zen_profiles() {
        let profiles = detect_browser_profiles();
        assert!(!profiles.is_empty(), "expected local Helium or Zen profile");
        for p in &profiles {
            let bundle = import_from_profile(p, ImportOptions::default());
            println!(
                "[{}] {} -> bm={} hist={} tabs={} cookies={} (enc={}) logins={} (enc={}) warnings={:?}",
                p.browser_name,
                p.profile_name,
                bundle.bookmarks.len(),
                bundle.history.len(),
                bundle.tabs.len(),
                bundle.cookies.len(),
                bundle.cookies_encrypted,
                bundle.credentials.len(),
                bundle.credentials_encrypted,
                bundle.warnings,
            );
        }
    }
}

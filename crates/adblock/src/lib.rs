//! Thread-safe `adblock-rust` wrapper with FlatBuffers disk caching,
//! per-site allowlist, and cosmetic resource lookup.
//!
//! `single-thread` is intentionally disabled on `adblock_rs` so `Engine`
//! is `Send + Sync` and can be shared behind a short-lived `RwLock` across
//! UI and CEF `OnBeforeResourceLoad` threads.

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};

use adblock::request::Request;
use adblock::Engine;

pub const EASYLIST_URL: &str = "https://easylist.to/easylist/easylist.txt";
pub const EASYPRIVACY_URL: &str = "https://easylist.to/easylist/easyprivacy.txt";
pub const PETER_LOWE_URL: &str =
    "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=0&mimetype=plaintext";
pub const UBLOCK_FILTERS_URL: &str =
    "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/filters.txt";
pub const UBLOCK_QUICK_FIXES_URL: &str =
    "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master/filters/quick-fixes.txt";
const CACHE_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Built-in minimal rule set used for instant startup fallback before disk cache loads.
pub const DEFAULT_SAMPLE_RULES: &str = "\
||doubleclick.net^
||googlesyndication.com^
||google-analytics.com^
||googletagmanager.com^
||googletagservices.com^
||googleadservices.com^
||adservice.google.com^
||pagead2.googlesyndication.com^
||youtube.com/pagead/
||youtube.com/api/stats/ads
||youtube.com/get_midroll_info
||youtube.com/ptracking
||youtube.com/youtubei/v1/player/ad_break
||adnxs.com^
||adsrvr.org^
||amazon-adsystem.com^
||taboola.com^
||outbrain.com^
||criteo.com^
||criteo.net^
||scorecardresearch.com^
||quantserve.com^
||rubiconproject.com^
||pubmatic.com^
||openx.net^
||facebook.net/en_US/fbevents.js
||ads.example.com^
example.com##.ad-banner
example.com##+js(abort-on-property-read, adsbygoogle)
";

/// Result of evaluating a network request against the adblock engine.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BlockDecision {
    pub blocked: bool,
    pub redirect: Option<String>,
    pub rewritten_url: Option<String>,
    pub matched_filter: Option<String>,
    pub exception: Option<String>,
}

/// Cosmetic CSS selectors and scriptlets for a page URL.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CosmeticResources {
    pub hide_selectors: HashSet<String>,
    pub injected_script: String,
    pub generichide: bool,
}

/// Thread-safe content blocker wrapping `adblock_rs::Engine`.
pub struct AdblockEngine {
    engine: RwLock<Engine>,
    allowlisted_hosts: RwLock<HashSet<String>>,
    allowlist_count: AtomicUsize,
    custom_rules: RwLock<Vec<String>>,
    custom_rules_count: AtomicUsize,
    enabled: AtomicBool,
}

impl AdblockEngine {
    /// Creates an empty adblock engine with blocking enabled.
    #[must_use]
    pub fn new_empty() -> Self {
        Self {
            engine: RwLock::new(Engine::default()),
            allowlisted_hosts: RwLock::new(HashSet::new()),
            allowlist_count: AtomicUsize::new(0),
            custom_rules: RwLock::new(Vec::new()),
            custom_rules_count: AtomicUsize::new(0),
            enabled: AtomicBool::new(true),
        }
    }

    /// Builds an engine from raw Adblock Plus / uBO filter list text.
    #[must_use]
    pub fn from_filter_list(list_text: &str) -> Self {
        Self {
            engine: RwLock::new(Engine::new_with_list_text(list_text)),
            allowlisted_hosts: RwLock::new(HashSet::new()),
            allowlist_count: AtomicUsize::new(0),
            custom_rules: RwLock::new(Vec::new()),
            custom_rules_count: AtomicUsize::new(0),
            enabled: AtomicBool::new(true),
        }
    }

    /// Builds an engine preloaded with `DEFAULT_SAMPLE_RULES`.
    #[must_use]
    pub fn with_default_rules() -> Self {
        Self::from_filter_list(DEFAULT_SAMPLE_RULES)
    }

    /// Loads the cached FlatBuffers engine from disk (falling back instantly to
    /// `DEFAULT_SAMPLE_RULES` if missing/corrupt) and refreshes EasyList + EasyPrivacy
    /// in a background thread if the cache is missing or older than 7 days.
    #[must_use]
    pub fn with_cached_lists() -> Arc<Self> {
        let cache_path = default_cache_path();
        let engine = match Self::load_cache_from_path(&cache_path) {
            Ok(Ok(loaded)) => Arc::new(loaded),
            _ => Arc::new(Self::with_default_rules()),
        };

        if cache_needs_refresh(&cache_path) {
            engine.refresh_lists_async();
        }

        engine
    }

    /// Spawns a background thread to download, compile, and cache EasyList + EasyPrivacy.
    pub fn refresh_lists_async(self: &Arc<Self>) {
        let target = Arc::clone(self);
        let cache_path = default_cache_path();
        let _ = std::thread::Builder::new()
            .name("adblock-updater".to_owned())
            .spawn(move || {
                refresh_lists_into(&target, &cache_path);
            });
    }

    /// Returns `(size_bytes, age_hours)` for the on-disk FlatBuffers cache if present.
    #[must_use]
    pub fn cache_info(&self) -> Option<(u64, u64)> {
        let meta = std::fs::metadata(default_cache_path()).ok()?;
        let age_secs = meta
            .modified()
            .ok()
            .and_then(|m| SystemTime::now().duration_since(m).ok())
            .map_or(0, |d| d.as_secs());
        Some((meta.len(), age_secs / 3600))
    }

    /// Serializes the compiled engine into FlatBuffers bytes for fast cold starts.
    #[must_use]
    pub fn serialize_cache(&self) -> Vec<u8> {
        let guard = self.engine.read().expect("adblock engine lock poisoned");
        guard.serialize()
    }

    /// Replaces the active engine from serialized FlatBuffers cache bytes.
    pub fn load_cache(&self, bytes: &[u8]) -> Result<(), String> {
        let mut next = Engine::default();
        next.deserialize(bytes).map_err(|e| format!("{e:?}"))?;
        let mut guard = self.engine.write().expect("adblock engine lock poisoned");
        *guard = next;
        Ok(())
    }

    /// Writes the serialized FlatBuffers cache atomically to `path` (`.tmp` then rename).
    pub fn save_cache_to_path(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let bytes = self.serialize_cache();
        let tmp_path = path.with_extension("fb.tmp");
        std::fs::write(&tmp_path, bytes)?;
        std::fs::rename(&tmp_path, path)
    }

    /// Loads an engine from a FlatBuffers cache file on disk.
    pub fn load_cache_from_path(path: &Path) -> std::io::Result<Result<Self, String>> {
        let bytes = std::fs::read(path)?;
        let engine = Self::new_empty();
        match engine.load_cache(&bytes) {
            Ok(()) => Ok(Ok(engine)),
            Err(err) => Ok(Err(err)),
        }
    }

    /// Returns whether content blocking is globally enabled.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Sets the global content blocking flag.
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    /// Returns `true` if `host` (or any parent domain) is currently on the per-site allowlist.
    #[must_use]
    pub fn is_allowlisted(&self, host: &str) -> bool {
        if self.allowlist_count.load(Ordering::Relaxed) == 0 {
            return false;
        }
        let normalized = normalize_host_cow(host);
        let guard = self
            .allowlisted_hosts
            .read()
            .unwrap_or_else(|e| e.into_inner());
        if guard.contains(normalized.as_ref()) {
            return true;
        }
        let mut cursor = normalized.as_ref();
        while let Some(dot) = cursor.find('.') {
            let parent = &cursor[dot + 1..];
            if guard.contains(parent) {
                return true;
            }
            cursor = parent;
        }
        false
    }

    /// Adds or removes `host` from the per-site allowlist.
    pub fn set_allowlisted(&self, host: &str, allow: bool) {
        let normalized = normalize_host(host);
        let mut guard = self
            .allowlisted_hosts
            .write()
            .expect("allowlist lock poisoned");
        if allow {
            guard.insert(normalized);
        } else {
            guard.remove(&normalized);
        }
        self.allowlist_count.store(guard.len(), Ordering::Release);
    }

    /// Returns a sorted list of currently allowlisted hosts.
    #[must_use]
    pub fn allowlisted_hosts(&self) -> Vec<String> {
        let guard = self
            .allowlisted_hosts
            .read()
            .expect("allowlist lock poisoned");
        let mut hosts: Vec<String> = guard.iter().cloned().collect();
        hosts.sort();
        hosts
    }

    /// Toggles `host` in the per-site allowlist and returns the new allowlisted state.
    pub fn toggle_allowlist(&self, host: &str) -> bool {
        let normalized = normalize_host(host);
        let mut guard = self
            .allowlisted_hosts
            .write()
            .expect("allowlist lock poisoned");
        let added = if guard.contains(&normalized) {
            guard.remove(&normalized);
            false
        } else {
            guard.insert(normalized);
            true
        };
        self.allowlist_count.store(guard.len(), Ordering::Release);
        added
    }

    /// Replaces the user's custom filter rules (`||domain^`, `@@||domain^`, or substring).
    ///
    /// Empty lines and `!` comments are skipped. When empty, request checks incur zero lock overhead.
    pub fn set_custom_rules(&self, rules: &[String]) {
        let cleaned: Vec<String> = rules
            .iter()
            .map(|r| r.trim())
            .filter(|r| !r.is_empty() && !r.starts_with('!'))
            .map(|r| r.to_ascii_lowercase())
            .collect();
        let len = cleaned.len();
        let mut guard = self.custom_rules.write().unwrap_or_else(|e| e.into_inner());
        *guard = cleaned;
        self.custom_rules_count.store(len, Ordering::Release);
    }

    fn eval_custom_rules(&self, url: &str) -> Option<bool> {
        if self.custom_rules_count.load(Ordering::Relaxed) == 0 {
            return None;
        }
        let url_lower = url.to_ascii_lowercase();
        let host_lower = extract_host_slice(&url_lower);
        let guard = self.custom_rules.read().unwrap_or_else(|e| e.into_inner());
        for rule in guard.iter() {
            if let Some(rest) = rule.strip_prefix("@@||") {
                let dom = rest.trim_end_matches('^');
                if host_lower.is_some_and(|h| h == dom || h.ends_with(&format!(".{dom}"))) {
                    return Some(false);
                }
            } else if let Some(rest) = rule.strip_prefix("||") {
                let dom = rest.trim_end_matches('^');
                if host_lower.is_some_and(|h| h == dom || h.ends_with(&format!(".{dom}"))) {
                    return Some(true);
                }
            } else if url_lower.contains(rule.as_str()) {
                return Some(true);
            }
        }
        None
    }

    /// Evaluates whether a network request should be blocked using HTTP method `GET`.
    #[must_use]
    pub fn should_block(&self, url: &str, source_url: &str, resource_type: &str) -> BlockDecision {
        self.should_block_with_method(url, source_url, resource_type, "GET")
    }

    /// Evaluates whether a network request should be blocked.
    ///
    /// Falls back to `url` as `source_url` if `source_url` is empty/invalid so subrequests
    /// without `first_party_for_cookies` are still evaluated instead of silently bypassed.
    /// Lock scopes are kept minimal so CEF `OnBeforeResourceLoad` stays non-blocking.
    #[must_use]
    pub fn should_block_with_method(
        &self,
        url: &str,
        source_url: &str,
        resource_type: &str,
        method: &str,
    ) -> BlockDecision {
        if !self.is_enabled() {
            return BlockDecision::default();
        }

        let effective_source =
            if source_url.starts_with("http://") || source_url.starts_with("https://") {
                source_url
            } else {
                url
            };

        if self.allowlist_count.load(Ordering::Relaxed) != 0 {
            if let Some(source_host) = extract_host_slice(effective_source) {
                if self.is_allowlisted(source_host) {
                    return BlockDecision::default();
                }
            }
        }
        if let Some(custom_block) = self.eval_custom_rules(url) {
            return BlockDecision {
                blocked: custom_block,
                ..BlockDecision::default()
            };
        }

        let http_method = if method.trim().is_empty() {
            "GET"
        } else {
            method.trim()
        };
        let Ok(request) = Request::new(url, effective_source, resource_type, http_method) else {
            return BlockDecision::default();
        };

        let result = {
            let guard = self.engine.read().unwrap_or_else(|e| e.into_inner());
            guard.check_network_request(&request)
        };

        BlockDecision {
            blocked: result.should_block(),
            redirect: result.redirect,
            rewritten_url: result.rewritten_url,
            matched_filter: result.filter.map(|f| f.to_string()),
            exception: result.exception.map(|e| e.to_string()),
        }
    }

    /// Fast-path boolean check for `OnBeforeResourceLoad`.
    ///
    /// Avoids allocating `matched_filter`, `exception`, `redirect`, or `rewritten_url` strings
    /// when the caller only needs to know whether to cancel the request.
    #[must_use]
    pub fn should_block_bool(
        &self,
        url: &str,
        source_url: &str,
        resource_type: &str,
        method: &str,
    ) -> bool {
        if !self.is_enabled() {
            return false;
        }

        let effective_source =
            if source_url.starts_with("http://") || source_url.starts_with("https://") {
                source_url
            } else {
                url
            };

        if self.allowlist_count.load(Ordering::Relaxed) != 0 {
            if let Some(source_host) = extract_host_slice(effective_source) {
                if self.is_allowlisted(source_host) {
                    return false;
                }
            }
        }
        if let Some(custom_block) = self.eval_custom_rules(url) {
            return custom_block;
        }

        let trimmed = method.trim();
        let http_method = if trimmed.is_empty() { "GET" } else { trimmed };
        let Ok(request) = Request::new(url, effective_source, resource_type, http_method) else {
            return false;
        };

        let guard = self.engine.read().unwrap_or_else(|e| e.into_inner());
        guard.check_network_request(&request).should_block()
    }

    /// Returns cosmetic CSS selectors and injected scriptlets for `url`.
    #[must_use]
    pub fn url_cosmetic_resources(&self, url: &str) -> CosmeticResources {
        if !self.is_enabled() {
            return CosmeticResources::default();
        }
        if self.allowlist_count.load(Ordering::Relaxed) != 0 {
            if let Some(host) = extract_host_slice(url) {
                if self.is_allowlisted(host) {
                    return CosmeticResources::default();
                }
            }
        }

        let res = {
            let guard = self.engine.read().unwrap_or_else(|e| e.into_inner());
            guard.url_cosmetic_resources(url)
        };

        CosmeticResources {
            hide_selectors: res.hide_selectors,
            injected_script: res.injected_script,
            generichide: res.generichide,
        }
    }

    /// Returns CSS selectors that should be hidden on `url`.
    #[must_use]
    pub fn hidden_css_selectors(&self, url: &str) -> HashSet<String> {
        self.url_cosmetic_resources(url).hide_selectors
    }
}

/// Zero-allocation host extractor returning a borrowed slice from an HTTP(S) URL.
#[must_use]
fn extract_host_slice(url: &str) -> Option<&str> {
    let after_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = after_scheme.split(['/', '?', '#']).next()?;
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = host_port.split(':').next()?.trim();
    (!host.is_empty()).then_some(host)
}

/// Extracts a lowercase hostname (without port, query, or fragment) from an HTTP(S) URL.
#[must_use]
pub fn extract_host(url: &str) -> Option<String> {
    extract_host_slice(url).map(normalize_host)
}

fn normalize_host(host: &str) -> String {
    host.trim().to_ascii_lowercase()
}

fn normalize_host_cow(host: &str) -> Cow<'_, str> {
    let trimmed = host.trim();
    if trimmed.bytes().any(|b| b.is_ascii_uppercase()) {
        Cow::Owned(trimmed.to_ascii_lowercase())
    } else {
        Cow::Borrowed(trimmed)
    }
}

/// Returns the persistent XDG/local data path for the compiled FlatBuffers cache.
#[must_use]
pub fn default_cache_path() -> PathBuf {
    let base = if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(xdg)
    } else if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        PathBuf::from(home).join(".local/share")
    } else if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        PathBuf::from(local)
    } else {
        std::env::temp_dir()
    };
    base.join("browser-adblock").join("shizu-adblock-v2.fb")
}

fn cache_needs_refresh(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return true;
    };
    let Ok(modified) = meta.modified() else {
        return true;
    };
    match SystemTime::now().duration_since(modified) {
        Ok(age) => age >= CACHE_MAX_AGE,
        Err(_) => true,
    }
}

fn fetch_filter_list(url: &str) -> Option<String> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .new_agent();
    let mut resp = agent.get(url).call().ok()?;
    resp.body_mut().read_to_string().ok()
}

fn refresh_lists_into(target: &AdblockEngine, cache_path: &Path) {
    let mut combined = String::from(DEFAULT_SAMPLE_RULES);
    combined.push('\n');
    for list_url in [
        EASYLIST_URL,
        EASYPRIVACY_URL,
        PETER_LOWE_URL,
        UBLOCK_FILTERS_URL,
        UBLOCK_QUICK_FIXES_URL,
    ] {
        if let Some(body) = fetch_filter_list(list_url) {
            combined.push_str(&body);
            combined.push('\n');
        }
    }
    if combined.is_empty() {
        return;
    }

    let compiled = Engine::new_with_list_text(combined);
    let bytes = compiled.serialize();
    if let Some(parent) = cache_path.parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let tmp_path = cache_path.with_extension("fb.tmp");
    if std::fs::write(&tmp_path, &bytes).is_ok() {
        let _ = std::fs::rename(&tmp_path, cache_path);
    }

    let mut guard = target.engine.write().unwrap_or_else(|e| e.into_inner());
    *guard = compiled;
}

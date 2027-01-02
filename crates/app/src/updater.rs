//! Zero-blocking app & CEF runtime updater using in-process `ureq` HTTPS (rustls)
//! on a background thread with zero external `curl` spawning.

use std::sync::{Arc, Mutex};

pub const CURRENT_APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const CURRENT_CEF_VERSION: &str = "158.0.7";
const APP_RELEASES_API: &str = "https://api.github.com/repos/triadwoozie/shizu/releases/latest";
/// Override via `SHIZU_CEF_INDEX_URL` to point at a `proprietary_codecs=true` CEF build index.
const CEF_INDEX_URL: &str = "https://cef-builds.spotifycdn.com/index.json";

/// State machine mirroring Telekinesis's updater phases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate(String),
    Available {
        version: String,
        url: String,
        notes: String,
    },
    Failed(String),
}

impl UpdateStatus {
    #[must_use]
    pub fn summary(&self) -> String {
        match self {
            Self::Idle => "Not checked yet".to_owned(),
            Self::Checking => "Checking...".to_owned(),
            Self::UpToDate(ver) => format!("Up to date ({ver})"),
            Self::Available { version, .. } => format!("Update available: {version}"),
            Self::Failed(err) => format!("Check failed: {err}"),
        }
    }
}

/// Shared background state for both Shizu app and CEF runtime update checks.
#[derive(Clone, Default)]
pub struct UpdaterHandle {
    inner: Arc<Mutex<UpdaterState>>,
}

#[derive(Default)]
struct UpdaterState {
    app: UpdateStatus,
    cef: UpdateStatus,
}

impl UpdaterHandle {
    #[must_use]
    pub fn app_status(&self) -> UpdateStatus {
        self.inner.lock().unwrap().app.clone()
    }

    #[must_use]
    pub fn cef_status(&self) -> UpdateStatus {
        self.inner.lock().unwrap().cef.clone()
    }

    /// Spawns a non-blocking HTTPS check against GitHub Releases for Shizu.
    pub fn check_app(&self, ctx: egui::Context) {
        {
            let mut g = self.inner.lock().unwrap();
            if g.app == UpdateStatus::Checking {
                return;
            }
            g.app = UpdateStatus::Checking;
        }
        ctx.request_repaint();

        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || {
            let status = fetch_app_update();
            inner.lock().unwrap().app = status;
            ctx.request_repaint();
        });
    }

    /// Spawns a non-blocking HTTPS check against Spotify's official CEF CDN `index.json`.
    pub fn check_cef(&self, ctx: egui::Context) {
        {
            let mut g = self.inner.lock().unwrap();
            if g.cef == UpdateStatus::Checking {
                return;
            }
            g.cef = UpdateStatus::Checking;
        }
        ctx.request_repaint();

        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || {
            let status = fetch_cef_update();
            inner.lock().unwrap().cef = status;
            ctx.request_repaint();
        });
    }
}

/// Verifies `bytes` against an expected hexadecimal SHA-256 digest (zero-alloc, constant-time).
#[allow(dead_code)]
#[must_use]
pub fn verify_sha256_hex(bytes: &[u8], expected_hex: &str) -> bool {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let expected = expected_hex.trim().as_bytes();
    if expected.len() != 64 {
        return false;
    }
    let digest = crate::config::sha256_bytes(bytes);
    let mut diff = 0u8;
    for (i, b) in digest.into_iter().enumerate() {
        let hi = HEX[(b >> 4) as usize];
        let lo = HEX[(b & 0x0F) as usize];
        diff |= hi ^ expected[i * 2].to_ascii_lowercase();
        diff |= lo ^ expected[i * 2 + 1].to_ascii_lowercase();
    }
    diff == 0
}

fn curl_get_https(url: &str, accept: &str) -> Result<String, String> {
    if !url.starts_with("https://") {
        return Err("refusing non-HTTPS URL".to_owned());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(20)))
        .build()
        .into();
    let mut resp = agent
        .get(url)
        .header("Accept", accept)
        .header("User-Agent", &format!("Shizu/{CURRENT_APP_VERSION}"))
        .call()
        .map_err(|e| format!("HTTP error: {e}"))?;
    resp.body_mut()
        .read_to_string()
        .map_err(|e| format!("read error: {e}"))
}

fn fetch_app_update() -> UpdateStatus {
    let body = match curl_get_https(APP_RELEASES_API, "application/vnd.github+json") {
        Ok(b) => b,
        Err(e) => return UpdateStatus::Failed(e),
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&body) else {
        return UpdateStatus::Failed("invalid release JSON".to_owned());
    };
    let Some(tag) = val.get("tag_name").and_then(|v| v.as_str()) else {
        return UpdateStatus::UpToDate(format!("v{CURRENT_APP_VERSION}"));
    };
    let url = val
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or("https://github.com/triadwoozie/shizu/releases")
        .to_owned();
    let notes = val
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .lines()
        .take(6)
        .collect::<Vec<_>>()
        .join("\n");
    if is_version_newer(tag, CURRENT_APP_VERSION) {
        UpdateStatus::Available {
            version: tag.to_owned(),
            url,
            notes,
        }
    } else {
        UpdateStatus::UpToDate(format!("v{CURRENT_APP_VERSION}"))
    }
}

fn fetch_cef_update() -> UpdateStatus {
    let index_url = std::env::var("SHIZU_CEF_INDEX_URL")
        .ok()
        .filter(|s| s.starts_with("https://"))
        .unwrap_or_else(|| CEF_INDEX_URL.to_owned());
    let body = match curl_get_https(&index_url, "application/json") {
        Ok(b) => b,
        Err(e) => return UpdateStatus::Failed(e),
    };
    let Some((ver, dl_url)) = parse_latest_cef_linux64(&body) else {
        return UpdateStatus::Failed("could not parse linux64 CEF index".to_owned());
    };
    if is_version_newer(&ver, CURRENT_CEF_VERSION) {
        UpdateStatus::Available {
            version: ver,
            url: dl_url,
            notes: "Latest stable linux64 standard build from cef-builds.spotifycdn.com".to_owned(),
        }
    } else {
        UpdateStatus::UpToDate(CURRENT_CEF_VERSION.to_owned())
    }
}

/// Parses the latest stable `linux64` CEF version and download URL from Spotify's `index.json`.
#[must_use]
pub fn parse_latest_cef_linux64(json: &str) -> Option<(String, String)> {
    let val: serde_json::Value = serde_json::from_str(json).ok()?;
    let versions = val.get("linux64")?.get("versions")?.as_array()?;
    let entry = versions.iter().find(|v| {
        v.get("channel")
            .and_then(|c| c.as_str())
            .is_some_and(|c| c.eq_ignore_ascii_case("stable"))
    })?;
    let cef_version = entry.get("cef_version")?.as_str()?;
    let short_ver = cef_version
        .split('+')
        .next()
        .unwrap_or(cef_version)
        .to_owned();
    let files = entry.get("files")?.as_array()?;
    let std_file = files
        .iter()
        .find(|f| f.get("type").and_then(|t| t.as_str()) == Some("standard"))
        .or_else(|| files.first())?;
    let name = std_file.get("name")?.as_str()?;
    Some((
        short_ver,
        format!("https://cef-builds.spotifycdn.com/{name}"),
    ))
}

/// Compares dotted numeric versions (`v0.2.0` > `0.1.0`, `159.0.1` > `158.0.7`).
#[must_use]
pub fn is_version_newer(candidate: &str, current: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches('v')
            .split(['+', '-'])
            .next()
            .unwrap_or("")
            .split('.')
            .filter_map(|p| p.parse::<u64>().ok())
            .collect()
    };
    let a = parse(candidate);
    let b = parse(current);
    if a.is_empty() || b.is_empty() {
        return false;
    }
    for i in 0..a.len().max(b.len()) {
        let av = *a.get(i).unwrap_or(&0);
        let bv = *b.get(i).unwrap_or(&0);
        if av != bv {
            return av > bv;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_v_prefix_and_metadata() {
        assert!(is_version_newer("v0.2.0", "0.1.0"));
        assert!(is_version_newer("159.0.1+gabc+chromium-159", "158.0.7"));
        assert!(!is_version_newer("v0.1.0", "0.1.0"));
        assert!(!is_version_newer("157.0.9", "158.0.7"));
    }

    #[test]
    fn parses_latest_stable_cef_linux64_entry() {
        let sample = r#"{
            "linux64": {
                "versions": [
                    {
                        "channel": "beta",
                        "cef_version": "160.0.1+g123+chromium-160.0.0.0",
                        "files": [{ "type": "standard", "name": "beta.tar.bz2" }]
                    },
                    {
                        "channel": "stable",
                        "cef_version": "159.0.3+g456+chromium-159.0.0.0",
                        "files": [
                            { "type": "minimal", "name": "min.tar.bz2" },
                            { "type": "standard", "name": "cef_binary_159.0.3_linux64.tar.bz2" }
                        ]
                    }
                ]
            }
        }"#;
        let (ver, url) = parse_latest_cef_linux64(sample).unwrap();
        assert_eq!(ver, "159.0.3");
        assert_eq!(
            url,
            "https://cef-builds.spotifycdn.com/cef_binary_159.0.3_linux64.tar.bz2"
        );
    }

    #[test]
    fn verify_sha256_hex_checks_digest_and_rejects_bad_input() {
        let expected = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
        assert!(verify_sha256_hex(b"hello", expected));
        assert!(verify_sha256_hex(b"hello", &expected.to_ascii_uppercase()));
        assert!(!verify_sha256_hex(b"hellO", expected));
        assert!(!verify_sha256_hex(b"hello", "short"));
    }
}

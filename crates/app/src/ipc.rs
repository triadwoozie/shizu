//! Single-instance IPC over a profile-scoped Unix domain socket (`0o600`).
//!
//! When a second Shizu process is launched with a URL (e.g., from a `.desktop` handler),
//! it forwards the URL to the already-running instance and exits cleanly.

#[cfg(unix)]
use std::io::{BufRead, BufReader, Write};
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
#[cfg(unix)]
use std::sync::{Arc, Mutex};

/// Maximum byte length accepted for a forwarded IPC URL.
pub const MAX_IPC_URL_BYTES: usize = 4096;

/// Returns the profile-scoped IPC socket path under `$XDG_RUNTIME_DIR` (falling back to `/tmp`).
#[must_use]
pub fn socket_path(profile_id: &str) -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let safe_profile: String = profile_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    base.join(format!("shizu-{safe_profile}.sock"))
}

/// Validates that an IPC payload is a safe, bounded `http://` or `https://` URL.
#[must_use]
pub fn validate_ipc_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > MAX_IPC_URL_BYTES {
        return None;
    }
    if trimmed.bytes().any(|b| b.is_ascii_control()) {
        return None;
    }
    if !(trimmed.starts_with("http://") || trimmed.starts_with("https://")) {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Attempts to forward `url` to an already-running primary instance.
///
/// Returns `true` if a live listener accepted the URL (caller should exit).
#[cfg(unix)]
pub fn try_forward_to_existing(path: &std::path::Path, url: &str) -> bool {
    let Ok(mut stream) = UnixStream::connect(path) else {
        return false;
    };
    let Some(valid) = validate_ipc_url(url) else {
        return true; // Primary exists; drop unsafe payload instead of spawning a second window.
    };
    let _ = stream.set_write_timeout(Some(std::time::Duration::from_millis(500)));
    stream.write_all(valid.as_bytes()).is_ok() && stream.write_all(b"\n").is_ok()
}

/// Primary-instance IPC listener handle.
#[cfg(unix)]
pub struct IpcServer {
    path: PathBuf,
    queue: Arc<Mutex<Vec<String>>>,
}

#[cfg(unix)]
impl IpcServer {
    /// Binds a `0o600` Unix domain socket and spawns a lightweight blocking listener thread.
    ///
    /// Replaces any stale socket left by a crashed instance.
    pub fn bind(path: PathBuf, on_url: impl Fn() + Send + 'static) -> Option<Self> {
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).ok()?;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let queue: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let queue_bg = Arc::clone(&queue);
        let _ = std::thread::Builder::new()
            .name("shizu-ipc".to_owned())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    if reader.read_line(&mut line).is_ok() {
                        if let Some(url) = validate_ipc_url(&line) {
                            if let Ok(mut q) = queue_bg.lock() {
                                q.push(url);
                            }
                            on_url();
                        }
                    }
                }
            });
        Some(Self { path, queue })
    }

    /// Drains all URLs forwarded by secondary instances.
    pub fn drain_urls(&self) -> Vec<String> {
        self.queue
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }
}

#[cfg(unix)]
impl Drop for IpcServer {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_ipc_url_accepts_only_clean_http_https() {
        assert_eq!(
            validate_ipc_url("https://example.com/path?a=1\n"),
            Some("https://example.com/path?a=1".to_owned())
        );
        assert_eq!(
            validate_ipc_url("http://localhost:8080"),
            Some("http://localhost:8080".to_owned())
        );
        assert_eq!(validate_ipc_url("javascript:alert(1)"), None);
        assert_eq!(validate_ipc_url("file:///etc/passwd"), None);
        assert_eq!(validate_ipc_url("--remote-debugging-port=9222"), None);
        assert_eq!(validate_ipc_url("https://example.com/\x00evil"), None);
        assert_eq!(
            validate_ipc_url(&format!(
                "https://example.com/{}",
                "a".repeat(MAX_IPC_URL_BYTES)
            )),
            None
        );
    }

    #[test]
    fn socket_path_sanitizes_profile_id() {
        let p = socket_path("../evil/profile");
        let name = p.file_name().unwrap().to_string_lossy();
        assert_eq!(name, "shizu-___evil_profile.sock");
    }

    #[cfg(unix)]
    #[test]
    fn ipc_roundtrip_forwards_url() {
        let sock = std::env::temp_dir().join(format!("shizu-ipc-test-{}.sock", std::process::id()));
        let server = IpcServer::bind(sock.clone(), || {}).expect("bind ipc");
        assert!(try_forward_to_existing(&sock, "https://rust-lang.org"));
        std::thread::sleep(std::time::Duration::from_millis(50));
        assert_eq!(
            server.drain_urls(),
            vec!["https://rust-lang.org".to_owned()]
        );
        drop(server);
        assert!(!sock.exists());
    }
}

//! Encrypted all-in-one `.shizu-backup` bundle (`settings` + `bookmarks` + `session` + `credentials`).
//!
//! Uses `vault.rs` (`PBKDF2-HMAC-SHA256` + `AES-256-GCM`) so backups are safe to copy between machines.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::config::UiConfig;
use crate::storage::{Bookmark, SavedCredential, SessionSnapshot};
use crate::vault;

/// Plaintext payload sealed inside a `.shizu-backup` file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BackupBundle {
    pub version: u8,
    pub settings: UiConfig,
    pub bookmarks: Vec<Bookmark>,
    pub session: Option<SessionSnapshot>,
    pub credentials: Vec<SavedCredential>,
}

/// Seals a `BackupBundle` into an encrypted JSON file at `path` (`0o600` on Unix).
pub fn export_encrypted_backup(
    path: &Path,
    bundle: &BackupBundle,
    password: &str,
    kdf_iters: u32,
) -> Result<(), String> {
    let plain = serde_json::to_vec(bundle).map_err(|e| format!("serialize backup failed: {e}"))?;
    let sealed = vault::seal_bytes(&plain, password, kdf_iters)?;
    vault::write_vault_file(path, &sealed)
}

/// Opens and authenticates a `.shizu-backup` file from `path`.
pub fn import_encrypted_backup(path: &Path, password: &str) -> Result<BackupBundle, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("read backup failed: {e}"))?;
    let sealed: vault::EncryptedVault =
        serde_json::from_str(&raw).map_err(|e| format!("invalid backup envelope: {e}"))?;
    let plain = vault::open_bytes(&sealed, password)?;
    let bundle: BackupBundle =
        serde_json::from_slice(&plain).map_err(|e| format!("invalid backup payload: {e}"))?;
    if bundle.version != 1 {
        return Err(format!("unsupported backup version: {}", bundle.version));
    }
    Ok(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_bundle_roundtrip_and_wrong_password() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!(
            "shizu-backup-test-{}.shizu-backup",
            std::process::id()
        ));
        let bundle = BackupBundle {
            version: 1,
            settings: UiConfig::default(),
            bookmarks: vec![Bookmark {
                title: "Rust".to_owned(),
                url: "https://rust-lang.org".to_owned(),
                pinned_to_bar: false,
                icon_only: false,
                folder: None,
            }],
            session: None,
            credentials: vec![SavedCredential {
                origin: "https://example.com".to_owned(),
                username: "alice".to_owned(),
                password: "secret".to_owned(),
                note: String::new(),
            }],
        };

        export_encrypted_backup(&path, &bundle, "test-pass-123", 1_000).unwrap();
        assert!(import_encrypted_backup(&path, "wrong-pass").is_err());

        let restored = import_encrypted_backup(&path, "test-pass-123").unwrap();
        assert_eq!(restored.bookmarks.len(), 1);
        assert_eq!(restored.bookmarks[0].url, "https://rust-lang.org");
        assert_eq!(restored.credentials.len(), 1);
        assert_eq!(restored.credentials[0].username, "alice");
        let _ = std::fs::remove_file(path);
    }
}

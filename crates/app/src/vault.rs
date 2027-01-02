//! Authenticated at-rest encryption for local credentials (`PBKDF2-HMAC-SHA256` + `AES-256-GCM`).
//!
//! Uses `ring` (already in the dependency graph via `rustls`) and `zeroize` so derived keys
//! are wiped from memory immediately after use.

use std::num::NonZeroU32;
use std::path::Path;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::pbkdf2::{self, PBKDF2_HMAC_SHA256};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Format identifier bound as AEAD Associated Data (AAD) to prevent cross-format substitution.
const VAULT_AAD: &[u8] = b"shizu-vault-v1";
/// OWASP-recommended PBKDF2-HMAC-SHA256 iteration count.
#[allow(dead_code)]
pub const DEFAULT_KDF_ITERS: u32 = 600_000;
const SALT_LEN: usize = 16;
const KEY_LEN: usize = 32;

/// Versioned encrypted vault envelope stored as JSON (`0o600` on Unix).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EncryptedVault {
    pub version: u8,
    pub kdf_iters: u32,
    pub salt_b64: String,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
}

fn derive_key(password: &str, salt: &[u8], iters: u32) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let nz = NonZeroU32::new(iters).ok_or_else(|| "invalid KDF iteration count".to_owned())?;
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    pbkdf2::derive(PBKDF2_HMAC_SHA256, nz, salt, password.as_bytes(), &mut *key);
    Ok(key)
}

/// Encrypts `plaintext` using `password` with a fresh random salt and 96-bit AES-256-GCM nonce.
#[allow(dead_code)]
pub fn seal_bytes(
    plaintext: &[u8],
    password: &str,
    kdf_iters: u32,
) -> Result<EncryptedVault, String> {
    if password.is_empty() {
        return Err("vault password must not be empty".to_owned());
    }
    let rng = SystemRandom::new();
    let mut salt = [0u8; SALT_LEN];
    let mut nonce_bytes = [0u8; NONCE_LEN];
    rng.fill(&mut salt)
        .map_err(|_| "CSPRNG failure generating salt".to_owned())?;
    rng.fill(&mut nonce_bytes)
        .map_err(|_| "CSPRNG failure generating nonce".to_owned())?;

    let key_bytes = derive_key(password, &salt, kdf_iters)?;
    let unbound = UnboundKey::new(&AES_256_GCM, &*key_bytes)
        .map_err(|_| "failed to initialize AES-256-GCM key".to_owned())?;
    let key = LessSafeKey::new(unbound);

    let mut in_out = Vec::with_capacity(plaintext.len() + AES_256_GCM.tag_len());
    in_out.extend_from_slice(plaintext);
    let nonce = Nonce::assume_unique_for_key(nonce_bytes);
    key.seal_in_place_append_tag(nonce, Aad::from(VAULT_AAD), &mut in_out)
        .map_err(|_| "vault encryption failed".to_owned())?;

    Ok(EncryptedVault {
        version: 1,
        kdf_iters,
        salt_b64: B64.encode(salt),
        nonce_b64: B64.encode(nonce_bytes),
        ciphertext_b64: B64.encode(in_out),
    })
}

/// Decrypts and authenticates an `EncryptedVault` using `password`.
///
/// Returns `Err` if the password is wrong, the version is unsupported, or any byte was tampered.
#[allow(dead_code)]
pub fn open_bytes(vault: &EncryptedVault, password: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    if vault.version != 1 {
        return Err(format!("unsupported vault version: {}", vault.version));
    }
    if password.is_empty() {
        return Err("vault password must not be empty".to_owned());
    }
    let salt = B64
        .decode(&vault.salt_b64)
        .map_err(|_| "invalid vault salt encoding".to_owned())?;
    if salt.len() != SALT_LEN {
        return Err("invalid vault salt length".to_owned());
    }
    let nonce_vec = B64
        .decode(&vault.nonce_b64)
        .map_err(|_| "invalid vault nonce encoding".to_owned())?;
    let nonce_arr: [u8; NONCE_LEN] = nonce_vec
        .try_into()
        .map_err(|_| "invalid vault nonce length".to_owned())?;
    let mut ciphertext = Zeroizing::new(
        B64.decode(&vault.ciphertext_b64)
            .map_err(|_| "invalid vault ciphertext encoding".to_owned())?,
    );

    let key_bytes = derive_key(password, &salt, vault.kdf_iters)?;
    let unbound = UnboundKey::new(&AES_256_GCM, &*key_bytes)
        .map_err(|_| "failed to initialize AES-256-GCM key".to_owned())?;
    let key = LessSafeKey::new(unbound);

    let nonce = Nonce::assume_unique_for_key(nonce_arr);
    let plain_len = key
        .open_in_place(nonce, Aad::from(VAULT_AAD), &mut ciphertext)
        .map_err(|_| "wrong password or tampered vault".to_owned())?
        .len();
    ciphertext.truncate(plain_len);
    Ok(ciphertext)
}

/// Returns `true` when `raw_json` looks like an `EncryptedVault` envelope rather than legacy plaintext.
#[allow(dead_code)]
#[must_use]
pub fn is_encrypted_vault(raw_json: &str) -> bool {
    serde_json::from_str::<EncryptedVault>(raw_json)
        .is_ok_and(|v| v.version == 1 && !v.ciphertext_b64.is_empty())
}

/// Writes an `EncryptedVault` to `path` with `0o600` permissions on Unix.
#[allow(dead_code)]
pub fn write_vault_file(path: &Path, vault: &EncryptedVault) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create dir failed: {e}"))?;
    }
    let json = serde_json::to_vec(vault).map_err(|e| format!("serialize failed: {e}"))?;
    std::fs::write(path, json).map_err(|e| format!("write failed: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST_TEST_ITERS: u32 = 1_000;

    #[test]
    fn vault_seal_open_roundtrip_and_unique_nonces() {
        let secret = br#"[{"origin":"https://example.com","username":"alice","password":"pw"}]"#;
        let v1 = seal_bytes(secret, "correct-horse-battery-staple", FAST_TEST_ITERS).unwrap();
        let v2 = seal_bytes(secret, "correct-horse-battery-staple", FAST_TEST_ITERS).unwrap();
        assert_ne!(v1.nonce_b64, v2.nonce_b64);
        assert_ne!(v1.salt_b64, v2.salt_b64);

        let opened = open_bytes(&v1, "correct-horse-battery-staple").unwrap();
        assert_eq!(opened.as_slice(), secret);

        let json = serde_json::to_string(&v1).unwrap();
        assert!(is_encrypted_vault(&json));
        assert!(!is_encrypted_vault("[]"));
    }

    #[test]
    fn vault_rejects_wrong_password_and_tampering() {
        let v = seal_bytes(b"top secret", "pw-one", FAST_TEST_ITERS).unwrap();
        assert!(open_bytes(&v, "pw-two").is_err());

        let mut tampered = v.clone();
        let mut ct = B64.decode(&tampered.ciphertext_b64).unwrap();
        ct[0] ^= 0x01;
        tampered.ciphertext_b64 = B64.encode(ct);
        assert!(open_bytes(&tampered, "pw-one").is_err());

        let mut bad_ver = v;
        bad_ver.version = 2;
        assert!(open_bytes(&bad_ver, "pw-one").is_err());
    }
}

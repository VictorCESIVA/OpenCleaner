//! Backup encryption primitives, port of `BackupCipher`.
//!
//! Payload format (identical to the C# application):
//!   magic "OCBK0001" (8) | random prefix (8) | [len u32 LE | ciphertext | tag(16)]*
//! AES-256-GCM with a 12-byte nonce (prefix ++ big-endian chunk counter).
//! A streaming SHA-256 is computed over the plaintext while encrypting.

use aes_gcm::aead::Aead;
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use pbkdf2::pbkdf2_hmac;
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};

const CHUNK_SIZE: usize = 1024 * 1024;
const TAG_SIZE: usize = 16;
const KEY_SIZE: usize = 64;
const PAYLOAD_MAGIC: &[u8; 8] = b"OCBK0001";
const ENTROPY: &[u8] = b"OpenCleaner.BackupKey.v1";

/// Recovery envelope wrapping the 64-byte backup key with a recovery code.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RecoveryEnvelope {
    #[serde(rename = "Version", alias = "version")]
    pub version: i32,
    #[serde(rename = "Salt", alias = "salt")]
    pub salt: String,
    #[serde(rename = "Iterations", alias = "iterations")]
    pub iterations: i32,
    #[serde(rename = "Nonce", alias = "nonce")]
    pub nonce: String,
    #[serde(rename = "Ciphertext", alias = "ciphertext")]
    pub ciphertext: String,
    #[serde(rename = "Tag", alias = "tag")]
    pub tag: String,
}

fn aes(key: &[u8]) -> Result<Aes256Gcm, String> {
    if key.len() < 32 {
        return Err("Invalid backup key length".to_owned());
    }
    <Aes256Gcm as aes_gcm::KeyInit>::new_from_slice(&key[..32]).map_err(|e| e.to_string())
}

/// Windows DPAPI protection (CurrentUser scope) with the fixed OpenCleaner
/// entropy. On non-Windows platforms the key is returned unchanged so the
/// rest of the backup subsystem remains testable.
pub fn protect_key(key: &[u8]) -> Result<Vec<u8>, String> {
    if key.len() != KEY_SIZE {
        return Err("Invalid backup key length".to_owned());
    }
    #[cfg(windows)]
    {
        unsafe { dpapi_protect(key, false) }
    }
    #[cfg(not(windows))]
    Ok(key.to_vec())
}

pub fn unprotect_key(protected: &[u8]) -> Result<Vec<u8>, String> {
    #[cfg(windows)]
    {
        unsafe { dpapi_protect(protected, true) }
    }
    #[cfg(not(windows))]
    Ok(protected.to_vec())
}

#[cfg(windows)]
#[repr(C)]
struct DataBlob {
    cb_data: u32,
    pb_data: *mut u8,
}

#[cfg(windows)]
#[link(name = "crypt32")]
extern "system" {
    fn CryptProtectData(
        p_data_in: *const DataBlob,
        sz_data_descr: *const u16,
        p_optional_entropy: *const DataBlob,
        p_prompt: *mut std::ffi::c_void,
        p_param: *mut std::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
    fn CryptUnprotectData(
        p_data_in: *const DataBlob,
        sz_data_descr: *mut *mut u16,
        p_optional_entropy: *const DataBlob,
        p_prompt: *mut std::ffi::c_void,
        p_param: *mut std::ffi::c_void,
        dw_flags: u32,
        p_data_out: *mut DataBlob,
    ) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    fn LocalFree(h_mem: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
}

#[cfg(windows)]
unsafe fn dpapi_protect(input: &[u8], unprotect: bool) -> Result<Vec<u8>, String> {
    let input_blob = DataBlob {
        cb_data: input.len() as u32,
        pb_data: input.as_ptr() as *mut u8,
    };
    let entropy = DataBlob {
        cb_data: ENTROPY.len() as u32,
        pb_data: ENTROPY.as_ptr() as *mut u8,
    };
    let mut output_blob = DataBlob {
        cb_data: 0,
        pb_data: std::ptr::null_mut(),
    };
    let ok = if unprotect {
        CryptUnprotectData(
            &input_blob,
            std::ptr::null_mut(),
            &entropy,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1, // CRYPTPROTECT_UI_FORBIDDEN, CurrentUser scope
            &mut output_blob,
        )
    } else {
        CryptProtectData(
            &input_blob,
            std::ptr::null(),
            &entropy,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1,
            &mut output_blob,
        )
    };
    if ok == 0 || output_blob.pb_data.is_null() {
        return Err("DPAPI protection failed".to_owned());
    }
    let out =
        std::slice::from_raw_parts(output_blob.pb_data, output_blob.cb_data as usize).to_vec();
    LocalFree(output_blob.pb_data as *mut std::ffi::c_void);
    Ok(out)
}

pub fn create_recovery_envelope(key: &[u8], code: &str) -> Result<RecoveryEnvelope, String> {
    if key.len() != KEY_SIZE {
        return Err("Invalid backup key length".to_owned());
    }
    let normalized = crate::security::recovery_code::normalize(code)?;
    let mut salt = [0u8; 16];
    let mut nonce_bytes = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut salt);
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let iterations = 600_000u32;
    let mut derived = [0u8; 32];
    pbkdf2_hmac::<Sha256>(normalized.as_bytes(), &salt, iterations, &mut derived);
    let cipher = aes(&derived)?;
    let mut sealed = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), key)
        .map_err(|e| e.to_string())?;
    let ciphertext = sealed[..KEY_SIZE].to_vec();
    let tag = sealed[KEY_SIZE..].to_vec();
    derived.fill(0);
    sealed.fill(0);
    Ok(RecoveryEnvelope {
        version: 1,
        salt: base64::engine::general_purpose::STANDARD.encode(salt),
        iterations: iterations as i32,
        nonce: base64::engine::general_purpose::STANDARD.encode(nonce_bytes),
        ciphertext: base64::engine::general_purpose::STANDARD.encode(ciphertext),
        tag: base64::engine::general_purpose::STANDARD.encode(tag),
    })
}

pub fn open_recovery_envelope(envelope: &RecoveryEnvelope, code: &str) -> Result<Vec<u8>, String> {
    if envelope.version != 1 || !(100_000..=5_000_000).contains(&envelope.iterations) {
        return Err("Invalid recovery envelope".to_owned());
    }
    let salt = base64::engine::general_purpose::STANDARD
        .decode(&envelope.salt)
        .map_err(|e| e.to_string())?;
    let nonce_bytes = base64::engine::general_purpose::STANDARD
        .decode(&envelope.nonce)
        .map_err(|e| e.to_string())?;
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(&envelope.ciphertext)
        .map_err(|e| e.to_string())?;
    let tag = base64::engine::general_purpose::STANDARD
        .decode(&envelope.tag)
        .map_err(|e| e.to_string())?;
    if salt.len() != 16
        || nonce_bytes.len() != 12
        || ciphertext.len() != KEY_SIZE
        || tag.len() != TAG_SIZE
    {
        return Err("Invalid recovery envelope".to_owned());
    }
    let normalized = crate::security::recovery_code::normalize(code)?;
    let mut derived = [0u8; 32];
    pbkdf2_hmac::<Sha256>(
        normalized.as_bytes(),
        &salt,
        envelope.iterations as u32,
        &mut derived,
    );
    let cipher = aes(&derived)?;
    let mut sealed = ciphertext;
    sealed.extend_from_slice(&tag);
    let key = cipher
        .decrypt(Nonce::from_slice(&nonce_bytes), sealed.as_slice())
        .map_err(|_| "Invalid recovery code".to_owned())?;
    derived.fill(0);
    if key.len() != KEY_SIZE {
        return Err("Invalid backup key length".to_owned());
    }
    Ok(key)
}

/// C# `DateTime.ToString("O", InvariantCulture)` (7 fractional digits, UTC).
fn format_timestamp(date: DateTime<Utc>) -> String {
    format!(
        "{}.{:07}Z",
        date.format("%Y-%m-%dT%H:%M:%S"),
        date.timestamp_subsec_nanos() / 100
    )
}

fn append_hmac<M: Mac>(mac: &mut M, value: &str) {
    let bytes = value.as_bytes();
    mac.update(&(bytes.len() as i32).to_le_bytes());
    mac.update(bytes);
}

pub fn compute_metadata_signature(
    key: &[u8],
    original_path: &str,
    original_hash: &str,
    creation_date: DateTime<Utc>,
    file_size: i64,
    file_name: Option<&str>,
    encrypted: bool,
) -> String {
    type HmacSha256 = Hmac<Sha256>;
    let mut mac =
        <HmacSha256 as Mac>::new_from_slice(&key[32..64]).expect("HMAC accepts any key length");
    append_hmac(&mut mac, original_path);
    append_hmac(&mut mac, original_hash);
    append_hmac(&mut mac, &format_timestamp(creation_date));
    append_hmac(&mut mac, &file_size.to_string());
    append_hmac(&mut mac, file_name.unwrap_or(""));
    append_hmac(&mut mac, if encrypted { "1" } else { "0" });
    base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes())
}

/// Encrypts `source` into `destination`, returning (plaintext size, uppercase SHA-256).
pub fn encrypt<R: Read, W: Write>(
    key: &[u8],
    source: &mut R,
    destination: &mut W,
) -> Result<(i64, String), String> {
    let cipher = aes(key)?;
    let mut prefix = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut prefix);
    destination
        .write_all(PAYLOAD_MAGIC)
        .map_err(|e| e.to_string())?;
    destination.write_all(&prefix).map_err(|e| e.to_string())?;

    let mut hasher = sha2::Sha256::new();
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes[..8].copy_from_slice(&prefix);
    let mut plain = vec![0u8; CHUNK_SIZE];
    let mut total: i64 = 0;
    let mut counter: u32 = 0;
    loop {
        let read = source.read(&mut plain).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        if counter == u32::MAX {
            return Err("Backup is too large".to_owned());
        }
        nonce_bytes[8..].copy_from_slice(&counter.to_be_bytes());
        counter += 1;
        hasher.update(&plain[..read]);
        let sealed = cipher
            .encrypt(Nonce::from_slice(&nonce_bytes), &plain[..read])
            .map_err(|e| e.to_string())?;
        destination
            .write_all(&(read as i32).to_le_bytes())
            .map_err(|e| e.to_string())?;
        destination.write_all(&sealed).map_err(|e| e.to_string())?;
        total += read as i64;
    }
    destination.flush().map_err(|e| e.to_string())?;
    Ok((total, hex::encode_upper(hasher.finalize())))
}

/// Decrypts a payload into `destination`, returning (plaintext size, uppercase SHA-256).
pub fn decrypt<R: Read, W: Write>(
    key: &[u8],
    source: &mut R,
    destination: &mut W,
) -> Result<(i64, String), String> {
    let cipher = aes(key)?;
    let mut magic = [0u8; 8];
    source.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if &magic != PAYLOAD_MAGIC {
        return Err("Invalid backup format".to_owned());
    }
    let mut prefix = [0u8; 8];
    source.read_exact(&mut prefix).map_err(|e| e.to_string())?;
    let mut hasher = sha2::Sha256::new();
    let mut nonce_bytes = [0u8; 12];
    nonce_bytes[..8].copy_from_slice(&prefix);
    let mut total: i64 = 0;
    let mut counter: u32 = 0;
    loop {
        let mut first = [0u8; 1];
        match source.read(&mut first).map_err(|e| e.to_string())? {
            0 => break,
            _ => {}
        }
        let mut length_bytes = [0u8; 4];
        length_bytes[0] = first[0];
        source
            .read_exact(&mut length_bytes[1..])
            .map_err(|e| e.to_string())?;
        let length = i32::from_le_bytes(length_bytes);
        if length <= 0 || length as usize > CHUNK_SIZE {
            return Err("Invalid backup chunk".to_owned());
        }
        let mut sealed = vec![0u8; length as usize + TAG_SIZE];
        source.read_exact(&mut sealed).map_err(|e| e.to_string())?;
        if counter == u32::MAX {
            return Err("Backup is too large".to_owned());
        }
        nonce_bytes[8..].copy_from_slice(&counter.to_be_bytes());
        counter += 1;
        let plain = cipher
            .decrypt(Nonce::from_slice(&nonce_bytes), sealed.as_slice())
            .map_err(|_| "Backup authentication failed".to_owned())?;
        destination.write_all(&plain).map_err(|e| e.to_string())?;
        hasher.update(&plain);
        total += plain.len() as i64;
    }
    destination.flush().map_err(|e| e.to_string())?;
    Ok((total, hex::encode_upper(hasher.finalize())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Vec<u8> {
        (0..64).map(|i| i as u8).collect()
    }

    #[test]
    fn encrypt_decrypt_roundtrip() {
        let data = b"OpenCleaner backup payload test".repeat(100_000);
        let mut encrypted = Vec::new();
        let (size, hash) = encrypt(&key(), &mut data.as_slice(), &mut encrypted).unwrap();
        assert_eq!(size, data.len() as i64);
        let mut decrypted = Vec::new();
        let (size2, hash2) = decrypt(&key(), &mut encrypted.as_slice(), &mut decrypted).unwrap();
        assert_eq!(size2, size);
        assert_eq!(hash2, hash);
        assert_eq!(decrypted, data);
    }

    #[test]
    fn recovery_envelope_roundtrip() {
        let code = crate::security::recovery_code::generate();
        let env = create_recovery_envelope(&key(), &code).unwrap();
        let opened = open_recovery_envelope(&env, &code).unwrap();
        assert_eq!(opened, key());
    }

    #[test]
    fn metadata_signature_is_deterministic() {
        let date = DateTime::parse_from_rfc3339("2026-01-02T03:04:05Z")
            .unwrap()
            .with_timezone(&Utc);
        let a = compute_metadata_signature(&key(), "C:\\a", "HASH", date, 42, Some("a.txt"), true);
        let b = compute_metadata_signature(&key(), "C:\\a", "HASH", date, 42, Some("a.txt"), true);
        assert_eq!(a, b);
        assert_ne!(
            a,
            compute_metadata_signature(&key(), "C:\\b", "HASH", date, 42, Some("a.txt"), true)
        );
    }
}

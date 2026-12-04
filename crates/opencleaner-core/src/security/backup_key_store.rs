//! Encrypted backup key storage. Port of `BackupKeyStore`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::backup_cipher::{self, RecoveryEnvelope};
use super::path_safety;
use super::recovery_code;

const KEY_SIZE: usize = 64;

pub struct BackupKeyStore {
    key_path: String,
    recovery_path: String,
    key: Mutex<Option<Vec<u8>>>,
}

impl BackupKeyStore {
    pub fn new(key_path: &str) -> Result<Self, String> {
        let normalized = path_safety::normalize(key_path)?;
        Ok(Self {
            recovery_path: format!("{normalized}.recovery"),
            key_path: normalized,
            key: Mutex::new(None),
        })
    }

    pub fn key_path(&self) -> &str {
        &self.key_path
    }

    pub fn is_key_available(&self) -> bool {
        self.key.lock().map(|k| k.is_some()).unwrap_or(false) || Path::new(&self.key_path).exists()
    }

    pub fn has_recovery_envelope(&self) -> bool {
        Path::new(&self.recovery_path).exists()
    }

    pub fn get_key(&self, allow_create: bool) -> Result<Vec<u8>, String> {
        let mut guard = self
            .key
            .lock()
            .map_err(|_| "key store lock poisoned".to_owned())?;
        if let Some(key) = guard.as_ref() {
            return Ok(key.clone());
        }
        if Path::new(&self.key_path).exists() {
            if path_safety::has_reparse_point(&self.key_path) {
                return Err("Backup key file contains a reparse point".to_owned());
            }
            let bytes = fs::read(&self.key_path).map_err(|e| e.to_string())?;
            let key = backup_cipher::unprotect_key(&bytes)?;
            *guard = Some(key.clone());
            return Ok(key);
        }
        if Path::new(&self.recovery_path).exists() || !allow_create {
            return Err("The backup key is missing; use the recovery code".to_owned());
        }

        let mut key = vec![0u8; KEY_SIZE];
        use rand::RngCore;
        rand::thread_rng().fill_bytes(&mut key);
        match self.write_protected_key(&key, false) {
            Ok(()) => {
                *guard = Some(key.clone());
                Ok(key)
            }
            Err(_) if Path::new(&self.key_path).exists() => {
                key.fill(0);
                let bytes = fs::read(&self.key_path).map_err(|e| e.to_string())?;
                let existing = backup_cipher::unprotect_key(&bytes)?;
                *guard = Some(existing.clone());
                Ok(existing)
            }
            Err(e) => {
                key.fill(0);
                Err(e)
            }
        }
    }

    /// Returns the code when a new one was created, `None` when an envelope
    /// already existed (mirrors the original `EnsureRecoveryCode`).
    pub fn ensure_recovery_code(
        &self,
        create_key_if_missing: bool,
    ) -> Result<Option<String>, String> {
        let key = {
            let guard = self
                .key
                .lock()
                .map_err(|_| "key store lock poisoned".to_owned())?;
            if let Some(k) = guard.as_ref() {
                k.clone()
            } else {
                drop(guard);
                self.get_key(create_key_if_missing)?
            }
        };
        if Path::new(&self.recovery_path).exists() {
            return Ok(None);
        }
        self.create_and_write_recovery_code(&key).map(Some)
    }

    pub fn regenerate_recovery_code(&self) -> Result<String, String> {
        let key = self.get_key(false)?;
        self.create_and_write_recovery_code(&key)
    }

    pub fn recover_key(&self, recovery_code: &str) -> Result<bool, String> {
        if !Path::new(&self.recovery_path).exists() {
            return Err("No recovery envelope exists".to_owned());
        }
        if path_safety::has_reparse_point(&self.recovery_path) {
            return Err("Recovery envelope contains a reparse point".to_owned());
        }
        let text = fs::read_to_string(&self.recovery_path).map_err(|e| e.to_string())?;
        let envelope: RecoveryEnvelope =
            serde_json::from_str(&text).map_err(|e| format!("Invalid recovery envelope: {e}"))?;
        let key = backup_cipher::open_recovery_envelope(&envelope, recovery_code)?;
        self.write_protected_key(&key, true)?;
        if let Ok(mut guard) = self.key.lock() {
            *guard = Some(key);
        }
        Ok(true)
    }

    fn create_and_write_recovery_code(&self, key: &[u8]) -> Result<String, String> {
        let code = recovery_code::generate();
        let envelope = backup_cipher::create_recovery_envelope(key, &code)?;
        let json = serde_json::to_string_pretty(&envelope).map_err(|e| e.to_string())?;
        let temp = format!(
            "{}.{}.tmp",
            self.recovery_path,
            uuid::Uuid::new_v4().simple()
        );
        let result = (|| -> Result<(), String> {
            let mut file = fs::File::create(&temp).map_err(|e| e.to_string())?;
            file.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
            file.flush().map_err(|e| e.to_string())?;
            drop(file);
            atomic_replace(&temp, &self.recovery_path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result?;
        Ok(code)
    }

    fn write_protected_key(&self, key: &[u8], overwrite: bool) -> Result<(), String> {
        let path = Path::new(&self.key_path);
        let dir = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        if path_safety::has_reparse_point(&dir.to_string_lossy()) {
            return Err("Backup key directory contains a reparse point".to_owned());
        }
        if !overwrite && path.exists() {
            return Err("The backup key already exists".to_owned());
        }
        let protected = backup_cipher::protect_key(key)?;
        let temp = format!("{}.{}.tmp", self.key_path, uuid::Uuid::new_v4().simple());
        let result = (|| -> Result<(), String> {
            let mut file = fs::File::create(&temp).map_err(|e| e.to_string())?;
            file.write_all(&protected).map_err(|e| e.to_string())?;
            file.flush().map_err(|e| e.to_string())?;
            drop(file);
            atomic_replace(&temp, &self.key_path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }
}

pub fn atomic_replace(from: &str, to: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
        }
        const MOVEFILE_REPLACE_EXISTING: u32 = 0x1;
        const MOVEFILE_WRITE_THROUGH: u32 = 0x8;
        let mut from_wide: Vec<u16> = from.encode_utf16().collect();
        from_wide.push(0);
        let mut to_wide: Vec<u16> = to.encode_utf16().collect();
        to_wide.push(0);
        let ok = unsafe {
            MoveFileExW(
                from_wide.as_ptr(),
                to_wide.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        };
        if ok != 0 {
            return Ok(());
        }
        return Err(std::io::Error::last_os_error().to_string());
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to).map_err(|e| e.to_string())
    }
}

pub fn key_path_for_root(root: &Path) -> PathBuf {
    root.join(".key").join("backup.key")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_store_creates_and_recovers_key() {
        let dir =
            std::env::temp_dir().join(format!("oc-keystore-{}", uuid::Uuid::new_v4().simple()));
        let key_path = key_path_for_root(&dir);
        let store = BackupKeyStore::new(&key_path.to_string_lossy()).unwrap();
        assert!(!store.is_key_available());
        let key = store.get_key(true).unwrap();
        assert_eq!(key.len(), KEY_SIZE);
        assert!(store.is_key_available());
        let code = store.ensure_recovery_code(true).unwrap().unwrap();
        assert!(store.has_recovery_envelope());
        // Recover into a fresh store pointing at the same files.
        let store2 = BackupKeyStore::new(&key_path.to_string_lossy()).unwrap();
        assert!(store2.recover_key(&code).unwrap());
        assert_eq!(store2.get_key(false).unwrap(), key);
        fs::remove_dir_all(dir).ok();
    }
}

//! Encrypted backup subsystem. Port of `BackupManager`.

use async_trait::async_trait;
use base64::Engine;
use chrono::{DateTime, Utc};
use opencleaner_contracts::{
    BackupInfo, BackupInventory, BackupIssue, BackupManager as BackupManagerTrait,
    BackupUpgradeResult, CancellationToken,
};
use sha2::Digest;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::backup_cipher;
use super::backup_key_store::{atomic_replace, BackupKeyStore};
use super::path_safety;

const MAX_LISTED_BACKUPS: usize = 400;
const COPY_BUFFER: usize = 64 * 1024;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct BackupMetadata {
    #[serde(rename = "OriginalPath", alias = "original_path")]
    original_path: String,
    #[serde(rename = "OriginalHash", alias = "original_hash")]
    original_hash: String,
    #[serde(rename = "CreationDate", alias = "creation_date")]
    creation_date: DateTime<Utc>,
    #[serde(rename = "FileSize", alias = "file_size")]
    file_size: i64,
    #[serde(rename = "FileName", alias = "file_name")]
    file_name: Option<String>,
    #[serde(rename = "Encrypted", alias = "encrypted")]
    encrypted: bool,
    #[serde(rename = "Signature", alias = "signature")]
    signature: Option<String>,
}

pub struct BackupManager {
    backups_root: PathBuf,
    keys: BackupKeyStore,
    gate: Mutex<()>,
}

impl BackupManager {
    pub fn new(backups_root: Option<PathBuf>, key_path: Option<PathBuf>) -> Result<Self, String> {
        let root_was_default = backups_root.is_none();
        let root = backups_root.unwrap_or_else(crate::paths::backups_root);
        let normalized = path_safety::normalize(&root.to_string_lossy())?;
        let root_path = PathBuf::from(normalized);
        let key = key_path.unwrap_or_else(|| {
            if root_was_default {
                crate::paths::keys_path()
            } else {
                super::backup_key_store::key_path_for_root(&root_path)
            }
        });
        Ok(Self {
            backups_root: root_path,
            keys: BackupKeyStore::new(&key.to_string_lossy())?,
            gate: Mutex::new(()),
        })
    }

    pub fn backups_root(&self) -> &Path {
        &self.backups_root
    }

    pub fn quarantine_root(&self) -> PathBuf {
        self.backups_root.join("Quarantine")
    }

    fn key(&self) -> Result<Vec<u8>, String> {
        if self.keys.is_key_available() {
            self.keys.get_key(false)
        } else if self.keys.has_recovery_envelope() || self.has_encrypted_backups() {
            Err("The backup key is missing; use the recovery code".to_owned())
        } else {
            self.keys.get_key(true)
        }
    }

    fn has_encrypted_backups(&self) -> bool {
        for directory in self.enumerate_backup_directories(None) {
            let data = directory.join("data");
            if data.is_dir() {
                if let Ok(entries) = fs::read_dir(&data) {
                    if entries
                        .flatten()
                        .any(|e| e.path().extension().map(|x| x == "ocb").unwrap_or(false))
                    {
                        return true;
                    }
                }
            }
            let meta = directory.join("metadata.json");
            if meta.is_file() {
                if let Ok(text) = fs::read_to_string(&meta) {
                    if text.contains("\"encrypted\": true") || text.contains("\"Encrypted\": true")
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn create_backup_core(
        &self,
        original_path: &str,
        restore_path: Option<&str>,
    ) -> Result<BackupInfo, String> {
        let original = path_safety::normalize(original_path)?;
        if path_safety::has_reparse_point(&original)
            || path_safety::has_reparse_point(&self.backups_root.to_string_lossy())
        {
            return Err("Backup paths cannot contain symbolic links or junctions".to_owned());
        }
        let key = self.key()?;
        let backup_id = uuid::Uuid::new_v4().simple().to_string();
        let date = Utc::now().format("%Y-%m-%d").to_string();
        let backup_dir = self.backups_root.join(&date).join(&backup_id);
        let data_dir = backup_dir.join("data");
        let file_name = Path::new(&original)
            .file_name()
            .map(|x| x.to_string_lossy().into_owned())
            .unwrap_or_default();
        if file_name.is_empty() {
            return Err("Invalid source file name".to_owned());
        }
        let backup_file = data_dir.join(format!("{file_name}.ocb"));
        let result = (|| -> Result<BackupInfo, String> {
            fs::create_dir_all(&data_dir).map_err(|e| e.to_string())?;
            if path_safety::has_reparse_point(&backup_dir.to_string_lossy()) {
                return Err("Backup directory contains a reparse point".to_owned());
            }
            let mut source = fs::File::open(&original).map_err(|e| e.to_string())?;
            let mut destination = fs::File::create_new(&backup_file).map_err(|e| e.to_string())?;
            let (size, hash) = backup_cipher::encrypt(&key, &mut source, &mut destination)?;
            drop(destination);

            let created = Utc::now();
            let mut metadata = BackupMetadata {
                original_path: restore_path.unwrap_or(&original).to_owned(),
                original_hash: hash.clone(),
                creation_date: created,
                file_size: size,
                file_name: Some(file_name.clone()),
                encrypted: true,
                signature: None,
            };
            metadata.signature = Some(backup_cipher::compute_metadata_signature(
                &key,
                &metadata.original_path,
                &metadata.original_hash,
                metadata.creation_date,
                metadata.file_size,
                metadata.file_name.as_deref(),
                metadata.encrypted,
            ));
            self.write_metadata(&backup_dir, &metadata)?;
            Ok(BackupInfo {
                backup_id,
                original_path: metadata.original_path,
                backup_path: backup_file.to_string_lossy().into_owned(),
                created_at: metadata.creation_date,
                size: metadata.file_size,
                content_hash: metadata.original_hash,
            })
        })();
        if result.is_err() {
            self.delete_validated_directory(&backup_dir).ok();
        }
        result
    }

    fn write_metadata(&self, directory: &Path, metadata: &BackupMetadata) -> Result<(), String> {
        let path = directory.join("metadata.json");
        let temp = format!(
            "{}.{}.tmp",
            path.to_string_lossy(),
            uuid::Uuid::new_v4().simple()
        );
        let result = (|| -> Result<(), String> {
            let json = serde_json::to_string_pretty(metadata).map_err(|e| e.to_string())?;
            let mut f = fs::File::create(&temp).map_err(|e| e.to_string())?;
            f.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
            drop(f);
            atomic_replace(&temp, &path.to_string_lossy())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    fn read_metadata(&self, directory: &Path) -> Result<BackupMetadata, String> {
        let path = directory.join("metadata.json");
        if path_safety::has_reparse_point(&path.to_string_lossy()) {
            return Err("Linked backup metadata blocked".to_owned());
        }
        let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let metadata: BackupMetadata =
            serde_json::from_str(&text).map_err(|e| format!("Missing backup metadata: {e}"))?;
        path_safety::normalize(&metadata.original_path)?;
        if metadata.file_size < 0
            || metadata.original_hash.len() != 64
            || !metadata
                .original_hash
                .bytes()
                .all(|c| c.is_ascii_hexdigit())
        {
            return Err("Invalid backup metadata".to_owned());
        }
        let key = self.key()?;
        if let Some(signature) = &metadata.signature {
            let expected = backup_cipher::compute_metadata_signature(
                &key,
                &metadata.original_path,
                &metadata.original_hash,
                metadata.creation_date,
                metadata.file_size,
                metadata.file_name.as_deref(),
                metadata.encrypted,
            );
            let decoded = base64::engine::general_purpose::STANDARD
                .decode(signature)
                .map_err(|_| "Invalid backup metadata signature".to_owned())?;
            let expected_bytes = base64::engine::general_purpose::STANDARD
                .decode(&expected)
                .map_err(|_| "Invalid backup metadata signature".to_owned())?;
            if decoded.len() != 32 || decoded != expected_bytes {
                return Err("Backup metadata signature is invalid".to_owned());
            }
        } else if metadata.encrypted {
            return Err("Encrypted backup metadata is not signed".to_owned());
        }
        Ok(metadata)
    }

    fn backup_file_path(
        &self,
        directory: &Path,
        metadata: &BackupMetadata,
        encrypted: bool,
    ) -> Result<PathBuf, String> {
        let mut file_name = metadata
            .file_name
            .clone()
            .or_else(|| {
                Path::new(&metadata.original_path)
                    .file_name()
                    .map(|x| x.to_string_lossy().into_owned())
            })
            .unwrap_or_default();
        if file_name.trim().is_empty()
            || Path::new(&file_name)
                .file_name()
                .map(|x| x.to_string_lossy().into_owned())
                .as_deref()
                != Some(file_name.as_str())
        {
            return Err("Invalid backup file name".to_owned());
        }
        if encrypted {
            file_name.push_str(".ocb");
        }
        Ok(directory.join("data").join(file_name))
    }

    fn get_backup_file(
        &self,
        directory: &Path,
        metadata: &BackupMetadata,
    ) -> Result<PathBuf, String> {
        let file = self.backup_file_path(directory, metadata, metadata.encrypted)?;
        if path_safety::has_reparse_point(&file.to_string_lossy()) || !file.is_file() {
            return Err("Missing or linked backup data".to_owned());
        }
        Ok(file)
    }

    fn enumerate_backup_directories(&self, limit: Option<usize>) -> Vec<PathBuf> {
        if !self.backups_root.is_dir()
            || path_safety::has_reparse_point(&self.backups_root.to_string_lossy())
        {
            return Vec::new();
        }
        let mut dates: Vec<PathBuf> = match fs::read_dir(&self.backups_root) {
            Ok(entries) => entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| chrono::NaiveDate::parse_from_str(n, "%Y-%m-%d").is_ok())
                        .unwrap_or(false)
                })
                .collect(),
            Err(_) => return Vec::new(),
        };
        dates.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
        let mut result = Vec::new();
        for date_dir in dates {
            if path_safety::has_reparse_point(&date_dir.to_string_lossy()) {
                continue;
            }
            let mut ids: Vec<PathBuf> = match fs::read_dir(&date_dir) {
                Ok(entries) => entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.file_name()
                            .and_then(|n| n.to_str())
                            .map(|n| uuid::Uuid::parse_str(n).is_ok() && !n.contains('-'))
                            .unwrap_or(false)
                    })
                    .collect(),
                Err(_) => continue,
            };
            ids.sort_by_key(|p| fs::metadata(p).and_then(|m| m.created()).ok());
            ids.reverse();
            for dir in ids {
                result.push(dir);
                if let Some(max) = limit {
                    if result.len() >= max {
                        return result;
                    }
                }
            }
        }
        result
    }

    fn resolve_backup_directory(&self, backup_id: &str) -> Option<PathBuf> {
        let id = uuid::Uuid::parse_str(backup_id).ok()?.simple().to_string();
        self.enumerate_backup_directories(None)
            .into_iter()
            .find(|dir| {
                dir.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.eq_ignore_ascii_case(&id))
                    .unwrap_or(false)
                    && dir.join("metadata.json").is_file()
            })
    }

    fn delete_validated_directory(&self, directory: &Path) -> Result<(), String> {
        let normalized = path_safety::normalize(&directory.to_string_lossy())?;
        let root = self.backups_root.to_string_lossy().to_lowercase();
        if !path_safety::is_within(&normalized.to_lowercase(), &root)
            || normalized.eq_ignore_ascii_case(&root)
            || path_safety::has_reparse_point(&normalized)
        {
            return Err("Unsafe backup deletion blocked".to_owned());
        }
        if !Path::new(&normalized).is_dir() {
            return Ok(());
        }
        let mut pending = vec![PathBuf::from(&normalized)];
        while let Some(current) = pending.pop() {
            for entry in fs::read_dir(&current).map_err(|e| e.to_string())? {
                let entry = entry.map_err(|e| e.to_string())?;
                let path = entry.path();
                let meta = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
                #[cfg(windows)]
                let _ = &meta;
                if crate::platform::has_reparse_attribute(&path.to_string_lossy())
                    || meta.file_type().is_symlink()
                {
                    return Err("Linked backup entry blocked".to_owned());
                }
                if meta.is_dir() {
                    pending.push(path);
                }
            }
        }
        fs::remove_dir_all(&normalized).map_err(|e| e.to_string())
    }

    fn restore_core(&self, backup_id: &str, only_if_missing: bool) -> Result<bool, String> {
        let _gate = self.gate.lock().map_err(|_| "lock poisoned".to_owned())?;
        let directory = match self.resolve_backup_directory(backup_id) {
            Some(d) => d,
            None => return Ok(false),
        };
        let metadata = self.read_metadata(&directory)?;
        let original = path_safety::normalize(&metadata.original_path)?;
        if path_safety::is_critical(&original)
            || path_safety::is_within(&original, &self.backups_root.to_string_lossy())
        {
            return Ok(false);
        }
        let backup_file = self.get_backup_file(&directory, &metadata)?;
        if only_if_missing && Path::new(&original).exists() {
            return Ok(true);
        }
        let original_dir = Path::new(&original).parent().unwrap_or(Path::new("."));
        fs::create_dir_all(original_dir).map_err(|e| e.to_string())?;
        if path_safety::has_reparse_point(&original_dir.to_string_lossy()) {
            return Ok(false);
        }
        let staged = original_dir.join(format!(
            ".opencleaner-restore-{}.tmp",
            uuid::Uuid::new_v4().simple()
        ));
        let result = (|| -> Result<bool, String> {
            let key = self.key()?;
            let (size, hash) = {
                let mut source = fs::File::open(&backup_file).map_err(|e| e.to_string())?;
                let mut destination = fs::File::create_new(&staged).map_err(|e| e.to_string())?;
                if metadata.encrypted {
                    match backup_cipher::decrypt(&key, &mut source, &mut destination) {
                        Ok(result) => result,
                        Err(_) => return Ok(false),
                    }
                } else {
                    let mut hasher = sha2::Sha256::new();
                    let mut buf = vec![0u8; COPY_BUFFER];
                    let mut total = 0i64;
                    loop {
                        let n = source.read(&mut buf).map_err(|e| e.to_string())?;
                        if n == 0 {
                            break;
                        }
                        hasher.update(&buf[..n]);
                        destination
                            .write_all(&buf[..n])
                            .map_err(|e| e.to_string())?;
                        total += n as i64;
                    }
                    (total, hex::encode_upper(hasher.finalize()))
                }
            };
            if size != metadata.file_size || !hash.eq_ignore_ascii_case(&metadata.original_hash) {
                return Ok(false);
            }
            let staged_meta = fs::metadata(&staged).map_err(|e| e.to_string())?;
            let mut staged_file = fs::File::open(&staged).map_err(|e| e.to_string())?;
            let mut staged_hasher = sha2::Sha256::new();
            let mut buf = vec![0u8; COPY_BUFFER];
            loop {
                let n = staged_file.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                staged_hasher.update(&buf[..n]);
            }
            drop(staged_file);
            if staged_meta.len() as i64 != metadata.file_size
                || !hex::encode_upper(staged_hasher.finalize())
                    .eq_ignore_ascii_case(&metadata.original_hash)
            {
                return Ok(false);
            }
            if path_safety::is_critical(&original)
                || path_safety::has_reparse_point(&original_dir.to_string_lossy())
                || path_safety::has_reparse_point(&staged.to_string_lossy())
            {
                return Ok(false);
            }
            if !only_if_missing && Path::new(&original).exists() {
                let preserved = original_dir.join(format!(
                    ".opencleaner-preserved-{}.tmp",
                    uuid::Uuid::new_v4().simple()
                ));
                fs::rename(&original, &preserved).map_err(|e| e.to_string())?;
                if fs::rename(&staged, &original).is_err() {
                    fs::rename(&preserved, &original).ok();
                    return Err("Failed to replace restored file".to_owned());
                }
                match self.create_backup_core(&preserved.to_string_lossy(), Some(&original)) {
                    Ok(_) => {
                        fs::remove_file(&preserved).map_err(|e| e.to_string())?;
                    }
                    Err(e) => {
                        return Err(format!("Fichier restauré, mais la version précédente reste à conserver : {}: {e}", preserved.display()));
                    }
                }
            } else {
                atomic_replace(&staged.to_string_lossy(), &original)?;
            }
            Ok(true)
        })();
        if result.as_ref().map(|b| !*b).unwrap_or(true) {
            let _ = fs::remove_file(&staged);
        }
        result
    }

    fn to_info(&self, id: &str, metadata: &BackupMetadata, file: &Path) -> BackupInfo {
        BackupInfo {
            backup_id: id.to_owned(),
            original_path: metadata.original_path.clone(),
            backup_path: file.to_string_lossy().into_owned(),
            created_at: metadata.creation_date,
            size: metadata.file_size,
            content_hash: metadata.original_hash.clone(),
        }
    }

    fn quarantine(&self, directory: &Path, reason: &str) -> Result<bool, String> {
        let source = path_safety::normalize(&directory.to_string_lossy())?;
        let root = self.backups_root.to_string_lossy().to_lowercase();
        if !path_safety::is_within(&source.to_lowercase(), &root)
            || source.eq_ignore_ascii_case(&root)
            || path_safety::has_reparse_point(&source)
        {
            return Ok(false);
        }
        let quarantine_root = self.quarantine_root();
        fs::create_dir_all(&quarantine_root).map_err(|e| e.to_string())?;
        if path_safety::has_reparse_point(&quarantine_root.to_string_lossy()) {
            return Ok(false);
        }
        let mut destination =
            quarantine_root.join(source.rsplit(['\\', '/']).next().unwrap_or("backup"));
        if destination.exists() {
            destination = destination.with_file_name(format!(
                "{}-{}",
                destination
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy(),
                Utc::now().format("%Y%m%d%H%M%S")
            ));
        }
        fs::rename(&source, &destination).map_err(|e| e.to_string())?;
        let marker = serde_json::json!({ "reason": reason, "quarantined_at": Utc::now() });
        let _ = fs::write(
            destination.join("quarantine.json"),
            serde_json::to_string_pretty(&marker).unwrap_or_default(),
        );
        Ok(true)
    }
}

#[async_trait]
impl BackupManagerTrait for BackupManager {
    async fn create_backup(
        &self,
        original_path: &str,
        _ct: CancellationToken,
    ) -> Result<BackupInfo, String> {
        let _gate = self.gate.lock().map_err(|_| "lock poisoned".to_owned())?;
        self.create_backup_core(original_path, None)
    }

    async fn restore(&self, backup_id: &str, _ct: CancellationToken) -> Result<bool, String> {
        self.restore_core(backup_id, false)
    }

    async fn restore_if_missing(
        &self,
        backup_id: &str,
        _ct: CancellationToken,
    ) -> Result<bool, String> {
        self.restore_core(backup_id, true)
    }

    async fn delete_backup(&self, backup_id: &str, _ct: CancellationToken) -> Result<bool, String> {
        let _gate = self.gate.lock().map_err(|_| "lock poisoned".to_owned())?;
        let directory = match self.resolve_backup_directory(backup_id) {
            Some(d) => d,
            None => return Ok(false),
        };
        self.delete_validated_directory(&directory)?;
        if let Some(parent) = directory.parent() {
            if fs::read_dir(parent)
                .map(|mut e| e.next().is_none())
                .unwrap_or(false)
            {
                let _ = fs::remove_dir(parent);
            }
        }
        Ok(true)
    }

    async fn cleanup_old_backups(
        &self,
        max_age_seconds: i64,
        _ct: CancellationToken,
    ) -> Result<(), String> {
        if max_age_seconds <= 0 {
            return Err("maxAge must be positive".to_owned());
        }
        let _gate = self.gate.lock().map_err(|_| "lock poisoned".to_owned())?;
        let cutoff = Utc::now() - chrono::Duration::seconds(max_age_seconds);
        for directory in self.enumerate_backup_directories(None) {
            if let Ok(metadata) = self.read_metadata(&directory) {
                if metadata.creation_date < cutoff {
                    let _ = self.delete_validated_directory(&directory);
                }
            }
        }
        Ok(())
    }

    async fn get_all_backups(&self) -> Result<Vec<BackupInfo>, String> {
        Ok(self.inventory().await?.backups)
    }

    async fn inventory(&self) -> Result<BackupInventory, String> {
        if !self.backups_root.is_dir() {
            return Ok(BackupInventory {
                backups: Vec::new(),
                issues: Vec::new(),
            });
        }
        let _gate = self.gate.lock().map_err(|_| "lock poisoned".to_owned())?;
        let mut backups = Vec::new();
        let mut issues = Vec::new();
        for directory in self.enumerate_backup_directories(Some(MAX_LISTED_BACKUPS)) {
            let backup_id = directory
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            match self.read_metadata(&directory) {
                Ok(metadata) => match self.get_backup_file(&directory, &metadata) {
                    Ok(file) => {
                        let id = backup_id.clone().unwrap_or_default();
                        backups.push(self.to_info(&id, &metadata, &file));
                    }
                    Err(error) => issues.push(BackupIssue {
                        backup_id,
                        directory: directory.to_string_lossy().into_owned(),
                        reason: error,
                    }),
                },
                Err(error) => issues.push(BackupIssue {
                    backup_id,
                    directory: directory.to_string_lossy().into_owned(),
                    reason: error,
                }),
            }
            if backups.len() >= MAX_LISTED_BACKUPS {
                break;
            }
        }
        backups.sort_by(|a, b| b.created_at.cmp(&a.created_at));
        Ok(BackupInventory { backups, issues })
    }

    async fn upgrade_legacy_backups(
        &self,
        _ct: CancellationToken,
    ) -> Result<BackupUpgradeResult, String> {
        let _gate = self.gate.lock().map_err(|_| "lock poisoned".to_owned())?;
        let mut migrated = 0;
        let mut quarantined = 0;
        let key = self.key()?;
        for directory in self.enumerate_backup_directories(None) {
            let metadata = match self.read_metadata(&directory) {
                Ok(m) => m,
                Err(_) => {
                    if self
                        .quarantine(&directory, "Invalid backup metadata")
                        .unwrap_or(false)
                    {
                        quarantined += 1;
                    }
                    continue;
                }
            };
            if metadata.encrypted {
                let current = self.backup_file_path(&directory, &metadata, true)?;
                if !current.is_file() || path_safety::has_reparse_point(&current.to_string_lossy())
                {
                    if self
                        .quarantine(&directory, "Missing or linked encrypted payload")
                        .unwrap_or(false)
                    {
                        quarantined += 1;
                    }
                }
                continue;
            }
            let legacy = self.backup_file_path(&directory, &metadata, false)?;
            if !legacy.is_file() || path_safety::has_reparse_point(&legacy.to_string_lossy()) {
                if self
                    .quarantine(&directory, "Missing or linked legacy payload")
                    .unwrap_or(false)
                {
                    quarantined += 1;
                }
                continue;
            }
            let hash =
                crate::hash::compute_hash(&legacy.to_string_lossy()).map_err(|e| e.to_string())?;
            if fs::metadata(&legacy).map(|m| m.len()).unwrap_or(0) as i64 != metadata.file_size
                || !hash.eq_ignore_ascii_case(&metadata.original_hash)
            {
                if self
                    .quarantine(&directory, "Legacy backup failed integrity verification")
                    .unwrap_or(false)
                {
                    quarantined += 1;
                }
                continue;
            }
            let encrypted_path = self.backup_file_path(&directory, &metadata, true)?;
            let temp = format!(
                "{}.{}.tmp",
                encrypted_path.to_string_lossy(),
                uuid::Uuid::new_v4().simple()
            );
            {
                let mut source = fs::File::open(&legacy).map_err(|e| e.to_string())?;
                let mut destination = fs::File::create_new(&temp).map_err(|e| e.to_string())?;
                backup_cipher::encrypt(&key, &mut source, &mut destination)?;
            }
            let mut upgraded = metadata.clone();
            upgraded.encrypted = true;
            upgraded.signature = Some(backup_cipher::compute_metadata_signature(
                &key,
                &upgraded.original_path,
                &upgraded.original_hash,
                upgraded.creation_date,
                upgraded.file_size,
                upgraded.file_name.as_deref(),
                true,
            ));
            atomic_replace(&temp, &encrypted_path.to_string_lossy())?;
            self.write_metadata(&directory, &upgraded)?;
            fs::remove_file(&legacy).ok();
            migrated += 1;
        }
        Ok(BackupUpgradeResult {
            migrated,
            quarantined,
        })
    }

    async fn verify_backup(
        &self,
        backup: &BackupInfo,
        _ct: CancellationToken,
    ) -> Result<bool, String> {
        let _gate = self.gate.lock().map_err(|_| "lock poisoned".to_owned())?;
        let directory = match self.resolve_backup_directory(&backup.backup_id) {
            Some(d) => d,
            None => return Ok(false),
        };
        let metadata = self.read_metadata(&directory)?;
        if !metadata
            .original_path
            .eq_ignore_ascii_case(&backup.original_path)
            || metadata.file_size != backup.size
            || !metadata
                .original_hash
                .eq_ignore_ascii_case(&backup.content_hash)
        {
            return Ok(false);
        }
        let file = self.get_backup_file(&directory, &metadata)?;
        let mut source = fs::File::open(file).map_err(|e| e.to_string())?;
        if metadata.encrypted {
            let key = self.key()?;
            let mut sink = std::io::sink();
            match backup_cipher::decrypt(&key, &mut source, &mut sink) {
                Ok((size, hash)) => Ok(size == metadata.file_size
                    && hash.eq_ignore_ascii_case(&metadata.original_hash)),
                Err(_) => Ok(false),
            }
        } else {
            let mut hasher = sha2::Sha256::new();
            let mut buf = vec![0u8; COPY_BUFFER];
            let mut total = 0i64;
            loop {
                let n = source.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    break;
                }
                hasher.update(&buf[..n]);
                total += n as i64;
            }
            Ok(total == metadata.file_size
                && hex::encode_upper(hasher.finalize())
                    .eq_ignore_ascii_case(&metadata.original_hash))
        }
    }

    fn is_backup_key_available(&self) -> bool {
        self.keys.is_key_available()
    }
    fn has_recovery_code(&self) -> bool {
        self.keys.has_recovery_envelope()
    }
    fn quarantine_root(&self) -> String {
        self.quarantine_root().to_string_lossy().into_owned()
    }

    async fn ensure_recovery_code(&self, _ct: CancellationToken) -> Result<Option<String>, String> {
        if !self.keys.is_key_available()
            && (self.keys.has_recovery_envelope() || self.has_encrypted_backups())
        {
            return Err("The backup key is missing; use the recovery code".to_owned());
        }
        self.keys.ensure_recovery_code(true)
    }

    async fn regenerate_recovery_code(&self, _ct: CancellationToken) -> Result<String, String> {
        if !self.keys.is_key_available() {
            return Err("The backup key is missing; use the recovery code".to_owned());
        }
        self.keys.regenerate_recovery_code()
    }

    async fn recover_key(
        &self,
        recovery_code: &str,
        _ct: CancellationToken,
    ) -> Result<bool, String> {
        let _gate = self.gate.lock().map_err(|_| "lock poisoned".to_owned())?;
        if recovery_code.trim().is_empty() {
            return Ok(false);
        }
        self.keys.recover_key(recovery_code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn backup_create_verify_restore_delete_roundtrip() {
        let unique = uuid::Uuid::new_v4().simple();
        let root = std::env::temp_dir().join(format!("oc-backup-{unique}"));
        let source = std::env::temp_dir().join(format!("oc-backup-source-{unique}.txt"));
        let key_path = root.join(".key").join("backup.key");
        let manager = BackupManager::new(Some(root.clone()), Some(key_path)).unwrap();
        fs::create_dir_all(&root).unwrap();
        fs::write(&source, b"important content that must survive").unwrap();
        let ct = CancellationToken::new();
        let info =
            futures_lite_block_on(manager.create_backup(&source.to_string_lossy(), ct.clone()))
                .unwrap();
        assert!(futures_lite_block_on(manager.verify_backup(&info, ct.clone())).unwrap());
        fs::remove_file(&source).unwrap();
        assert!(futures_lite_block_on(manager.restore(&info.backup_id, ct.clone())).unwrap());
        assert_eq!(
            fs::read(&source).unwrap(),
            b"important content that must survive"
        );
        assert_eq!(
            futures_lite_block_on(manager.get_all_backups())
                .unwrap()
                .len(),
            1
        );
        assert!(futures_lite_block_on(manager.delete_backup(&info.backup_id, ct)).unwrap());
        let _ = fs::remove_file(&source);
        fs::remove_dir_all(root).ok();
    }

    // Minimal executor for futures that contain no real awaits.
    fn futures_lite_block_on<F: std::future::Future>(f: F) -> F::Output {
        use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
        fn noop(_: *const ()) {}
        fn clone(p: *const ()) -> RawWaker {
            RawWaker::new(p, &VTABLE)
        }
        static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
        let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
        let mut cx = Context::from_waker(&waker);
        let mut f = Box::pin(f);
        loop {
            match f.as_mut().poll(&mut cx) {
                Poll::Ready(v) => return v,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }
}

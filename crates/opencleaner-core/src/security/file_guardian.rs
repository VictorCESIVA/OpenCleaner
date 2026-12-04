//! Guarded file deletion. Port of `FileGuardian` + `FileDeletionHandle`.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use opencleaner_contracts::{BackupManager, CancellationToken, FileEntry, OperationResult};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::exclusions;
use super::path_safety;
use crate::hash;
use crate::transactions;

/// Trait consumed by the plugins, mirroring the C# `IFileGuardian`.
#[async_trait]
pub trait FileGuardianTrait: Send + Sync {
    fn is_system_critical_path(&self, path: &str) -> bool;
    fn is_system_critical_path_for_scan(&self, path: &str) -> bool;
    fn is_file_locked(&self, path: &str) -> bool;
    async fn safe_delete(
        &self,
        path: &str,
        create_backup: bool,
        ct: CancellationToken,
    ) -> OperationResult;
    async fn safe_clean_directory(
        &self,
        dir: &str,
        pattern: &str,
        recursive: bool,
        ct: CancellationToken,
    ) -> OperationResult;
}

pub struct FileGuardian {
    backups: Arc<dyn BackupManager>,
    protected_roots: Vec<PathBuf>,
}

impl FileGuardian {
    pub fn new(backups: Arc<dyn BackupManager>) -> Self {
        let root = PathBuf::from(backups.quarantine_root())
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        Self {
            backups,
            protected_roots: vec![root],
        }
    }

    pub fn with_protected_roots(backups: Arc<dyn BackupManager>, roots: Vec<PathBuf>) -> Self {
        Self {
            backups,
            protected_roots: roots,
        }
    }

    fn is_within_backups(&self, normalized: &str) -> bool {
        self.protected_roots.iter().any(|root| {
            path_safety::is_within(
                &normalized.to_lowercase(),
                &root.to_string_lossy().to_lowercase(),
            )
        })
    }

    pub fn is_system_critical_path(&self, path: &str) -> bool {
        if exclusions::is_excluded(path) || path_safety::is_critical(path) {
            return true;
        }
        match path_safety::normalize(path) {
            Ok(p) => self.is_within_backups(&p),
            Err(_) => true,
        }
    }

    pub fn is_system_critical_path_for_scan(&self, path: &str) -> bool {
        if exclusions::is_excluded(path) || path_safety::is_critical_ex(path, false) {
            return true;
        }
        match path_safety::normalize(path) {
            Ok(p) => self.is_within_backups(&p),
            Err(_) => true,
        }
    }

    pub fn is_file_locked(&self, path: &str) -> bool {
        let p = Path::new(path);
        if !p.is_file() {
            return false;
        }
        // C# opens with FileShare.None to detect another process holding the
        // file. VerifiedFile uses share mode 0 as well, so a successful open
        // proves the file can later be locked for the verified delete.
        crate::platform::VerifiedFile::open(path, false).is_err()
    }

    pub async fn safe_delete(
        &self,
        path: &str,
        create_backup: bool,
        ct: CancellationToken,
    ) -> OperationResult {
        ct.throw_if_cancelled().ok();
        if ct.is_cancelled() {
            return OperationResult::failure("Cancelled", uuid::Uuid::new_v4());
        }
        let create_backup = create_backup && transactions::create_backup_enabled();
        let transaction_id = uuid::Uuid::new_v4();
        let failure = |msg: &str| OperationResult::failure(msg, transaction_id);

        if exclusions::is_excluded(path) {
            return failure("Path excluded by user policy");
        }
        if self.is_system_critical_path(path) {
            return failure("System critical or unsafe path blocked");
        }
        let path = match path_safety::normalize(path) {
            Ok(p) => p,
            Err(_) => return failure("Invalid path"),
        };
        let path_str = path.as_str();

        if !Path::new(path_str).is_file() {
            return failure("File not found");
        }
        if self.is_file_locked(path_str) {
            return failure("File is locked or inaccessible");
        }

        let meta = match fs::metadata(path_str) {
            Ok(m) => m,
            Err(e) => return failure(&format!("Delete failed: {e}")),
        };
        let content_hash = match hash::compute_hash(path_str) {
            Ok(h) => h,
            Err(e) => return failure(&format!("Delete failed: {e}")),
        };
        let last_access = meta
            .accessed()
            .map(DateTime::<Utc>::from)
            .unwrap_or_else(|_| Utc::now());
        let original = FileEntry {
            path: path_str.to_owned(),
            size: meta.len() as i64,
            last_access_time: last_access,
            content_hash: content_hash.clone(),
        };

        let mut backup_path: Option<String> = None;
        let mut backup_id: Option<String> = None;
        if create_backup {
            let backup = match self.backups.create_backup(path_str, ct.clone()).await {
                Ok(b) => b,
                Err(e) => return failure(&format!("Backup failed, aborting delete: {e}")),
            };
            backup_path = Some(backup.backup_path.clone());
            backup_id = Some(backup.backup_id.clone());
            let backup_meta_ok = backup.size == original.size
                && backup
                    .content_hash
                    .eq_ignore_ascii_case(&original.content_hash)
                && Path::new(&backup.backup_path).is_file();
            let verified = if backup_meta_ok {
                self.backups
                    .verify_backup(&backup, ct.clone())
                    .await
                    .unwrap_or(false)
            } else {
                false
            };
            if !verified {
                return failure("Backup verification failed, aborting delete");
            }
        }

        if ct.is_cancelled() {
            return failure("Cancelled");
        }
        if self.is_system_critical_path(path_str) {
            return failure("Path became unsafe before delete");
        }

        // Re-open the exact file with an exclusive handle and re-verify its
        // identity immediately before deletion (TOCTOU defence). Deletion is
        // performed through that handle, like C# `FileDeletionHandle`.
        let mut verified = match crate::platform::VerifiedFile::open(path_str, false) {
            Ok(file) => file,
            Err(error) => return failure(&format!("Cannot lock file for deletion: {error}")),
        };
        if !path_safety::is_same_path(
            path_safety::strip_verbatim(verified.resolved_path()),
            path_str,
        ) {
            return failure("Resolved file target changed, aborting delete");
        }
        if verified.size().map(|size| size as i64).unwrap_or(-1) != original.size
            || !verified
                .hash()
                .map(|hash| hash.eq_ignore_ascii_case(&original.content_hash))
                .unwrap_or(false)
        {
            return failure("File changed before delete, aborting delete");
        }
        if self.is_system_critical_path(path_str) {
            return failure("Path became unsafe before delete");
        }

        let result = OperationResult {
            success: true,
            message: "Deleted successfully".to_owned(),
            transaction_id,
            original_file: Some(original.clone()),
            backup_path: backup_path.clone(),
            items_processed: Some(1),
            bytes_recovered: if backup_path.is_none() {
                Some(original.size)
            } else {
                Some(0)
            },
            backup_id,
        };
        // Persist the recovery entry before the irreversible step. A journal
        // write failure aborts the deletion instead of losing rollback data.
        if let Err(error) = transactions::stage(result.clone()) {
            return failure(&format!("Journal write failed, aborting delete: {error}"));
        }

        match verified.delete() {
            Ok(()) => result,
            Err(e) => failure(&format!("Delete failed: {e}")),
        }
    }

    pub async fn safe_clean_directory(
        &self,
        dir: &str,
        pattern: &str,
        recursive: bool,
        ct: CancellationToken,
    ) -> OperationResult {
        let transaction_id = uuid::Uuid::new_v4();
        if exclusions::is_excluded(dir) {
            return OperationResult {
                success: false,
                message: "Directory excluded by user policy".to_owned(),
                transaction_id,
                original_file: None,
                backup_path: None,
                items_processed: Some(0),
                bytes_recovered: Some(0),
                backup_id: None,
            };
        }
        if self.is_system_critical_path(dir) {
            return OperationResult::failure(
                "System critical or unsafe directory blocked",
                transaction_id,
            );
        }
        if !Path::new(dir).is_dir() {
            return OperationResult::failure("Directory not found", transaction_id);
        }
        let mut cleaned = 0i32;
        let mut failures = 0i32;
        let mut recovered = 0i64;
        let files = enumerate_safe_files(dir, pattern, recursive, self);
        for file in files {
            if ct.is_cancelled() {
                break;
            }
            let r = self.safe_delete(&file, true, ct.clone()).await;
            if r.success {
                cleaned += r.items_processed.unwrap_or(0);
                recovered += r.bytes_recovered.unwrap_or(0);
            } else {
                failures += 1;
            }
        }
        OperationResult {
            success: failures == 0,
            message: format!("Cleaned {cleaned} files; {failures} failures"),
            transaction_id,
            original_file: None,
            backup_path: None,
            items_processed: Some(cleaned),
            bytes_recovered: Some(recovered),
            backup_id: None,
        }
    }
}

fn enumerate_safe_files(
    dir: &str,
    pattern: &str,
    recursive: bool,
    guardian: &FileGuardian,
) -> Vec<String> {
    let mut result = Vec::new();
    let mut pending = vec![PathBuf::from(dir)];
    while let Some(current) = pending.pop() {
        if guardian.is_system_critical_path(&current.to_string_lossy()) {
            continue;
        }
        let entries = match fs::read_dir(&current) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_dir = path.is_dir();
            let is_link = fs::symlink_metadata(&path)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true);
            if is_link {
                continue;
            }
            if is_dir {
                if recursive {
                    pending.push(path);
                }
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if glob_matches(&name, pattern) {
                result.push(path.to_string_lossy().into_owned());
            }
        }
    }
    result
}

/// Minimal `*` / `?` glob matcher — sufficient for the patterns used by the
/// cleaner plugins (`*`, `*.log`, `*.pf`, `Cookies`, etc.).
pub fn glob_matches(name: &str, pattern: &str) -> bool {
    fn go(name: &[u8], pat: &[u8]) -> bool {
        if pat.is_empty() {
            return name.is_empty();
        }
        match pat[0] {
            b'*' => go(name, &pat[1..]) || (!name.is_empty() && go(&name[1..], pat)),
            b'?' => !name.is_empty() && go(&name[1..], &pat[1..]),
            c => !name.is_empty() && name[0].eq_ignore_ascii_case(&c) && go(&name[1..], &pat[1..]),
        }
    }
    go(name.as_bytes(), pattern.as_bytes())
}

#[async_trait]
impl FileGuardianTrait for FileGuardian {
    fn is_system_critical_path(&self, path: &str) -> bool {
        FileGuardian::is_system_critical_path(self, path)
    }
    fn is_system_critical_path_for_scan(&self, path: &str) -> bool {
        FileGuardian::is_system_critical_path_for_scan(self, path)
    }
    fn is_file_locked(&self, path: &str) -> bool {
        FileGuardian::is_file_locked(self, path)
    }
    async fn safe_delete(
        &self,
        path: &str,
        create_backup: bool,
        ct: CancellationToken,
    ) -> OperationResult {
        FileGuardian::safe_delete(self, path, create_backup, ct).await
    }
    async fn safe_clean_directory(
        &self,
        dir: &str,
        pattern: &str,
        recursive: bool,
        ct: CancellationToken,
    ) -> OperationResult {
        FileGuardian::safe_clean_directory(self, dir, pattern, recursive, ct).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use opencleaner_contracts::{
        BackupInfo, BackupManager as BackupManagerTrait, BackupUpgradeResult,
    };

    struct NoopBackups;

    #[async_trait]
    impl BackupManagerTrait for NoopBackups {
        async fn create_backup(
            &self,
            path: &str,
            _ct: CancellationToken,
        ) -> Result<BackupInfo, String> {
            Ok(BackupInfo {
                backup_id: uuid::Uuid::new_v4().simple().to_string(),
                original_path: path.to_owned(),
                backup_path: format!("{path}.ocb"),
                created_at: Utc::now(),
                size: 0,
                content_hash: String::new(),
            })
        }
        async fn restore(&self, _id: &str, _ct: CancellationToken) -> Result<bool, String> {
            Ok(true)
        }
        async fn restore_if_missing(
            &self,
            _id: &str,
            _ct: CancellationToken,
        ) -> Result<bool, String> {
            Ok(true)
        }
        async fn delete_backup(&self, _id: &str, _ct: CancellationToken) -> Result<bool, String> {
            Ok(true)
        }
        async fn cleanup_old_backups(
            &self,
            _age: i64,
            _ct: CancellationToken,
        ) -> Result<(), String> {
            Ok(())
        }
        async fn get_all_backups(&self) -> Result<Vec<BackupInfo>, String> {
            Ok(Vec::new())
        }
        async fn upgrade_legacy_backups(
            &self,
            _ct: CancellationToken,
        ) -> Result<BackupUpgradeResult, String> {
            Ok(BackupUpgradeResult {
                migrated: 0,
                quarantined: 0,
            })
        }
        async fn verify_backup(
            &self,
            _b: &BackupInfo,
            _ct: CancellationToken,
        ) -> Result<bool, String> {
            Ok(true)
        }
        fn is_backup_key_available(&self) -> bool {
            true
        }
        fn has_recovery_code(&self) -> bool {
            false
        }
        fn quarantine_root(&self) -> String {
            crate::paths::backups_root()
                .join("Quarantine")
                .to_string_lossy()
                .into_owned()
        }
        async fn ensure_recovery_code(
            &self,
            _ct: CancellationToken,
        ) -> Result<Option<String>, String> {
            Ok(None)
        }
        async fn regenerate_recovery_code(&self, _ct: CancellationToken) -> Result<String, String> {
            Ok(String::new())
        }
        async fn recover_key(&self, _code: &str, _ct: CancellationToken) -> Result<bool, String> {
            Ok(true)
        }
    }

    #[test]
    fn glob_matcher_handles_wildcards() {
        assert!(glob_matches("thumbcache_1.db", "thumbcache_*.db"));
        assert!(glob_matches("a.pf", "*.pf"));
        assert!(!glob_matches("a.txt", "*.pf"));
        assert!(glob_matches("LOG.TXT", "*.txt"));
    }

    #[test]
    fn guardian_refuses_critical_paths_and_deletes_temp_file() {
        let guardian = FileGuardian::new(Arc::new(NoopBackups));
        assert!(guardian.is_system_critical_path(r"C:\Windows\System32\drivers\etc\hosts"));
        assert!(guardian.is_system_critical_path(r"C:\pagefile.sys"));

        let path =
            std::env::temp_dir().join(format!("oc-guardian-{}.txt", uuid::Uuid::new_v4().simple()));
        fs::write(&path, b"guarded content").unwrap();
        let path = path.to_string_lossy().into_owned();
        assert!(!guardian.is_system_critical_path(&path));
        let result = crate::transactions::futures_block_on(guardian.safe_delete(
            &path,
            false,
            CancellationToken::new(),
        ));
        assert!(result.success, "delete failed: {}", result.message);
        assert!(!Path::new(&path).exists());
    }
}

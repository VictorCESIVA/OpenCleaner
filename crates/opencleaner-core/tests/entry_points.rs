//! End-to-end checks at the service entry points: guarded deletion, backup
//! refusal, exclusions, journal concurrency and partial recovery.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use opencleaner_contracts::{
    BackupInfo, BackupManager, BackupUpgradeResult, CancellationToken, OperationResult,
};
use opencleaner_core::security::exclusions;
use opencleaner_core::security::FileGuardianTrait;
use opencleaner_core::transactions::{
    futures_block_on, init_manager, CleanupTransactionScope, TransactionManager, TransactionState,
};
use opencleaner_core::{BackupManager as FileBackupManager, FileGuardian};

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "oc-entry-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct RefusingBackup;

#[async_trait]
impl BackupManager for RefusingBackup {
    async fn create_backup(&self, _: &str, _: CancellationToken) -> Result<BackupInfo, String> {
        Err("disque plein".to_owned())
    }
    async fn restore(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(false)
    }
    async fn restore_if_missing(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(false)
    }
    async fn delete_backup(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(false)
    }
    async fn cleanup_old_backups(&self, _: i64, _: CancellationToken) -> Result<(), String> {
        Ok(())
    }
    async fn get_all_backups(&self) -> Result<Vec<BackupInfo>, String> {
        Ok(Vec::new())
    }
    async fn upgrade_legacy_backups(
        &self,
        _: CancellationToken,
    ) -> Result<BackupUpgradeResult, String> {
        Ok(BackupUpgradeResult {
            migrated: 0,
            quarantined: 0,
        })
    }
    async fn verify_backup(&self, _: &BackupInfo, _: CancellationToken) -> Result<bool, String> {
        Ok(false)
    }
    fn is_backup_key_available(&self) -> bool {
        true
    }
    fn has_recovery_code(&self) -> bool {
        true
    }
    fn quarantine_root(&self) -> String {
        "C:\\__oc_test_quarantine__".to_owned()
    }
    async fn ensure_recovery_code(&self, _: CancellationToken) -> Result<Option<String>, String> {
        Ok(None)
    }
    async fn regenerate_recovery_code(&self, _: CancellationToken) -> Result<String, String> {
        Ok(String::new())
    }
    async fn recover_key(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(false)
    }
}

fn real_guardian(root: &Path) -> (Arc<FileBackupManager>, Arc<dyn FileGuardianTrait>) {
    let backups = Arc::new(
        FileBackupManager::new(Some(root.join("Backups")), Some(root.join("key"))).unwrap(),
    );
    let guardian: Arc<dyn FileGuardianTrait> = Arc::new(FileGuardian::new(backups.clone()));
    (backups, guardian)
}

#[test]
fn deletion_with_backup_creates_verified_copy_and_restores_it() {
    let temp = TempDir::new("with-backup");
    let file = temp.path().join("keep.txt");
    fs::write(&file, b"precious content").unwrap();
    let (backups, guardian) = real_guardian(temp.path());
    let ct = CancellationToken::new();
    let result = futures_block_on(guardian.safe_delete(&file.to_string_lossy(), true, ct.clone()));
    assert!(result.success, "{}", result.message);
    assert!(!file.exists());
    let stored = futures_block_on(backups.get_all_backups()).unwrap();
    assert_eq!(stored.len(), 1);
    assert!(futures_block_on(backups.verify_backup(&stored[0], ct.clone())).unwrap());
    assert!(futures_block_on(backups.restore(&stored[0].backup_id, ct)).unwrap());
    assert_eq!(fs::read(&file).unwrap(), b"precious content");
}

#[test]
fn deletion_without_backup_is_explicit_permanent_and_refused_when_backup_fails() {
    let temp = TempDir::new("no-backup");
    let file = temp.path().join("permanent.txt");
    fs::write(&file, b"delete me").unwrap();
    let (_, guardian) = real_guardian(temp.path());
    let result = futures_block_on(guardian.safe_delete(
        &file.to_string_lossy(),
        false,
        CancellationToken::new(),
    ));
    assert!(result.success, "{}", result.message);
    assert!(!file.exists());
    assert_eq!(result.bytes_recovered, Some(9));

    let refused = temp.path().join("refused.txt");
    fs::write(&refused, b"must remain").unwrap();
    let refusing = FileGuardian::new(Arc::new(RefusingBackup));
    let result = futures_block_on(refusing.safe_delete(
        &refused.to_string_lossy(),
        true,
        CancellationToken::new(),
    ));
    assert!(!result.success);
    assert!(refused.exists(), "file deleted after backup failure");
    assert_eq!(fs::read(&refused).unwrap(), b"must remain");
}

#[test]
fn excluded_path_is_refused_before_backup_or_delete() {
    let temp = TempDir::new("excluded");
    let file = temp.path().join("excluded.txt");
    fs::write(&file, b"keep").unwrap();
    let _guard = exclusions::override_for_tests([temp.path().to_string_lossy().into_owned()]);
    let (backups, guardian) = real_guardian(temp.path());
    let result = futures_block_on(guardian.safe_delete(
        &file.to_string_lossy(),
        true,
        CancellationToken::new(),
    ));
    assert!(!result.success);
    assert!(result.message.contains("excluded"));
    assert!(file.exists());
    assert!(futures_block_on(backups.get_all_backups())
        .unwrap()
        .is_empty());
}

#[test]
fn journal_lock_prevents_a_second_writer_and_preserves_both_files() {
    let temp = TempDir::new("journal-lock");
    let journal = temp.path().join("transactions.rust.json");
    let first = TransactionManager::new(Some(journal.clone()));
    assert!(first.begin(true).is_ok());
    let second = TransactionManager::new(Some(journal.clone()));
    assert!(second.begin(true).is_err());
    assert!(!second.status().is_writable());
    let text = fs::read_to_string(&journal).unwrap();
    assert!(text.contains("\"Pending\""));
    drop(first);
    // The journal remains fully readable after the writer exited.
    let third = TransactionManager::new(Some(journal.clone()));
    assert!(third.begin(true).is_ok());
}

struct PartialRestore;

#[async_trait]
impl BackupManager for PartialRestore {
    async fn create_backup(&self, _: &str, _: CancellationToken) -> Result<BackupInfo, String> {
        Err("unused".to_owned())
    }
    async fn restore(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(false)
    }
    async fn restore_if_missing(&self, id: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(id == "ok")
    }
    async fn delete_backup(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(false)
    }
    async fn cleanup_old_backups(&self, _: i64, _: CancellationToken) -> Result<(), String> {
        Ok(())
    }
    async fn get_all_backups(&self) -> Result<Vec<BackupInfo>, String> {
        Ok(Vec::new())
    }
    async fn upgrade_legacy_backups(
        &self,
        _: CancellationToken,
    ) -> Result<BackupUpgradeResult, String> {
        Ok(BackupUpgradeResult {
            migrated: 0,
            quarantined: 0,
        })
    }
    async fn verify_backup(&self, _: &BackupInfo, _: CancellationToken) -> Result<bool, String> {
        Ok(false)
    }
    fn is_backup_key_available(&self) -> bool {
        false
    }
    fn has_recovery_code(&self) -> bool {
        false
    }
    fn quarantine_root(&self) -> String {
        "C:\\__oc_test_quarantine__".to_owned()
    }
    async fn ensure_recovery_code(&self, _: CancellationToken) -> Result<Option<String>, String> {
        Ok(None)
    }
    async fn regenerate_recovery_code(&self, _: CancellationToken) -> Result<String, String> {
        Ok(String::new())
    }
    async fn recover_key(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(false)
    }
}

#[test]
fn partial_rollback_is_reported_as_failure_not_rolled_back() {
    let temp = TempDir::new("partial");
    let journal = temp.path().join("transactions.rust.json");
    init_manager(Arc::new(TransactionManager::new(Some(journal.clone()))));
    let manager = opencleaner_core::transactions::manager().unwrap().clone();
    let id = manager.begin(true).unwrap();
    manager
        .stage(
            &id,
            OperationResult {
                success: true,
                message: "success".to_owned(),
                transaction_id: uuid::Uuid::nil(),
                original_file: None,
                backup_path: None,
                items_processed: Some(1),
                bytes_recovered: Some(0),
                backup_id: Some("ok".to_owned()),
            },
        )
        .unwrap();
    manager
        .stage(
            &id,
            OperationResult {
                success: true,
                message: "success".to_owned(),
                transaction_id: uuid::Uuid::nil(),
                original_file: None,
                backup_path: None,
                items_processed: Some(1),
                bytes_recovered: Some(0),
                backup_id: Some("missing".to_owned()),
            },
        )
        .unwrap();
    let error = manager.rollback(&id, &PartialRestore).unwrap_err();
    assert!(error.contains("Rollback incomplete"));
    assert_eq!(manager.state(&id), Some(TransactionState::Failed));
    let persisted = fs::read_to_string(&journal).unwrap();
    assert!(persisted.contains("\"Failed\""));

    // A no-backup transaction keeps permanent deletions committed.
    let scope = CleanupTransactionScope::begin(false).unwrap();
    let permanent_id = scope.id().to_owned();
    opencleaner_core::transactions::stage(OperationResult {
        success: true,
        message: "success".to_owned(),
        transaction_id: uuid::Uuid::nil(),
        original_file: None,
        backup_path: None,
        items_processed: Some(1),
        bytes_recovered: Some(3),
        backup_id: None,
    })
    .unwrap();
    scope.commit().unwrap();
    assert_eq!(
        manager.state(&permanent_id),
        Some(TransactionState::Committed)
    );
}

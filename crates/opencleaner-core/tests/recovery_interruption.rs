//! Simulated interruption: an uncommitted transaction survives a restart in
//! the journal, is listed for recovery, and only becomes RolledBack after the
//! backup was actually restored.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use opencleaner_contracts::{
    BackupInfo, BackupManager, BackupUpgradeResult, CancellationToken, OperationResult,
};
use opencleaner_core::transactions::{
    CleanupTransactionScope, TransactionManager, TransactionState,
};

struct RestoreOk;

#[async_trait]
impl BackupManager for RestoreOk {
    async fn create_backup(&self, _: &str, _: CancellationToken) -> Result<BackupInfo, String> {
        Err("unused".to_owned())
    }
    async fn restore(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(true)
    }
    async fn restore_if_missing(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(true)
    }
    async fn delete_backup(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
        Ok(true)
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
        Ok(true)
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

#[test]
fn interrupted_scope_is_pending_after_restart_then_rolls_back() {
    let dir =
        std::env::temp_dir().join(format!("oc-interruption-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(&dir).unwrap();
    let journal: PathBuf = dir.join("transactions.rust.json");

    let first = TransactionManager::new(Some(journal.clone()));
    let id = first.begin(true).unwrap();
    first
        .stage(
            &id,
            OperationResult {
                success: true,
                message: "Deleted successfully".to_owned(),
                transaction_id: uuid::Uuid::nil(),
                original_file: None,
                backup_path: None,
                items_processed: Some(1),
                bytes_recovered: Some(0),
                backup_id: Some("backup-1".to_owned()),
            },
        )
        .unwrap();
    // An uncommitted scope is dropped as if the process had stopped.
    drop(first);

    let second = TransactionManager::new(Some(journal.clone()));
    let pending = second.unfinished_details();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].0, id);
    assert_eq!(second.state(&id), Some(TransactionState::Pending));

    let report = second.rollback(&id, &RestoreOk).unwrap();
    assert!(report.rolled_back);
    assert_eq!(report.restored, vec!["backup-1".to_owned()]);
    assert_eq!(second.state(&id), Some(TransactionState::RolledBack));
    assert!(second.unfinished_details().is_empty());

    let stored = fs::read_to_string(&journal).unwrap();
    assert!(stored.contains("\"RolledBack\""));
    drop(second);
    fs::remove_dir_all(dir).ok();
}

#[test]
fn dropped_scope_does_not_commit_implicitly() {
    let dir = std::env::temp_dir().join(format!(
        "oc-interruption-scope-{}",
        uuid::Uuid::new_v4().simple()
    ));
    fs::create_dir_all(&dir).unwrap();
    let journal = dir.join("transactions.rust.json");
    let manager = Arc::new(TransactionManager::new(Some(journal)));
    opencleaner_core::transactions::init_manager(manager.clone());
    let scope = CleanupTransactionScope::begin(true).unwrap();
    let id = scope.id().to_owned();
    drop(scope);
    assert_eq!(manager.state(&id), Some(TransactionState::Pending));
    assert_eq!(manager.unfinished(), vec![id]);
    drop(manager);
    fs::remove_dir_all(dir).ok();
}

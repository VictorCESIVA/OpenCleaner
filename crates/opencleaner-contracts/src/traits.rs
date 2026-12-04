//!Traits ported from the C# contracts assembly. `async_trait` is used so the
//!interfaces stay object safe (`dyn ICleanerPlugin`), matching C#'s interface
//!references which are passed around everywhere in the original code.

use async_trait::async_trait;

use crate::{
    cancel::{CancellationToken, ProgressFn},
    model::{BackupInfo, BackupInventory, BackupUpgradeResult, CleanableItem, OperationResult},
};

/// Backup subsystem contract. Mirrors `OpenCleaner.Contracts.IBackupManager`.
#[async_trait]
pub trait BackupManager: Send + Sync {
    async fn create_backup(
        &self,
        original_path: &str,
        ct: CancellationToken,
    ) -> Result<BackupInfo, String>;

    async fn restore(&self, backup_id: &str, ct: CancellationToken) -> Result<bool, String>;
    async fn restore_if_missing(
        &self,
        backup_id: &str,
        ct: CancellationToken,
    ) -> Result<bool, String>;
    async fn delete_backup(&self, backup_id: &str, ct: CancellationToken) -> Result<bool, String>;
    async fn cleanup_old_backups(
        &self,
        max_age_seconds: i64,
        ct: CancellationToken,
    ) -> Result<(), String>;
    async fn get_all_backups(&self) -> Result<Vec<BackupInfo>, String>;
    /// Detailed inventory. Implementations should return unreadable entries as
    /// issues rather than hiding them; the default keeps simple test doubles
    /// working.
    async fn inventory(&self) -> Result<BackupInventory, String> {
        Ok(BackupInventory {
            backups: self.get_all_backups().await?,
            issues: Vec::new(),
        })
    }
    async fn upgrade_legacy_backups(
        &self,
        ct: CancellationToken,
    ) -> Result<BackupUpgradeResult, String>;
    async fn verify_backup(
        &self,
        backup: &BackupInfo,
        ct: CancellationToken,
    ) -> Result<bool, String>;

    fn is_backup_key_available(&self) -> bool;
    fn has_recovery_code(&self) -> bool;
    fn quarantine_root(&self) -> String;

    async fn ensure_recovery_code(&self, ct: CancellationToken) -> Result<Option<String>, String>;
    async fn regenerate_recovery_code(&self, ct: CancellationToken) -> Result<String, String>;
    async fn recover_key(&self, recovery_code: &str, ct: CancellationToken)
        -> Result<bool, String>;
}

/// Cleaner plugin contract. Mirrors `OpenCleaner.Contracts.ICleanerPlugin`.
#[async_trait]
pub trait CleanerPlugin: Send + Sync {
    fn id(&self) -> &str;
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn category(&self) -> crate::model::PluginCategory;
    fn max_risk_level(&self) -> crate::model::RiskLevel;
    fn is_available(&self) -> bool;
    fn requires_admin(&self) -> bool;

    /// Read-only analysis — never deletes anything.
    async fn analyze(
        &self,
        progress: Option<ProgressFn>,
        ct: CancellationToken,
    ) -> Result<Vec<CleanableItem>, String>;

    /// Deletion via the shared, guarded backup manager.
    async fn clean(
        &self,
        items: &[CleanableItem],
        backup_manager: &dyn BackupManager,
        progress: Option<ProgressFn>,
        ct: CancellationToken,
    ) -> Result<OperationResult, String>;
}

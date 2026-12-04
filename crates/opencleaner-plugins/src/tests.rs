//! Fast, filesystem-isolated tests. No async runtime is needed: the guarded
//! operations only await immediately-ready futures, so the core's tiny
//! `futures_block_on` executor is enough.

use crate::base::{SafeFileCleaner, ScanTarget};
use crate::{DuplicateFinderPlugin, PluginRegistry, PLUGIN_IDS};
use async_trait::async_trait;
use chrono::Utc;
use opencleaner_contracts::{
    BackupInfo, BackupManager, BackupUpgradeResult, CancellationToken, CleanerPlugin, ItemType,
    PluginCategory, RiskLevel,
};
use opencleaner_core::hash::compute_hash;
use opencleaner_core::security::exclusions;
use opencleaner_core::security::{FileGuardian, FileGuardianTrait};
use opencleaner_core::transactions::futures_block_on;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use uuid::Uuid;

/// No-op backup manager: reports a successful backup whose path is the
/// original file itself, which satisfies the guardian's verification checks.
struct FakeBackup;

#[async_trait]
impl BackupManager for FakeBackup {
    async fn create_backup(
        &self,
        original_path: &str,
        _ct: CancellationToken,
    ) -> Result<BackupInfo, String> {
        Ok(BackupInfo {
            backup_id: Uuid::new_v4().to_string(),
            original_path: original_path.to_owned(),
            backup_path: original_path.to_owned(),
            created_at: Utc::now(),
            size: fs::metadata(original_path)
                .map(|meta| meta.len() as i64)
                .unwrap_or(0),
            content_hash: compute_hash(original_path).unwrap_or_default(),
        })
    }
    async fn restore(&self, _backup_id: &str, _ct: CancellationToken) -> Result<bool, String> {
        Ok(true)
    }
    async fn restore_if_missing(
        &self,
        _backup_id: &str,
        _ct: CancellationToken,
    ) -> Result<bool, String> {
        Ok(true)
    }
    async fn delete_backup(
        &self,
        _backup_id: &str,
        _ct: CancellationToken,
    ) -> Result<bool, String> {
        Ok(true)
    }
    async fn cleanup_old_backups(
        &self,
        _max_age_seconds: i64,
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
        _backup: &BackupInfo,
        _ct: CancellationToken,
    ) -> Result<bool, String> {
        Ok(true)
    }
    fn is_backup_key_available(&self) -> bool {
        true
    }
    fn has_recovery_code(&self) -> bool {
        true
    }
    fn quarantine_root(&self) -> String {
        "C:\\__opencleaner_test_quarantine__".to_owned()
    }
    async fn ensure_recovery_code(&self, _ct: CancellationToken) -> Result<Option<String>, String> {
        Ok(Some("test-recovery-code".to_owned()))
    }
    async fn regenerate_recovery_code(&self, _ct: CancellationToken) -> Result<String, String> {
        Ok("test-recovery-code".to_owned())
    }
    async fn recover_key(
        &self,
        _recovery_code: &str,
        _ct: CancellationToken,
    ) -> Result<bool, String> {
        Ok(true)
    }
}

fn test_guardian() -> Arc<dyn FileGuardianTrait> {
    let backups: Arc<dyn BackupManager> = Arc::new(FakeBackup);
    // No protected roots: the test temp folder must remain cleanable.
    Arc::new(FileGuardian::with_protected_roots(
        backups,
        vec![PathBuf::from("C:\\__opencleaner_test_protected_root__")],
    ))
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "oc-plugins-{tag}-{}-{}",
            std::process::id(),
            Uuid::new_v4().simple()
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

fn test_plugin(guardian: Arc<dyn FileGuardianTrait>, root: String) -> SafeFileCleaner {
    SafeFileCleaner::new(
        "test.safe",
        "Test",
        "description",
        PluginCategory::System,
        RiskLevel::Safe,
        guardian,
        move || vec![ScanTarget::new(root.clone(), "Cache test")],
    )
}

#[test]
fn analyze_creates_correct_cleanable_items() {
    let temp = TempDir::new("analyze");
    let file = temp.path().join("cache.bin");
    fs::write(&file, b"0123456789").unwrap();
    let root = temp.path().to_string_lossy().into_owned();

    let plugin = test_plugin(test_guardian(), root);
    let items = futures_block_on(plugin.analyze(None, CancellationToken::new())).unwrap();

    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item.path, file.to_string_lossy().as_ref());
    assert_eq!(item.size, 10);
    assert_eq!(item.item_type, ItemType::File);
    assert_eq!(item.risk_level, RiskLevel::Safe);
    assert_eq!(item.parent_plugin_id.as_deref(), Some("test.safe"));
    assert!(Uuid::parse_str(&item.id).is_ok());
    assert!(item.description.starts_with("Cache test — "));
}

#[test]
fn clean_rejects_stale_then_deletes_valid_selection() {
    let temp = TempDir::new("stale");
    let file = temp.path().join("data.bin");
    fs::write(&file, b"original").unwrap();
    let root = temp.path().to_string_lossy().into_owned();

    let plugin = test_plugin(test_guardian(), root);
    let items = futures_block_on(plugin.analyze(None, CancellationToken::new())).unwrap();
    assert_eq!(items.len(), 1);

    let backup: Arc<dyn BackupManager> = Arc::new(FakeBackup);

    // A changed item id/size must not be deleted.
    let mut stale = items[0].clone();
    stale.size += 1;
    let result =
        futures_block_on(plugin.clean(&[stale], backup.as_ref(), None, CancellationToken::new()))
            .unwrap();
    assert_eq!(result.items_processed, Some(0));
    assert!(!result.success);
    assert!(file.exists());

    // The unchanged scan result is deleted through the guardian.
    let result =
        futures_block_on(plugin.clean(&items, backup.as_ref(), None, CancellationToken::new()))
            .unwrap();
    assert_eq!(result.items_processed, Some(1));
    assert!(result.success);
    assert!(!file.exists());
    assert!(result.message.starts_with("1/1 fichiers supprimés"));
}

#[test]
fn duplicate_grouping_keeps_a_keeper() {
    let temp = TempDir::new("dupes");
    let content = vec![b'x'; 2048];
    let first = temp.path().join("a.bin");
    let second = temp.path().join("b.bin");
    let keeper = temp.path().join("c.bin");
    fs::write(&first, &content).unwrap();
    fs::write(&second, &content).unwrap();
    fs::write(&keeper, &content).unwrap();
    let root = temp.path().to_string_lossy().into_owned();

    let plugin = DuplicateFinderPlugin::with_roots(test_guardian(), [root]);
    plugin.set_min_file_size_bytes(1024);
    let items = futures_block_on(plugin.analyze(None, CancellationToken::new())).unwrap();
    assert_eq!(
        items.len(),
        3,
        "all three identical copies must be reported"
    );
    let group_id = items[0].duplicate_group_id.clone().unwrap();
    assert!(items
        .iter()
        .all(|item| item.duplicate_group_id.as_deref() == Some(group_id.as_str())));
    assert!(items
        .iter()
        .all(|item| item.risk_level == RiskLevel::ExpertOnly));
    assert!(items.iter().all(|item| item.original_path.is_some()));

    // Selecting two of three leaves the third as keeper and deletes the rest.
    let selected = vec![items[0].clone(), items[1].clone()];
    let backup: Arc<dyn BackupManager> = Arc::new(FakeBackup);
    let result =
        futures_block_on(plugin.clean(&selected, backup.as_ref(), None, CancellationToken::new()))
            .unwrap();
    assert_eq!(result.items_processed, Some(2));
    assert!(result.success);
    assert!(!first.exists());
    assert!(!second.exists());
    assert!(keeper.exists(), "the unselected copy must survive");
}

#[test]
fn analyze_is_read_only_and_exclusions_filter_findings() {
    let temp = TempDir::new("readonly");
    let file = temp.path().join("cache.bin");
    fs::write(&file, b"0123456789").unwrap();
    let before = fs::read(&file).unwrap();
    let root = temp.path().to_string_lossy().into_owned();
    let plugin = test_plugin(test_guardian(), root.clone());
    let items = futures_block_on(plugin.analyze(None, CancellationToken::new())).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);

    let _guard = exclusions::override_for_tests([root]);
    let excluded = futures_block_on(plugin.analyze(None, CancellationToken::new())).unwrap();
    assert!(excluded.is_empty(), "excluded file must not be published");
    assert_eq!(fs::read(&file).unwrap(), before);
}

#[test]
fn duplicate_clean_refuses_when_keeper_disappeared() {
    let temp = TempDir::new("dupes-keeper");
    let content = vec![b'y'; 2048];
    let first = temp.path().join("a.bin");
    let second = temp.path().join("b.bin");
    let keeper = temp.path().join("c.bin");
    fs::write(&first, &content).unwrap();
    fs::write(&second, &content).unwrap();
    fs::write(&keeper, &content).unwrap();
    let root = temp.path().to_string_lossy().into_owned();
    let plugin = DuplicateFinderPlugin::with_roots(test_guardian(), [root]);
    plugin.set_min_file_size_bytes(1024);
    let items = futures_block_on(plugin.analyze(None, CancellationToken::new())).unwrap();
    assert_eq!(items.len(), 3);
    let keeper_path = items[0].original_path.clone().unwrap();
    let keeper_item = items
        .iter()
        .find(|item| item.path.eq_ignore_ascii_case(&keeper_path))
        .cloned()
        .unwrap();
    fs::remove_file(&keeper_path).unwrap();
    let selected: Vec<_> = items
        .iter()
        .filter(|item| item.id != keeper_item.id)
        .cloned()
        .collect();
    let selected_paths: Vec<PathBuf> = selected
        .iter()
        .map(|item| PathBuf::from(&item.path))
        .collect();
    let backup: Arc<dyn BackupManager> = Arc::new(FakeBackup);
    let result =
        futures_block_on(plugin.clean(&selected, backup.as_ref(), None, CancellationToken::new()))
            .unwrap();
    assert_eq!(result.items_processed, Some(0));
    assert!(!result.success);
    assert!(
        selected_paths.iter().all(|path| path.exists()),
        "stale keeper deleted data"
    );
}

#[test]
fn dev_options_are_process_wide_and_resettable() {
    crate::reset_dev_options();
    assert!(crate::dev_options().scan_npm_cache);
    let mut options = crate::dev_options();
    options.scan_npm_cache = false;
    options.scan_ai_tools = false;
    crate::set_dev_options(options);
    assert!(!crate::dev_options().scan_npm_cache);
    assert!(!crate::dev_options().scan_ai_tools);
    crate::reset_dev_options();
    assert!(crate::dev_options().scan_npm_cache);
}

#[test]
fn plugin_registry_has_the_expected_ids() {
    let registry = PluginRegistry::new(test_guardian());
    let ids = registry.ids();
    assert_eq!(ids.len(), PLUGIN_IDS.len());
    for (actual, expected) in ids.iter().zip(PLUGIN_IDS.iter()) {
        assert_eq!(actual, expected);
    }
    assert_eq!(registry.plugins().len(), 12);
    assert_eq!(
        registry
            .by_id("system.windowsupdate")
            .unwrap()
            .is_available(),
        false
    );
    assert_eq!(registry.by_id("does.not.exist").is_none(), true);
}

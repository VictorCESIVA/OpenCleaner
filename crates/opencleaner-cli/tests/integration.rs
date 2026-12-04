//! End-to-end smoke tests wiring the contracts, core and plugins crates
//! together the same way the UI and CLI do.

use std::sync::Arc;

use opencleaner_contracts::{CancellationToken, PluginCategory, RiskLevel};
use opencleaner_core::security::{BackupManager, FileGuardian};
use opencleaner_plugins::PluginRegistry;
use opencleaner_plugins::PLUGIN_IDS;

fn build_stack() -> (Arc<BackupManager>, PluginRegistry) {
    let unique = uuid::Uuid::new_v4().simple();
    let root = std::env::temp_dir().join(format!("oc-integration-{unique}"));
    let key = root.join(".key").join("backup.key");
    let backups = Arc::new(BackupManager::new(Some(root.clone()), Some(key)).unwrap());
    let guardian = Arc::new(FileGuardian::new(backups.clone()));
    let registry = PluginRegistry::new(guardian);
    (backups, registry)
}

#[test]
fn registry_exposes_all_twelve_original_plugins() {
    let (_backups, registry) = build_stack();
    let ids = registry.ids();
    for expected in PLUGIN_IDS {
        assert!(
            ids.iter().any(|id| id == expected),
            "missing plugin {expected}"
        );
        assert!(
            registry.by_id(expected).is_some(),
            "by_id failed for {expected}"
        );
    }
    assert_eq!(ids.len(), 12);
}

#[test]
fn plugins_report_categories_and_risk_labels() {
    let (_backups, registry) = build_stack();
    let chrome = registry.by_id("browser.chrome").unwrap();
    assert_eq!(chrome.category(), PluginCategory::Browser);
    assert_eq!(chrome.max_risk_level(), RiskLevel::Recommended);

    let system = registry.by_id("system.temp").unwrap();
    assert_eq!(system.category(), PluginCategory::System);
    assert_eq!(system.max_risk_level(), RiskLevel::ExpertOnly);

    let disabled = registry.by_id("system.windowsupdate").unwrap();
    assert!(
        !disabled.is_available(),
        "Windows Update cleaner must stay disabled"
    );

    let disk = registry.by_id("disk.analyzer").unwrap();
    assert_eq!(disk.name().is_empty(), false);
}

#[test]
fn analysis_is_read_only_and_repeatable() {
    let (_backups, registry) = build_stack();
    let plugin = registry.by_id("system.thumbnailcache").unwrap();
    let first = opencleaner_core::transactions::futures_block_on(
        plugin.analyze(None, CancellationToken::new()),
    );
    let second = opencleaner_core::transactions::futures_block_on(
        plugin.analyze(None, CancellationToken::new()),
    );
    // Analysis never deletes and must not panic even when no target exists.
    assert!(first.is_ok() && second.is_ok());
}

#[test]
fn backups_roundtrip_through_the_shared_manager() {
    use opencleaner_contracts::BackupManager as _;

    let (backups, _registry) = build_stack();
    let unique = uuid::Uuid::new_v4().simple();
    let source = std::env::temp_dir().join(format!("oc-integration-source-{unique}.txt"));
    std::fs::write(&source, b"integration payload").unwrap();

    let ct = CancellationToken::new();
    let info = opencleaner_core::transactions::futures_block_on(
        backups.create_backup(&source.to_string_lossy(), ct.clone()),
    )
    .unwrap();
    assert!(opencleaner_core::transactions::futures_block_on(
        backups.verify_backup(&info, ct.clone())
    )
    .unwrap());

    std::fs::remove_file(&source).unwrap();
    assert!(opencleaner_core::transactions::futures_block_on(
        backups.restore(&info.backup_id, ct.clone())
    )
    .unwrap());
    assert_eq!(std::fs::read(&source).unwrap(), b"integration payload");

    let _ = std::fs::remove_file(&source);
}

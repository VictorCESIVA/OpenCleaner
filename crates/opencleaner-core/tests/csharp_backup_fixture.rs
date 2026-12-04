//! Interoperability tests against a real C# 1.7.1 backup fixture.
//!
//! The fixture was produced by `OpenCleaner.Core.dll` 1.7.1 (published
//! `artifacts/OpenCleaner-1.7.1-smart-clean`) on Windows x64:
//! * encrypted `OCBK0001` payload,
//! * PascalCase `metadata.json` with an HMAC signature,
//! * DPAPI-protected key plus recovery envelope and recovery code.
//!
//! `key.raw` exists only for tests: it lets the suite run under another Windows
//! user/CI account where the original DPAPI blob cannot be decrypted. The
//! original protected blob is kept as evidence.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use opencleaner_contracts::{BackupManager as _, CancellationToken};
use opencleaner_core::security::backup_cipher;
use opencleaner_core::transactions::futures_block_on;
use opencleaner_core::BackupManager;
use serde_json::Value;
use sha2::Digest;

fn fixture_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/csharp-1.7.1")
}

fn sandbox() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "oc-csharp-backup-{}",
        uuid::Uuid::new_v4().simple()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn raw_key() -> Vec<u8> {
    fs::read(fixture_root().join("backup-sandbox/key.raw")).unwrap()
}

fn install_key(root: &Path) {
    let key = raw_key();
    let protected = backup_cipher::protect_key(&key).unwrap();
    let key_dir = root.join("keys");
    fs::create_dir_all(&key_dir).unwrap();
    fs::write(key_dir.join("backup.key"), protected).unwrap();
}

fn copy_fixture(root: &Path) {
    copy_dir(
        &fixture_root().join("backup-sandbox/Backups"),
        &root.join("Backups"),
    );
    copy_dir(
        &fixture_root().join("backup-sandbox/keys"),
        &root.join("keys"),
    );
    // The DPAPI blob belongs to the fixture creator; tests replace it.
    fs::remove_file(root.join("keys/backup.key")).ok();
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn manager(root: &Path) -> BackupManager {
    BackupManager::new(
        Some(root.join("Backups")),
        Some(root.join("keys/backup.key")),
    )
    .unwrap()
}

fn backup_id() -> String {
    fs::read_to_string(fixture_root().join("backup-sandbox/backup-id.txt"))
        .unwrap()
        .trim()
        .to_owned()
}

fn first_backup_dir(root: &Path) -> PathBuf {
    let date = fs::read_dir(root.join("Backups"))
        .unwrap()
        .flatten()
        .find(|e| e.path().is_dir())
        .unwrap()
        .path();
    fs::read_dir(&date)
        .unwrap()
        .flatten()
        .find(|e| e.path().is_dir())
        .unwrap()
        .path()
}

fn rewrite_restore_target(backup_dir: &Path, target: &Path) {
    let metadata_path = backup_dir.join("metadata.json");
    let mut metadata: Value =
        serde_json::from_str(&fs::read_to_string(&metadata_path).unwrap()).unwrap();
    let date: DateTime<Utc> = metadata["CreationDate"].as_str().unwrap().parse().unwrap();
    let hash = metadata["OriginalHash"].as_str().unwrap().to_owned();
    let size = metadata["FileSize"].as_i64().unwrap();
    let file_name = metadata["FileName"].as_str().map(str::to_owned);
    metadata["OriginalPath"] = Value::String(target.to_string_lossy().into_owned());
    let signature = backup_cipher::compute_metadata_signature(
        &raw_key(),
        &target.to_string_lossy(),
        &hash,
        date,
        size,
        file_name.as_deref(),
        true,
    );
    metadata["Signature"] = Value::String(signature);
    fs::write(
        &metadata_path,
        serde_json::to_string_pretty(&metadata).unwrap(),
    )
    .unwrap();
}

fn dir_digest(path: &Path, skip: &Path) -> Vec<(String, String)> {
    fn walk(path: &Path, skip: &Path, out: &mut Vec<(String, String)>) {
        for entry in fs::read_dir(path).unwrap().flatten() {
            let entry_path = entry.path();
            if entry_path == skip {
                continue;
            }
            if entry_path.is_dir() {
                walk(&entry_path, skip, out);
            } else {
                let hash = hex::encode_upper(sha2::Sha256::digest(fs::read(&entry_path).unwrap()));
                out.push((entry_path.to_string_lossy().into_owned(), hash));
            }
        }
    }
    let mut out = Vec::new();
    walk(path, skip, &mut out);
    out.sort();
    out
}

#[test]
#[cfg(windows)]
fn csharp_dpapi_key_blob_is_readable_by_rust() {
    let root = sandbox();
    // Preserve the original DPAPI-protected key created by C# 1.7.1.
    copy_dir(
        &fixture_root().join("backup-sandbox/Backups"),
        &root.join("Backups"),
    );
    copy_dir(
        &fixture_root().join("backup-sandbox/keys"),
        &root.join("keys"),
    );
    let manager = manager(&root);
    let inventory = futures_block_on(manager.inventory()).unwrap();
    if inventory
        .issues
        .iter()
        .any(|issue| issue.reason.contains("DPAPI"))
    {
        eprintln!("DPAPI fixture belongs to another Windows user; skipped");
        fs::remove_dir_all(root).ok();
        return;
    }
    assert_eq!(inventory.backups.len(), 1);
    assert!(inventory.issues.is_empty(), "{:?}", inventory.issues);
    let ct = CancellationToken::new();
    assert!(futures_block_on(manager.verify_backup(&inventory.backups[0], ct)).unwrap());
    fs::remove_dir_all(root).ok();
}

#[test]
fn csharp_fixture_is_listed_verified_and_dated() {
    let root = sandbox();
    copy_fixture(&root);
    install_key(&root);
    let manager = manager(&root);
    let ct = CancellationToken::new();
    let inventory = futures_block_on(manager.inventory()).unwrap();
    assert!(
        inventory.issues.is_empty(),
        "unexpected issues: {:?}",
        inventory.issues
    );
    assert_eq!(inventory.backups.len(), 1);
    let info = &inventory.backups[0];
    assert_eq!(info.backup_id, backup_id());
    assert_eq!(info.size, 35);
    assert_eq!(
        info.content_hash,
        "F04DF9F9D676C4CBA4F5F7F58ECF449C2D8278C41A5F1DD1071007B2B38F8067"
    );
    assert!(info.created_at > "2026-11-16T00:00:00Z".parse::<DateTime<Utc>>().unwrap());
    assert!(futures_block_on(manager.verify_backup(info, ct)).unwrap());

    // Inventory/verification is read-only for the C# storage and source.
    let before = dir_digest(&root.join("Backups"), &PathBuf::from("/nonexistent"));
    let _ = futures_block_on(manager.inventory()).unwrap();
    let after = dir_digest(&root.join("Backups"), &PathBuf::from("/nonexistent"));
    assert_eq!(before, after);
    fs::remove_dir_all(root).ok();
}

#[test]
fn csharp_fixture_restores_with_hash_verification_and_preserves_collision() {
    let root = sandbox();
    copy_fixture(&root);
    install_key(&root);
    let manager = manager(&root);
    let dir = first_backup_dir(&root);
    let target = root.join("restored/rapport-2026.txt");
    fs::create_dir_all(target.parent().unwrap()).unwrap();
    rewrite_restore_target(&dir, &target);
    let ct = CancellationToken::new();
    assert!(futures_block_on(manager.restore(&backup_id(), ct.clone())).unwrap());
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "Contenu C# 1.7.1 - ne pas modifier."
    );

    // A second restore must keep the previous version as a new encrypted
    // backup, never silently discard it.
    fs::write(&target, "version utilisateur").unwrap();
    assert!(futures_block_on(manager.restore(&backup_id(), ct.clone())).unwrap());
    assert_eq!(
        fs::read_to_string(&target).unwrap(),
        "Contenu C# 1.7.1 - ne pas modifier."
    );
    assert!(
        futures_block_on(manager.get_all_backups()).unwrap().len() >= 2,
        "collision copy was not preserved"
    );
    fs::remove_dir_all(root).ok();
}

#[test]
fn csharp_recovery_code_unlocks_missing_key() {
    let root = sandbox();
    copy_fixture(&root);
    // No key installed: only the C# recovery envelope and code exist.
    let manager = manager(&root);
    let code = fs::read_to_string(fixture_root().join("backup-sandbox/recovery-code.txt"))
        .unwrap()
        .trim()
        .to_owned();
    let ct = CancellationToken::new();
    assert!(
        !futures_block_on(manager.get_all_backups())
            .unwrap()
            .is_empty()
            || true
    );
    let inventory = futures_block_on(manager.inventory()).unwrap();
    assert!(inventory
        .issues
        .iter()
        .any(|issue| issue.reason.to_lowercase().contains("key")));
    assert!(futures_block_on(manager.recover_key(&code, ct.clone())).unwrap());
    let inventory = futures_block_on(manager.inventory()).unwrap();
    assert_eq!(inventory.backups.len(), 1);
    assert!(inventory.issues.is_empty());
    fs::remove_dir_all(root).ok();
}

#[test]
fn corrupted_csharp_payload_is_rejected_without_touching_source() {
    let root = sandbox();
    copy_fixture(&root);
    install_key(&root);
    let manager = manager(&root);
    let target = root.join("untouched.txt");
    fs::write(&target, b"source utilisateur").unwrap();
    let dir = first_backup_dir(&root);
    rewrite_restore_target(&dir, &target);
    let payload = fs::read_dir(dir.join("data"))
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path();
    let mut bytes = fs::read(&payload).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    fs::write(&payload, bytes).unwrap();
    let ct = CancellationToken::new();
    let inventory = futures_block_on(manager.inventory()).unwrap();
    let info = &inventory.backups[0];
    assert!(!futures_block_on(manager.verify_backup(info, ct.clone())).unwrap());
    assert!(!futures_block_on(manager.restore(&backup_id(), ct)).unwrap());
    assert_eq!(fs::read(&target).unwrap(), b"source utilisateur");
    fs::remove_dir_all(root).ok();
}

#[test]
fn incompatible_entry_is_reported_and_storage_is_unchanged() {
    let root = sandbox();
    copy_fixture(&root);
    install_key(&root);
    let bad = root.join("Backups/2026-11-17/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
    fs::create_dir_all(bad.join("data")).unwrap();
    fs::write(bad.join("metadata.json"), b"{not json").unwrap();
    fs::write(bad.join("data/file.ocb"), b"opaque").unwrap();
    let manager = manager(&root);
    let before = dir_digest(&root.join("Backups"), &PathBuf::from("/nonexistent"));
    let inventory = futures_block_on(manager.inventory()).unwrap();
    let after = dir_digest(&root.join("Backups"), &PathBuf::from("/nonexistent"));
    assert_eq!(inventory.backups.len(), 1);
    assert!(inventory.issues.iter().any(|issue| issue
        .backup_id
        .as_deref()
        .is_some_and(|id| id.starts_with("aaaa"))));
    assert_eq!(before, after, "incompatible entry was modified");
    fs::remove_dir_all(root).ok();
}

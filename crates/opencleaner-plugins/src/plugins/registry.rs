//! `registry.safe` — the two HKCU MRU histories only.
//!
//! On Windows every deletion is re-validated against a SHA-256 fingerprint of
//! the key's values and subkeys and routed through the core `RegistryGuardian`
//! (which exports a `.reg` backup first). On other platforms the plugin
//! reports itself unavailable and produces no items.

use async_trait::async_trait;
use opencleaner_contracts::{
    CancellationToken, CleanableItem, CleanerPlugin, ItemType, OperationResult, PluginCategory,
    ProgressFn, RiskLevel,
};
use std::collections::HashMap;
use std::sync::Mutex;
use uuid::Uuid;

const TARGETS: &[&str] = &[
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StreamMRU",
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\ComDlg32\\OpenSavePidlMRU",
];

#[derive(Clone)]
struct ScannedKey {
    item: CleanableItem,
    fingerprint: String,
}

/// `registry.safe`
pub struct RegistryCleanerPlugin {
    #[cfg(windows)]
    guardian: opencleaner_core::security::RegistryGuardian,
    selection: Mutex<HashMap<String, ScannedKey>>,
}

impl Default for RegistryCleanerPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl RegistryCleanerPlugin {
    pub fn new() -> Self {
        Self {
            #[cfg(windows)]
            guardian: opencleaner_core::security::RegistryGuardian::new(
                opencleaner_core::paths::backups_root(),
            ),
            selection: Mutex::new(HashMap::new()),
        }
    }
}

#[async_trait]
impl CleanerPlugin for RegistryCleanerPlugin {
    fn id(&self) -> &str {
        "registry.safe"
    }
    fn name(&self) -> &str {
        "Historiques du registre"
    }
    fn description(&self) -> &str {
        "Historiques utilisateur uniquement, après examen ; entrées de désinstallation conservées"
    }
    fn category(&self) -> PluginCategory {
        PluginCategory::Registry
    }
    fn max_risk_level(&self) -> RiskLevel {
        RiskLevel::ExpertOnly
    }
    fn is_available(&self) -> bool {
        cfg!(windows)
    }
    fn requires_admin(&self) -> bool {
        false
    }

    async fn analyze(
        &self,
        progress: Option<ProgressFn>,
        ct: CancellationToken,
    ) -> Result<Vec<CleanableItem>, String> {
        if let Ok(mut selection) = self.selection.lock() {
            selection.clear();
        }
        let mut items = Vec::new();
        #[cfg(windows)]
        {
            use winreg::enums::HKEY_CURRENT_USER;
            use winreg::RegKey;
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            for (index, target) in TARGETS.iter().enumerate() {
                ct.throw_if_cancelled().map_err(|e| e.to_string())?;
                if let Ok(key) = hkcu.open_subkey(target) {
                    let mut children: Vec<String> =
                        key.enum_keys().filter_map(Result::ok).collect();
                    children.sort();
                    for child in children {
                        ct.throw_if_cancelled().map_err(|e| e.to_string())?;
                        let Ok(subkey) = key.open_subkey(&child) else {
                            continue;
                        };
                        // Only leaf keys are proposed.
                        if subkey.enum_keys().next().is_some() {
                            continue;
                        }
                        let path = format!("HKEY_CURRENT_USER\\{target}\\{child}");
                        let mut item = CleanableItem::new(
                            Uuid::new_v4().to_string(),
                            path,
                            0,
                            format!("Historique utilisateur — {child}"),
                            RiskLevel::ExpertOnly,
                            ItemType::RegistryKey,
                        );
                        item.parent_plugin_id = Some("registry.safe".to_owned());
                        let fingerprint = fingerprint_key(&subkey, &ct)?;
                        if let Ok(mut selection) = self.selection.lock() {
                            selection.insert(
                                item.id.clone(),
                                ScannedKey {
                                    item: item.clone(),
                                    fingerprint,
                                },
                            );
                        }
                        items.push(item);
                    }
                }
                if let Some(report) = &progress {
                    report((index + 1) as f64 / TARGETS.len() as f64);
                }
            }
        }
        #[cfg(not(windows))]
        let _ = ct;
        if let Some(report) = &progress {
            report(1.0);
        }
        Ok(items)
    }

    async fn clean(
        &self,
        items: &[CleanableItem],
        _backup_manager: &dyn opencleaner_contracts::BackupManager,
        progress: Option<ProgressFn>,
        ct: CancellationToken,
    ) -> Result<OperationResult, String> {
        let mut unique: Vec<&CleanableItem> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for item in items {
            if seen.insert(item.id.as_str()) {
                unique.push(item);
            }
        }
        let total = unique.len();
        let mut success = 0i32;

        #[cfg(windows)]
        {
            use winreg::enums::HKEY_CURRENT_USER;
            use winreg::RegKey;
            let hkcu = RegKey::predef(HKEY_CURRENT_USER);
            for (index, item) in unique.iter().enumerate() {
                ct.throw_if_cancelled().map_err(|e| e.to_string())?;
                let allowed_on_target = TARGETS.iter().any(|target| {
                    let prefix = format!("HKEY_CURRENT_USER\\{target}\\");
                    item.path.len() > prefix.len()
                        && item.path[..prefix.len()].eq_ignore_ascii_case(&prefix)
                });
                let scanned = self
                    .selection
                    .lock()
                    .ok()
                    .and_then(|selection| selection.get(&item.id).cloned());
                if allowed_on_target
                    && item.item_type == ItemType::RegistryKey
                    && scanned.as_ref().map_or(false, |s| s.item == **item)
                    && !self.guardian.is_system_critical_key(&item.path)
                {
                    let relative = item.path.trim_start_matches("HKEY_CURRENT_USER\\");
                    if let Ok(key) = hkcu.open_subkey(relative) {
                        if fingerprint_key(&key, &ct).ok().as_deref()
                            == scanned.as_ref().map(|s| s.fingerprint.as_str())
                        {
                            drop(key);
                            let result = self
                                .guardian
                                .safe_delete_key(&item.path, true, ct.clone())
                                .await;
                            if result.success {
                                success += 1;
                            } else {
                                log::warn!(
                                    "Historique non supprimé : {} ({})",
                                    item.path,
                                    result.message
                                );
                            }
                        }
                    }
                }
                if let Some(report) = &progress {
                    report((index + 1) as f64 / total.max(1) as f64);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (&self.selection, &unique, &ct);
            for index in 0..total {
                if let Some(report) = &progress {
                    report((index + 1) as f64 / total.max(1) as f64);
                }
            }
        }
        if let Some(report) = &progress {
            report(1.0);
        }
        Ok(OperationResult {
            success: success as usize == total,
            message: format!("{success}/{total} historiques supprimés"),
            transaction_id: Uuid::new_v4(),
            original_file: None,
            backup_path: None,
            items_processed: Some(success),
            bytes_recovered: Some(0),
            backup_id: None,
        })
    }
}

#[cfg(windows)]
fn fingerprint_key(key: &winreg::RegKey, ct: &CancellationToken) -> Result<String, String> {
    use sha2::{Digest, Sha256};

    let mut hasher = Sha256::new();
    let mut values: Vec<(String, Vec<u8>)> = Vec::new();
    for value in key.enum_values() {
        ct.throw_if_cancelled().map_err(|e| e.to_string())?;
        let (name, data) = value.map_err(|e| e.to_string())?;
        values.push((name, data.bytes));
    }
    values.sort_by(|left, right| left.0.cmp(&right.0));
    for (name, bytes) in values {
        hasher.update(name.as_bytes());
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(&bytes);
    }

    let mut subkeys: Vec<String> = key.enum_keys().filter_map(Result::ok).collect();
    subkeys.sort();
    for name in subkeys {
        ct.throw_if_cancelled().map_err(|e| e.to_string())?;
        hasher.update(name.as_bytes());
        if let Ok(child) = key.open_subkey(&name) {
            hasher.update(fingerprint_key(&child, ct)?.as_bytes());
        }
    }

    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect())
}

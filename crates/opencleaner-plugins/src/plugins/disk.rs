//! `disk.analyzer` — read-only space analysis, never deletes anything.

use super::super::base::{enumerate_directories, enumerate_files, is_regular_path};
use super::super::win_paths;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use opencleaner_contracts::{
    CancellationToken, CleanableItem, CleanerPlugin, ItemType, OperationResult, PluginCategory,
    ProgressFn, RiskLevel, SizeFormatter,
};
use opencleaner_core::security::FileGuardianTrait;
use std::sync::{Arc, RwLock};
use uuid::Uuid;

/// `disk.analyzer`
pub struct DiskAnalyzerPlugin {
    guardian: Arc<dyn FileGuardianTrait>,
    scan_root: RwLock<String>,
}

impl DiskAnalyzerPlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        let root = win_paths::windows_dir()
            .and_then(|win| {
                let bytes = win.as_bytes();
                if bytes.len() >= 2 && bytes[1] == b':' {
                    Some(format!("{}:\\", bytes[0] as char))
                } else {
                    None
                }
            })
            .unwrap_or_else(|| "C:\\".to_owned());
        Self::with_scan_root(guardian, root)
    }

    pub fn with_scan_root(guardian: Arc<dyn FileGuardianTrait>, root: impl Into<String>) -> Self {
        Self {
            guardian,
            scan_root: RwLock::new(root.into()),
        }
    }

    pub fn scan_root(&self) -> String {
        self.scan_root
            .read()
            .expect("scan root lock poisoned")
            .clone()
    }

    pub fn set_scan_root(&self, root: impl Into<String>) {
        *self.scan_root.write().expect("scan root lock poisoned") = root.into();
    }

    /// Read-only filter used by the UI.
    pub fn filter_by_size(items: &[CleanableItem], min_bytes: i64) -> Vec<CleanableItem> {
        let minimum = min_bytes.max(0);
        items
            .iter()
            .filter(|item| item.size >= minimum)
            .cloned()
            .collect()
    }

    fn make_item(
        path: &str,
        size: i64,
        item_type: ItemType,
        modified: DateTime<Utc>,
    ) -> CleanableItem {
        let mut item = CleanableItem::new(
            Uuid::new_v4().to_string(),
            path,
            size,
            format!("{} — {path}", SizeFormatter::format(size)),
            RiskLevel::Safe,
            item_type,
        );
        item.last_access_time = Some(modified);
        item.parent_plugin_id = Some("disk.analyzer".to_owned());
        item
    }
}

#[async_trait]
impl CleanerPlugin for DiskAnalyzerPlugin {
    fn id(&self) -> &str {
        "disk.analyzer"
    }
    fn name(&self) -> &str {
        "Analyseur d'espace disque"
    }
    fn description(&self) -> &str {
        "Taille accessible des enfants d'un dossier, sans suivre les jonctions"
    }
    fn category(&self) -> PluginCategory {
        PluginCategory::System
    }
    fn max_risk_level(&self) -> RiskLevel {
        RiskLevel::Safe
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
        let root = self.scan_root(); // snapshot: a drill-down cannot change an in-flight scan
        let mut results = Vec::new();
        if !is_regular_path(&root) {
            if let Some(report) = &progress {
                report(1.0);
            }
            return Ok(results);
        }

        for info in enumerate_files(&root, "*", false, 0, &ct) {
            ct.throw_if_cancelled().map_err(|e| e.to_string())?;
            if info.size > 0 {
                results.push(Self::make_item(
                    &info.path,
                    info.size,
                    ItemType::File,
                    info.last_write_utc,
                ));
            }
        }

        let directories = enumerate_directories(&root, "*");
        for (index, directory) in directories.iter().enumerate() {
            ct.throw_if_cancelled().map_err(|e| e.to_string())?;
            if is_regular_path(directory) && !self.guardian.is_system_critical_path(directory) {
                let mut size = 0i64;
                for info in enumerate_files(directory, "*", true, usize::MAX, &ct) {
                    size = size.saturating_add(info.size);
                }
                if size > 0 {
                    let modified = std::fs::metadata(directory)
                        .and_then(|meta| meta.modified())
                        .map(DateTime::<Utc>::from)
                        .unwrap_or_else(|_| Utc::now());
                    results.push(Self::make_item(
                        directory,
                        size,
                        ItemType::Directory,
                        modified,
                    ));
                }
            }
            if let Some(report) = &progress {
                report((index + 1) as f64 / directories.len().max(1) as f64);
            }
        }

        results.sort_by(|left, right| right.size.cmp(&left.size));
        if let Some(report) = &progress {
            report(1.0);
        }
        log::info!("Analyse disque : {} enfants accessibles", results.len());
        Ok(results)
    }

    async fn clean(
        &self,
        _items: &[CleanableItem],
        _backup_manager: &dyn opencleaner_contracts::BackupManager,
        _progress: Option<ProgressFn>,
        ct: CancellationToken,
    ) -> Result<OperationResult, String> {
        ct.throw_if_cancelled().map_err(|e| e.to_string())?;
        Ok(OperationResult::failure(
            "L'analyseur disque est en lecture seule.",
            Uuid::new_v4(),
        ))
    }
}

//! Application backend: guarded deletion, plugin access, exclusive operation
//! gate and cooperative cancellation shared across Tauri commands.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use opencleaner_contracts::{
    BackupManager as BackupManagerTrait, CancellationToken, CleanableItem, CleanerPlugin,
    OperationResult, ProgressFn, SmartCleanResult, SmartScanResult,
};
use opencleaner_core::{
    health::{CleanupHistoryLike, HealthMetrics, HealthReport},
    security::{exclusions, FileGuardianTrait},
    tools::SpaceTrendResult,
    transactions::{futures_block_on, init_manager, CleanupTransactionScope, TransactionManager},
    BackupManager, FileGuardian, SmartCleanService,
};

pub struct SmartScan {
    pub service: SmartCleanService,
    pub modules: Vec<SmartScanResult>,
}

/// A duplicate scan keeps the plugin instance that published the selection so
/// the delete call re-validates the same evidence and keeper.
pub struct DuplicateScan {
    pub plugin: Arc<dyn CleanerPlugin>,
    pub items: Vec<CleanableItem>,
}

pub struct HealthFullData {
    pub report: HealthReport,
    pub metrics: HealthMetrics,
    pub history: CleanupHistoryLike,
    pub trend: SpaceTrendResult,
}

pub const QUICK_MODULES: &[&str] = &["system.temp", "system.thumbnailcache", "browser.chrome"];

/// RAII guard for single-operation exclusivity. Automatically releases the
/// operation gate and clears the active cancellation token on drop.
pub struct OperationGuard {
    gate: Arc<AtomicBool>,
    active_ct: Arc<Mutex<Option<CancellationToken>>>,
}

impl Drop for OperationGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.active_ct.lock() {
            *guard = None;
        }
        self.gate.store(false, Ordering::Release);
    }
}

pub struct AppBackend {
    backups: Arc<dyn BackupManagerTrait>,
    guardian: Arc<dyn FileGuardianTrait>,
    plugins: Vec<Arc<dyn CleanerPlugin>>,
    operation_gate: Arc<AtomicBool>,
    active_ct: Arc<Mutex<Option<CancellationToken>>>,
    pub last_smart_scan: Mutex<Option<SmartScan>>,
    pub last_duplicate_scan: Mutex<Option<DuplicateScan>>,
    pub last_health: Mutex<Option<HealthFullData>>,
}

impl AppBackend {
    pub fn new() -> Self {
        init_manager(Arc::new(TransactionManager::new(None)));
        exclusions::load(None);

        let backups = Self::build_backups();
        let guardian: Arc<dyn FileGuardianTrait> = Arc::new(FileGuardian::new(backups.clone()));
        let plugins = opencleaner_plugins::PluginRegistry::new(guardian.clone()).plugins();

        Self {
            backups,
            guardian,
            plugins,
            operation_gate: Arc::new(AtomicBool::new(false)),
            active_ct: Arc::new(Mutex::new(None)),
            last_smart_scan: Mutex::new(None),
            last_duplicate_scan: Mutex::new(None),
            last_health: Mutex::new(None),
        }
    }

    fn build_backups() -> Arc<dyn BackupManagerTrait> {
        match BackupManager::new(None, None) {
            Ok(manager) => Arc::new(manager),
            Err(_) => {
                let root = std::env::temp_dir().join("OpenCleaner-Backups");
                match BackupManager::new(Some(root), None) {
                    Ok(manager) => Arc::new(manager),
                    Err(err) => panic!("Impossible d'initialiser les sauvegardes : {err}"),
                }
            }
        }
    }

    pub fn backups(&self) -> Arc<dyn BackupManagerTrait> {
        self.backups.clone()
    }

    pub fn guardian(&self) -> Arc<dyn FileGuardianTrait> {
        self.guardian.clone()
    }

    pub fn plugins(&self) -> &[Arc<dyn CleanerPlugin>] {
        &self.plugins
    }

    pub fn plugin(&self, id: &str) -> Option<Arc<dyn CleanerPlugin>> {
        self.plugins.iter().find(|p| p.id() == id).cloned()
    }

    /// Acquires the exclusive operation gate and installs a fresh
    /// `CancellationToken`. Fails immediately if another job is running.
    pub fn acquire_operation(&self) -> Result<(OperationGuard, CancellationToken), String> {
        if self
            .operation_gate
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(
                "Une analyse ou un nettoyage est déjà en cours. Attendez la fin ou annulez-le."
                    .to_owned(),
            );
        }
        let ct = CancellationToken::new();
        if let Ok(mut guard) = self.active_ct.lock() {
            *guard = Some(ct.clone());
        }
        Ok((
            OperationGuard {
                gate: self.operation_gate.clone(),
                active_ct: self.active_ct.clone(),
            },
            ct,
        ))
    }

    pub fn cancel_active(&self) {
        if let Ok(guard) = self.active_ct.lock() {
            if let Some(ct) = guard.as_ref() {
                ct.cancel();
            }
        }
    }

    pub fn smart_analyze_sync(
        &self,
        ct: CancellationToken,
    ) -> Result<Vec<SmartScanResult>, String> {
        let plugins: Vec<_> = opencleaner_plugins::PluginRegistry::new(self.guardian.clone())
            .plugins()
            .into_iter()
            .filter(|plugin| QUICK_MODULES.contains(&plugin.id()))
            .collect();
        let service = SmartCleanService::new(self.backups.clone());
        let modules = futures_block_on(service.quick_scan(&plugins, ct));
        let result = modules.clone();
        if let Ok(mut slot) = self.last_smart_scan.lock() {
            *slot = Some(SmartScan { service, modules });
        }
        Ok(result)
    }

    pub fn smart_clean_sync(
        &self,
        create_backup: bool,
        ct: CancellationToken,
        progress: ProgressFn,
    ) -> Result<SmartCleanResult, String> {
        let scan = self
            .last_smart_scan
            .lock()
            .map_err(|_| "Verrou interne indisponible.".to_owned())?
            .take()
            .ok_or_else(|| "Lancez d'abord une analyse intelligente.".to_owned())?;

        let scope = CleanupTransactionScope::begin(create_backup)?;
        let step = Arc::new(move |done: usize, total: usize, _: String| {
            progress(done as f64 / total.max(1) as f64);
        });
        let result = futures_block_on(scan.service.execute_smart_clean(
            &scan.modules,
            Some(step),
            ct,
        ));
        scope.commit()?;
        Ok(result)
    }

    pub fn analyze_plugins_sync(
        &self,
        ids: &[String],
        ct: CancellationToken,
        progress: ProgressFn,
    ) -> (Vec<CleanableItem>, Vec<String>) {
        let selected: Vec<Arc<dyn CleanerPlugin>> = ids
            .iter()
            .filter_map(|id| self.plugin(id))
            .filter(|p| p.is_available())
            .collect();
        let mut items = Vec::new();
        let mut errors = Vec::new();
        let count = selected.len().max(1) as f64;
        for (index, plugin) in selected.iter().enumerate() {
            if ct.is_cancelled() {
                break;
            }
            let step = progress.clone();
            let local: ProgressFn = Arc::new(move |value| step((index as f64 + value) / count));
            match futures_block_on(plugin.analyze(Some(local), ct.clone())) {
                Ok(mut found) => items.append(&mut found),
                Err(error) => errors.push(format!("{} · {error}", plugin.name())),
            }
            progress((index + 1) as f64 / count);
        }
        items.sort_by_key(|item| std::cmp::Reverse(item.size));
        (items, errors)
    }

    pub fn clean_items_sync(
        &self,
        items: Vec<CleanableItem>,
        create_backup: bool,
        ct: CancellationToken,
        progress: ProgressFn,
    ) -> Result<Vec<OperationResult>, String> {
        let mut groups: std::collections::BTreeMap<String, Vec<CleanableItem>> =
            std::collections::BTreeMap::new();
        for item in items {
            let key = item.parent_plugin_id.clone().unwrap_or_default();
            groups.entry(key).or_default().push(item);
        }
        let mut results = Vec::new();
        let count = groups.len().max(1) as f64;
        let scope = CleanupTransactionScope::begin(create_backup)?;
        for (index, (plugin_id, group)) in groups.into_iter().enumerate() {
            if ct.is_cancelled() {
                break;
            }
            let result = if let Some(plugin) = self
                .plugins
                .iter()
                .find(|p| p.id() == plugin_id && p.is_available())
            {
                let step = progress.clone();
                let local: ProgressFn = Arc::new(move |value| step((index as f64 + value) / count));
                futures_block_on(plugin.clean(
                    &group,
                    self.backups.as_ref(),
                    Some(local),
                    ct.clone(),
                ))
            } else {
                Err("Module indisponible.".to_owned())
            };
            let mut result = result
                .unwrap_or_else(|error| OperationResult::failure(error, uuid::Uuid::new_v4()));
            if !result.success {
                result.message = format!("{plugin_id} · {}", result.message);
            }
            results.push(result);
            progress((index + 1) as f64 / count);
        }
        scope.commit()?;
        Ok(results)
    }

    pub fn duplicate_scan_sync(
        &self,
        root: String,
        ct: CancellationToken,
        progress: ProgressFn,
    ) -> Result<Vec<CleanableItem>, String> {
        let plugin: Arc<dyn CleanerPlugin> = Arc::new(
            opencleaner_plugins::DuplicateFinderPlugin::with_roots(self.guardian.clone(), [root]),
        );
        let items = futures_block_on(plugin.analyze(Some(progress), ct))?;
        let out = items.clone();
        if let Ok(mut slot) = self.last_duplicate_scan.lock() {
            *slot = Some(DuplicateScan { plugin, items });
        }
        Ok(out)
    }

    pub fn duplicate_clean_sync(
        &self,
        selected_items: Vec<CleanableItem>,
        create_backup: bool,
        ct: CancellationToken,
        progress: ProgressFn,
    ) -> Result<OperationResult, String> {
        let scan = self
            .last_duplicate_scan
            .lock()
            .map_err(|_| "Verrou interne indisponible.".to_owned())?
            .take()
            .ok_or_else(|| "Lancez d'abord une recherche de doublons.".to_owned())?;

        // Restrict to items the user actually kept checked, while still
        // executing via the plugin instance that published the evidence.
        let selected_ids: std::collections::HashSet<String> =
            selected_items.into_iter().map(|i| i.id).collect();
        let filtered: Vec<CleanableItem> = scan
            .items
            .into_iter()
            .filter(|i| selected_ids.contains(&i.id))
            .collect();
        if filtered.is_empty() {
            return Err("Aucune copie sélectionnée.".to_owned());
        }

        let scope = CleanupTransactionScope::begin(create_backup)?;
        let result = futures_block_on(scan.plugin.clean(
            &filtered,
            self.backups.as_ref(),
            Some(progress),
            ct,
        ))?;
        if result.success {
            scope.commit()?;
            Ok(result)
        } else {
            scope
                .rollback(self.backups.as_ref())
                .map_err(|error| format!("{} · rollback incomplet : {error}", result.message))?;
            Ok(result)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn reviewed_files_can_be_cleaned_with_or_without_a_backup() {
        use opencleaner_contracts::{PluginCategory, RiskLevel};
        use opencleaner_plugins::{SafeFileCleaner, ScanTarget};
        use std::{fs, path::PathBuf};

        struct Fixture(PathBuf);

        impl Drop for Fixture {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }

        let root =
            Fixture(std::env::temp_dir().join(format!("oc-ui-test-{}", uuid::Uuid::new_v4())));
        let cache = root.0.join("cache");
        fs::create_dir_all(&cache).unwrap();
        let source = cache.join("sample.tmp");
        let contents = b"OpenCleaner test fixture";
        fs::write(&source, contents).unwrap();
        let store = root.0.join("store");
        init_manager(Arc::new(TransactionManager::new(Some(
            store.join("transactions.json"),
        ))));
        let backups = Arc::new(
            BackupManager::new(Some(store.join("Backups")), Some(store.join("key"))).unwrap(),
        );
        let guardian = Arc::new(FileGuardian::new(backups.clone()));
        let make_plugin = || {
            let path = cache.to_string_lossy().into_owned();
            Arc::new(SafeFileCleaner::new(
                "test.temp",
                "Test cache",
                "Test cache",
                PluginCategory::System,
                RiskLevel::Safe,
                guardian.clone(),
                move || vec![ScanTarget::new(&path, "Test file")],
            )) as Arc<dyn CleanerPlugin>
        };
        let backend = AppBackend {
            backups: backups.clone(),
            guardian: guardian.clone(),
            plugins: vec![make_plugin()],
            operation_gate: Arc::new(AtomicBool::new(false)),
            active_ct: Arc::new(Mutex::new(None)),
            last_smart_scan: Mutex::new(None),
            last_duplicate_scan: Mutex::new(None),
            last_health: Mutex::new(None),
        };

        let progress: ProgressFn = Arc::new(|_| {});
        let service = SmartCleanService::new(backups.clone());
        let modules =
            futures_block_on(service.quick_scan(&[make_plugin()], CancellationToken::new()));
        assert_eq!(modules[0].items.len(), 1);
        *backend.last_smart_scan.lock().unwrap() = Some(SmartScan { service, modules });

        let (detailed_items, detailed_errors) = backend.analyze_plugins_sync(
            &["test.temp".into()],
            CancellationToken::new(),
            progress.clone(),
        );
        assert!(detailed_errors.is_empty());
        assert_eq!(detailed_items.len(), 1);

        let result = backend
            .smart_clean_sync(true, CancellationToken::new(), progress.clone())
            .unwrap();
        assert_eq!(result.items_cleaned, 1, "{:?}", result.errors);
        assert!(!source.exists());
        let stored = futures_block_on(backups.get_all_backups()).unwrap();
        assert_eq!(stored.len(), 1);
        assert!(
            futures_block_on(backups.restore(&stored[0].backup_id, CancellationToken::new()))
                .unwrap()
        );
        assert_eq!(fs::read(&source).unwrap(), contents);

        let (items, _) = backend.analyze_plugins_sync(
            &["test.temp".into()],
            CancellationToken::new(),
            progress.clone(),
        );
        let result = backend
            .clean_items_sync(items, false, CancellationToken::new(), progress)
            .unwrap();
        assert!(result[0].success, "{}", result[0].message);
        assert_eq!(result[0].bytes_recovered, Some(contents.len() as i64));
        assert!(!source.exists());
        assert_eq!(
            futures_block_on(backups.get_all_backups()).unwrap().len(),
            1
        );
    }
}

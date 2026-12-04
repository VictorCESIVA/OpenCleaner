//! Service de « nettoyage intelligent ».
//!
//! Faithful port of `SmartCleanService.cs`: a fast, parallel, read-only scan
//! (hard 5 s ceiling) followed by an automatic clean that only ever touches
//! files explicitly marked `Safe`. Per-plugin scan errors are kept as French
//! messages instead of aborting the whole run.
//!
//! The C# `SmartScanResult` carries the `ICleanerPlugin` instance; the Rust
//! contract record only stores ids/names. To bridge that gap the service keeps
//! an internal registry of the plugins it has scanned so `execute_smart_clean`
//! can still call `clean()` on them.

use opencleaner_contracts::{
    BackupManager, CancellationToken, CleanableItem, CleanerPlugin, ItemType, PluginCategory,
    RiskLevel, SmartCleanResult, SmartScanResult,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::transactions::futures_block_on;

const SCAN_TIMEOUT: Duration = Duration::from_secs(5);

/// Outcome of a single plugin analysis, written by a worker thread.
#[derive(Debug, Clone)]
enum PluginOutcome {
    Items(Vec<CleanableItem>),
    Failed(String),
    Cancelled,
}

pub struct SmartCleanService {
    backup_manager: Arc<dyn BackupManager>,
    /// Plugins seen during `quick_scan`, keyed by id. Needed because the
    /// contract `SmartScanResult` does not carry the plugin object itself.
    plugins: Mutex<HashMap<String, Arc<dyn CleanerPlugin>>>,
}

impl SmartCleanService {
    pub fn new(backup_manager: Arc<dyn BackupManager>) -> Self {
        Self {
            backup_manager,
            plugins: Mutex::new(HashMap::new()),
        }
    }

    /// Register plugins explicitly so `execute_smart_clean` can clean items
    /// from scan results that were not produced by this service instance
    /// (e.g. restored from a report). `quick_scan` registers automatically.
    pub fn register_plugins(&self, plugins: &[Arc<dyn CleanerPlugin>]) {
        if let Ok(mut registry) = self.plugins.lock() {
            for plugin in plugins {
                registry.insert(plugin.id().to_owned(), Arc::clone(plugin));
            }
        }
    }

    /// Analyse every available, distinct plugin in parallel with a hard
    /// five-second timeout, keeping only automatic (Safe/File) items.
    pub async fn quick_scan(
        &self,
        plugins: &[Arc<dyn CleanerPlugin>],
        external_ct: CancellationToken,
    ) -> Vec<SmartScanResult> {
        if external_ct.is_cancelled() {
            return Vec::new();
        }

        let mut seen = HashSet::new();
        let targets: Vec<Arc<dyn CleanerPlugin>> = plugins
            .iter()
            .filter(|p| p.is_available())
            .filter(|p| seen.insert(p.id().to_owned()))
            .cloned()
            .collect();

        {
            if let Ok(mut registry) = self.plugins.lock() {
                for plugin in &targets {
                    registry.insert(plugin.id().to_owned(), Arc::clone(plugin));
                }
            }
        }

        if targets.is_empty() {
            return Vec::new();
        }

        let linked_ct = CancellationToken::new();
        let deadline = Instant::now() + SCAN_TIMEOUT;
        let slots: Arc<Vec<Mutex<Option<PluginOutcome>>>> =
            Arc::new((0..targets.len()).map(|_| Mutex::new(None)).collect());

        for (idx, plugin) in targets.iter().enumerate() {
            let plugin = Arc::clone(plugin);
            let ct = linked_ct.clone();
            let slots = Arc::clone(&slots);
            std::thread::spawn(move || {
                let outcome = if ct.is_cancelled() || Instant::now() >= deadline {
                    PluginOutcome::Cancelled
                } else {
                    match futures_block_on(plugin.analyze(None, ct.clone())) {
                        Ok(_items) if ct.is_cancelled() => PluginOutcome::Cancelled,
                        Ok(items) => PluginOutcome::Items(items),
                        Err(message) => PluginOutcome::Failed(message),
                    }
                };
                if let Ok(mut slot) = slots[idx].lock() {
                    *slot = Some(outcome);
                }
            });
        }

        // Wait for all workers, but never longer than the five-second ceiling.
        loop {
            let all_done = slots
                .iter()
                .all(|slot| matches!(slot.lock(), Ok(guard) if guard.is_some()));
            if all_done || external_ct.is_cancelled() || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }

        if external_ct.is_cancelled() {
            linked_ct.cancel();
            return Vec::new();
        }

        let timed_out = Instant::now() >= deadline;
        if timed_out {
            linked_ct.cancel();
        }

        let mut results = Vec::with_capacity(targets.len());
        for (idx, plugin) in targets.iter().enumerate() {
            let outcome = slots[idx].lock().ok().and_then(|guard| guard.clone());

            let items = match outcome {
                Some(PluginOutcome::Items(items)) => items
                    .into_iter()
                    .filter(|item| Self::is_automatic_item(item, plugin.id()))
                    .collect::<Vec<_>>(),
                Some(PluginOutcome::Failed(message)) => {
                    let error = if timed_out {
                        "Délai d'analyse de 5 secondes dépassé".to_owned()
                    } else if linked_ct.is_cancelled() {
                        "Analyse annulée par le module".to_owned()
                    } else {
                        format!("Analyse impossible : {}", message)
                    };
                    results.push(Self::error_result(plugin.as_ref(), error));
                    continue;
                }
                Some(PluginOutcome::Cancelled) | None => {
                    let error = if timed_out {
                        "Délai d'analyse de 5 secondes dépassé".to_owned()
                    } else {
                        "Analyse annulée par le module".to_owned()
                    };
                    results.push(Self::error_result(plugin.as_ref(), error));
                    continue;
                }
            };

            let total_size = Self::sum_sizes(&items);
            results.push(SmartScanResult {
                plugin_id: plugin.id().to_owned(),
                plugin_name: plugin.name().to_owned(),
                items,
                total_size,
                error: None,
            });
        }

        results.sort_by(|a, b| b.total_size.cmp(&a.total_size));
        results
    }

    /// Clean only explicitly safe, non-registry files. Paths are deduplicated
    /// case-insensitively and freed bytes are accumulated with saturation.
    pub async fn execute_smart_clean(
        &self,
        results: &[SmartScanResult],
        progress: Option<Arc<dyn Fn(usize, usize, String) + Send + Sync>>,
        ct: CancellationToken,
    ) -> SmartCleanResult {
        let mut total_freed: i64 = 0;
        let mut total_cleaned: i32 = 0;
        let mut errors: Vec<String> = Vec::new();

        let total = results.len();
        let mut done = 0usize;

        // Clone the registry out so no MutexGuard is held across an await.
        let registry: HashMap<String, Arc<dyn CleanerPlugin>> = self
            .plugins
            .lock()
            .ok()
            .map(|guard| guard.clone())
            .unwrap_or_default();

        for scan in results {
            if ct.is_cancelled() {
                break;
            }

            let name = scan.plugin_name.as_str();

            if let Some(error) = &scan.error {
                errors.push(format!("{}: {}", name, error));
                done += 1;
                Self::report(&progress, done, total, name);
                continue;
            }

            let plugin = registry.get(&scan.plugin_id);
            let can_clean = plugin
                .map(|p| p.is_available() && p.category() != PluginCategory::Registry)
                .unwrap_or(false);

            let mut seen_paths: HashSet<String> = HashSet::new();
            let safe_items: Vec<CleanableItem> = scan
                .items
                .iter()
                .filter(|item| Self::is_automatic_item(item, &scan.plugin_id))
                .filter(|item| seen_paths.insert(item.path.to_lowercase()))
                .cloned()
                .collect();

            if safe_items.is_empty() || !can_clean {
                done += 1;
                Self::report(&progress, done, total, name);
                continue;
            }

            Self::report(&progress, done, total, name);

            let plugin = plugin.expect("can_clean implies a registered plugin");
            match plugin
                .clean(&safe_items, self.backup_manager.as_ref(), None, ct.clone())
                .await
            {
                Ok(result) => {
                    let recovered = result.bytes_recovered.unwrap_or(0).max(0);
                    total_freed = Self::add_saturated(total_freed, recovered);
                    let processed = result
                        .items_processed
                        .unwrap_or(0)
                        .clamp(0, safe_items.len() as i32);
                    total_cleaned = total_cleaned.saturating_add(processed);
                    if !result.success {
                        errors.push(format!("{}: {}", name, result.message));
                    }
                }
                Err(message) => {
                    errors.push(format!("{}: {}", name, message));
                }
            }

            done += 1;
            Self::report(&progress, done, total, name);
        }

        SmartCleanResult {
            items_cleaned: total_cleaned,
            bytes_freed: total_freed,
            errors,
        }
    }

    fn error_result(plugin: &dyn CleanerPlugin, error: String) -> SmartScanResult {
        SmartScanResult {
            plugin_id: plugin.id().to_owned(),
            plugin_name: plugin.name().to_owned(),
            items: Vec::new(),
            total_size: 0,
            error: Some(error),
        }
    }

    fn report(
        progress: &Option<Arc<dyn Fn(usize, usize, String) + Send + Sync>>,
        done: usize,
        total: usize,
        plugin: &str,
    ) {
        if let Some(callback) = progress {
            callback(done, total, plugin.to_owned());
        }
    }

    fn is_automatic_item(item: &CleanableItem, plugin_id: &str) -> bool {
        item.size >= 0
            && item.risk_level == RiskLevel::Safe
            && item.item_type == ItemType::File
            && (item.parent_plugin_id.is_none()
                || item.parent_plugin_id.as_deref() == Some(plugin_id))
    }

    fn sum_sizes(items: &[CleanableItem]) -> i64 {
        items
            .iter()
            .fold(0i64, |sum, item| Self::add_saturated(sum, item.size))
    }

    fn add_saturated(value: i64, increment: i64) -> i64 {
        if increment > i64::MAX - value {
            i64::MAX
        } else {
            value + increment
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use opencleaner_contracts::{BackupInfo, BackupUpgradeResult, OperationResult, ProgressFn};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct StubBackupManager;

    #[async_trait]
    impl BackupManager for StubBackupManager {
        async fn create_backup(&self, _: &str, _: CancellationToken) -> Result<BackupInfo, String> {
            Err("not implemented".into())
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
        async fn verify_backup(
            &self,
            _: &BackupInfo,
            _: CancellationToken,
        ) -> Result<bool, String> {
            Ok(false)
        }
        fn is_backup_key_available(&self) -> bool {
            false
        }
        fn has_recovery_code(&self) -> bool {
            false
        }
        fn quarantine_root(&self) -> String {
            String::new()
        }
        async fn ensure_recovery_code(
            &self,
            _: CancellationToken,
        ) -> Result<Option<String>, String> {
            Ok(None)
        }
        async fn regenerate_recovery_code(&self, _: CancellationToken) -> Result<String, String> {
            Ok(String::new())
        }
        async fn recover_key(&self, _: &str, _: CancellationToken) -> Result<bool, String> {
            Ok(false)
        }
    }

    fn operation(
        success: bool,
        message: &str,
        processed: Option<i32>,
        bytes: Option<i64>,
    ) -> OperationResult {
        OperationResult {
            success,
            message: message.to_owned(),
            transaction_id: uuid::Uuid::new_v4(),
            original_file: None,
            backup_path: None,
            items_processed: processed,
            bytes_recovered: bytes,
            backup_id: None,
        }
    }

    struct FakePlugin {
        id: String,
        name: String,
        category: PluginCategory,
        available: bool,
        analyze_result: Result<Vec<CleanableItem>, String>,
        clean_result: Result<OperationResult, String>,
        cancel_self: bool,
        clean_calls: AtomicUsize,
    }

    impl FakePlugin {
        fn new(id: &str, analyze_result: Result<Vec<CleanableItem>, String>) -> Arc<Self> {
            Self::with_clean(
                id,
                analyze_result,
                Ok(operation(true, "ok", Some(0), Some(0))),
            )
        }

        fn with_clean(
            id: &str,
            analyze_result: Result<Vec<CleanableItem>, String>,
            clean_result: Result<OperationResult, String>,
        ) -> Arc<Self> {
            Arc::new(Self {
                id: id.to_owned(),
                name: format!("Plugin {}", id),
                category: PluginCategory::Browser,
                available: true,
                analyze_result,
                clean_result,
                cancel_self: false,
                clean_calls: AtomicUsize::new(0),
            })
        }

        fn unavailable(id: &str) -> Arc<Self> {
            let mut plugin = Self::new(id, Ok(vec![]));
            Arc::get_mut(&mut plugin).unwrap().available = false;
            plugin
        }

        fn self_cancelling(id: &str) -> Arc<Self> {
            let mut plugin = Self::new(id, Ok(vec![file("C:\\cancel", 5, id)]));
            Arc::get_mut(&mut plugin).unwrap().cancel_self = true;
            plugin
        }

        fn shared(self: &Arc<Self>) -> Arc<dyn CleanerPlugin> {
            Arc::clone(self) as Arc<dyn CleanerPlugin>
        }
    }

    #[async_trait]
    impl CleanerPlugin for FakePlugin {
        fn id(&self) -> &str {
            &self.id
        }
        fn name(&self) -> &str {
            &self.name
        }
        fn description(&self) -> &str {
            "fake plugin"
        }
        fn category(&self) -> PluginCategory {
            self.category
        }
        fn max_risk_level(&self) -> RiskLevel {
            RiskLevel::ExpertOnly
        }
        fn is_available(&self) -> bool {
            self.available
        }
        fn requires_admin(&self) -> bool {
            false
        }

        async fn analyze(
            &self,
            _: Option<ProgressFn>,
            ct: CancellationToken,
        ) -> Result<Vec<CleanableItem>, String> {
            if self.cancel_self {
                ct.cancel();
            }
            self.analyze_result.clone()
        }

        async fn clean(
            &self,
            _: &[CleanableItem],
            _: &dyn BackupManager,
            _: Option<ProgressFn>,
            _: CancellationToken,
        ) -> Result<OperationResult, String> {
            self.clean_calls.fetch_add(1, Ordering::SeqCst);
            self.clean_result.clone()
        }
    }

    fn service() -> SmartCleanService {
        SmartCleanService::new(Arc::new(StubBackupManager))
    }

    fn file(path: &str, size: i64, plugin_id: &str) -> CleanableItem {
        CleanableItem::new_file(path, size, "desc", RiskLevel::Safe, plugin_id)
    }

    #[test]
    fn quick_scan_filters_to_automatic_items() {
        let svc = service();
        let plugin = FakePlugin::new(
            "p1",
            Ok(vec![
                file("C:\\a", 100, "p1"),
                file("C:\\f", 300, "p1"),
                {
                    let mut foreign = file("C:\\b", 50, "other");
                    foreign.parent_plugin_id = Some("other".into());
                    foreign
                },
                {
                    let mut recommended = file("C:\\c", 1000, "p1");
                    recommended.risk_level = RiskLevel::Recommended;
                    recommended
                },
                {
                    let mut directory = file("C:\\d", 2000, "p1");
                    directory.item_type = ItemType::Directory;
                    directory
                },
                file("C:\\e", -5, "p1"),
            ]),
        );

        let results =
            futures_block_on(svc.quick_scan(&[plugin.shared()], CancellationToken::new()));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].plugin_id, "p1");
        assert!(results[0].error.is_none());
        assert_eq!(results[0].items.len(), 2);
        assert_eq!(results[0].total_size, 400);
    }

    #[test]
    fn quick_scan_captures_plugin_error() {
        let svc = service();
        let plugin = FakePlugin::new("p2", Err("boom".into()));

        let results =
            futures_block_on(svc.quick_scan(&[plugin.shared()], CancellationToken::new()));

        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].error.as_deref(),
            Some("Analyse impossible : boom")
        );
        assert!(results[0].items.is_empty());
        assert_eq!(results[0].total_size, 0);
    }

    #[test]
    fn quick_scan_reports_module_cancellation() {
        let svc = service();
        let plugin = FakePlugin::self_cancelling("cancel");

        let results =
            futures_block_on(svc.quick_scan(&[plugin.shared()], CancellationToken::new()));

        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].error.as_deref(),
            Some("Analyse annulée par le module")
        );
        assert!(results[0].items.is_empty());
    }

    #[test]
    fn quick_scan_saturates_total_size() {
        let svc = service();
        let plugin = FakePlugin::new(
            "p3",
            Ok(vec![
                file("C:\\big", i64::MAX, "p3"),
                file("C:\\small", 100, "p3"),
            ]),
        );

        let results =
            futures_block_on(svc.quick_scan(&[plugin.shared()], CancellationToken::new()));

        assert_eq!(results[0].total_size, i64::MAX);
    }

    #[test]
    fn quick_scan_distinct_available_plugins_only() {
        let svc = service();
        let first = FakePlugin::new("same", Ok(vec![file("C:\\1", 10, "same")]));
        let duplicate = FakePlugin::new("same", Ok(vec![file("C:\\2", 20, "same")]));
        let unavailable = FakePlugin::unavailable("off");

        let plugins: Vec<Arc<dyn CleanerPlugin>> =
            vec![first.shared(), duplicate.shared(), unavailable.shared()];
        let results = futures_block_on(svc.quick_scan(&plugins, CancellationToken::new()));

        assert_eq!(results.len(), 1);
        assert_eq!(results[0].plugin_id, "same");
    }

    #[test]
    fn execute_smart_clean_dedups_paths_clamps_and_accumulates_freed_bytes() {
        let svc = service();
        let plugin = FakePlugin::with_clean(
            "p",
            Ok(vec![]),
            Ok(operation(true, "ok", Some(999), Some(30))),
        );
        svc.register_plugins(&[plugin.shared()]);

        let scan = SmartScanResult {
            plugin_id: "p".into(),
            plugin_name: "Nettoyeur".into(),
            items: vec![
                file("C:\\Temp\\A.TXT", 10, "p"),
                file("c:\\temp\\a.txt", 20, "p"),
            ],
            total_size: 30,
            error: None,
        };

        let reports: Arc<Mutex<Vec<(usize, usize, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&reports);
        let progress: Arc<dyn Fn(usize, usize, String) + Send + Sync> =
            Arc::new(move |done, total, name| {
                sink.lock().unwrap().push((done, total, name));
            });

        let result = futures_block_on(svc.execute_smart_clean(
            &[scan],
            Some(progress),
            CancellationToken::new(),
        ));

        assert_eq!(result.items_cleaned, 1); // 999 clamped to 1 deduplicated item
        assert_eq!(result.bytes_freed, 30);
        assert!(result.errors.is_empty());
        assert_eq!(plugin.clean_calls.load(Ordering::SeqCst), 1);
        assert_eq!(reports.lock().unwrap().len(), 2); // reported before and after clean
    }

    #[test]
    fn execute_smart_clean_accumulates_errors_and_saturates_bytes() {
        let svc = service();

        let failing = SmartScanResult {
            plugin_id: "bad".into(),
            plugin_name: "Mauvais".into(),
            items: vec![],
            total_size: 0,
            error: Some("boom".into()),
        };

        let throwing = FakePlugin::with_clean("thrower", Ok(vec![]), Err("echec".into()));

        let overflowing = FakePlugin::with_clean(
            "huge",
            Ok(vec![]),
            Ok(operation(true, "ok", Some(1), Some(i64::MAX))),
        );

        svc.register_plugins(&[throwing.shared(), overflowing.shared()]);

        let scans = vec![
            failing,
            SmartScanResult {
                plugin_id: "thrower".into(),
                plugin_name: "Deuxieme".into(),
                items: vec![file("C:\\x", 1, "thrower")],
                total_size: 1,
                error: None,
            },
            SmartScanResult {
                plugin_id: "huge".into(),
                plugin_name: "Troisieme".into(),
                items: vec![file("C:\\y", 1, "huge")],
                total_size: 1,
                error: None,
            },
            SmartScanResult {
                plugin_id: "huge".into(),
                plugin_name: "Quatrieme".into(),
                items: vec![file("C:\\z", 1, "huge")],
                total_size: 1,
                error: None,
            },
        ];

        let result =
            futures_block_on(svc.execute_smart_clean(&scans, None, CancellationToken::new()));

        assert_eq!(result.errors, vec!["Mauvais: boom", "Deuxieme: echec"]);
        assert_eq!(result.bytes_freed, i64::MAX);
        assert_eq!(result.items_cleaned, 2);
        assert!(!result.success());
    }
}

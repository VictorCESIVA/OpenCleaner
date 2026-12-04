//! Tauri 2 IPC commands bridging the React frontend with `opencleaner-core`
//! and `opencleaner-plugins`. Long-running operations run on blocking worker
//! threads, enforce single-operation exclusivity, emit progress events, and
//! support cooperative cancellation.

use std::path::Path;
use std::sync::Arc;

use chrono::{TimeZone, Utc};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};

use opencleaner_contracts::{
    configure_language, BackupInfo, BackupIssue, CleanableItem, Language, OperationResult,
    PluginCategory, ProgressFn, SmartCleanResult, SmartScanResult,
};
use opencleaner_core::{
    browser_clean_options::BrowserCleanOptions,
    health::{
        create_health_export, evaluate_health, health_export_to_json, CacheSnapshot,
        CleanupHistoryLike, HealthCheckService, HealthReport, RecycleBinLike, SpaceTrendLike,
        SpaceTrendPointLike, StartupItemLike, SystemInfoLike,
    },
    scheduler::SchedulerService,
    security::exclusions,
    tools::{
        DiskSpaceAlertService, DiskUsageOptions, DiskUsageResult, DiskUsageService,
        IconPathResolver, InstalledProgram, InstalledProgramService, InstalledSpaceMapper,
        ProtectedChecker, RecycleBinService, SecureDeleteOutcome, SecureDeleteService,
        SpaceTrendResult, SpaceTrendService, StartupItemService, SystemInfoService, TreemapInput,
        TreemapTile, WingetBatchResult, WingetUpgradeService, WingetUpgradeTarget,
    },
    transactions::{futures_block_on, manager as tx_manager},
};
use opencleaner_plugins::{dev_options, set_dev_options, DevOptions};

use crate::{
    app_icons,
    app_update::{self, AppUpdate},
    backend::{AppBackend, HealthFullData},
    settings::{AppPreferences, PreferencesStore, ScheduleConfig},
    system::{self, StartupEntry},
};

#[derive(Clone, Serialize)]
struct ProgressPayload {
    job: String,
    progress: f64,
}

fn progress_emitter(app: AppHandle, job: &'static str) -> ProgressFn {
    Arc::new(move |value| {
        let _ = app.emit(
            "job:progress",
            ProgressPayload {
                job: job.to_owned(),
                progress: value.clamp(0.0, 1.0),
            },
        );
    })
}

// ---------------------------------------------------------------------------
// DTOs
// ---------------------------------------------------------------------------

#[derive(Serialize)]
pub struct UnfinishedTransactionDto {
    pub id: String,
    pub created_at: String,
    pub operation_count: usize,
}

#[derive(Serialize)]
pub struct LowSpaceAlertDto {
    pub drive: String,
    pub free_percent: f64,
    pub free_bytes: i64,
    pub total_bytes: i64,
}

#[derive(Serialize)]
pub struct SystemDriveInfo {
    pub drive: String,
    pub free_bytes: i64,
    pub total_bytes: i64,
    pub file_system: String,
}

#[derive(Serialize)]
pub struct ScheduleStatusDto {
    pub supported: bool,
    pub task_exists: bool,
    pub next_run: Option<String>,
    pub last_run_at: Option<String>,
    pub last_run_files: Option<i32>,
    pub last_run_errors: Option<i32>,
}

#[derive(Serialize)]
pub struct AppBootstrap {
    pub version: String,
    pub preferences: AppPreferences,
    pub import_message: Option<String>,
    pub journal_notice: Option<String>,
    pub unfinished_transactions: Vec<UnfinishedTransactionDto>,
    pub system_drive: Option<SystemDriveInfo>,
    pub low_space_alert: Option<LowSpaceAlertDto>,
    pub schedule_status: ScheduleStatusDto,
}

#[derive(Serialize)]
pub struct ScanReportDto {
    pub items: Vec<CleanableItem>,
    pub errors: Vec<String>,
}

#[derive(Serialize)]
pub struct PluginDescriptor {
    pub id: String,
    pub name: String,
    pub description: String,
    pub category: PluginCategory,
    pub available: bool,
}

#[derive(Serialize, Deserialize)]
pub struct BrowserOptionsDto {
    pub include_cache: bool,
    pub include_code_cache: bool,
    pub include_gpu_cache: bool,
    pub include_service_workers: bool,
    pub include_cookies: bool,
    pub include_history: bool,
    pub include_favicons: bool,
}

#[derive(Serialize, Deserialize)]
pub struct CleanOptionsDto {
    pub browser: BrowserOptionsDto,
    pub dev: DevOptions,
}

#[derive(Serialize)]
pub struct CleanupHistoryDto {
    pub cleanups: i32,
    pub files: i32,
    pub bytes: i64,
    pub last_cleanup_utc: Option<String>,
}

#[derive(Serialize)]
pub struct HealthMetricsDto {
    pub disks: Vec<opencleaner_core::health::HealthDisk>,
    pub total_memory_bytes: u64,
    pub available_memory_bytes: u64,
    pub uptime_secs: u64,
    pub recycle_bin_bytes: i64,
    pub recycle_bin_items: i32,
    pub enabled_startup_items: i32,
    pub disabled_startup_items: i32,
    pub temporary_bytes: i64,
    pub temporary_items: i32,
    pub browser_cache_bytes: i64,
    pub browser_cache_items: i32,
    pub reboot_pending: bool,
}

#[derive(Serialize)]
pub struct HealthQuickSnapshot {
    pub os_name: String,
    pub os_version: String,
    pub cpu_name: String,
    pub logical_processors: usize,
    pub total_memory_bytes: u64,
    pub available_memory_bytes: u64,
    pub uptime_secs: u64,
    pub disks: Vec<SystemDriveInfo>,
    pub recycle_items: i64,
    pub recycle_bytes: i64,
    pub enabled_startup_count: usize,
    pub disabled_startup_count: usize,
    pub reboot_pending: bool,
    pub history: CleanupHistoryDto,
    pub trend: SpaceTrendResult,
}

#[derive(Serialize)]
pub struct HealthFullResult {
    pub report: HealthReport,
    pub metrics: HealthMetricsDto,
    pub history: CleanupHistoryDto,
    pub trend: SpaceTrendResult,
    pub recycle_items: i64,
}

#[derive(Serialize)]
pub struct InstalledSpaceEntryDto {
    pub name: String,
    pub publisher: Option<String>,
    pub location: String,
    pub size: i64,
    pub measured: bool,
    pub icon_data_url: Option<String>,
}

#[derive(Serialize)]
pub struct DiskScanDto {
    pub result: DiskUsageResult,
    pub applications: Vec<InstalledSpaceEntryDto>,
}

#[derive(Serialize)]
pub struct StartupEntryDto {
    pub name: String,
    pub command: String,
    pub location: String,
    pub hive: String,
    pub impact: &'static str,
    pub value_type: String,
    pub registry_key: String,
    pub restore_key: String,
    pub icon_data_url: Option<String>,
}

#[derive(Serialize)]
pub struct StartupListDto {
    pub enabled: Vec<StartupEntryDto>,
    pub disabled: Vec<StartupEntryDto>,
}

#[derive(Serialize)]
pub struct InstalledProgramDto {
    #[serde(flatten)]
    pub program: InstalledProgram,
    pub icon_data_url: Option<String>,
}

#[derive(Serialize)]
pub struct WingetUpgradeItemDto {
    pub id: String,
    pub name: String,
    pub current_version: String,
    pub available_version: String,
    pub source: String,
    pub has_unknown_version: bool,
    pub name_truncated: bool,
    pub icon_data_url: Option<String>,
}

#[derive(Serialize)]
pub struct WingetUpgradeListDto {
    pub items: Vec<WingetUpgradeItemDto>,
    pub warnings: Vec<String>,
    pub exit_code: i32,
    pub parse_failed: bool,
}

#[derive(Deserialize)]
pub struct StartupEntryInput {
    pub name: String,
    pub command: String,
    pub location: String,
    pub hive: String,
    pub value_type: String,
    pub registry_key: String,
    pub restore_key: String,
}

#[derive(Serialize)]
pub struct BackupInventoryDto {
    pub backups: Vec<BackupInfo>,
    pub issues: Vec<BackupIssue>,
    pub key_available: bool,
    pub has_recovery_code: bool,
    pub quarantine_root: String,
}

#[derive(Serialize)]
pub struct BatchOutcomeDto {
    pub succeeded: usize,
    pub failed: usize,
    pub details: Vec<String>,
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn read_cleanup_history() -> CleanupHistoryLike {
    let (mut cleanups, mut files, mut bytes, mut last) = (0i32, 0i32, 0i64, None);
    if let Some(manager) = tx_manager() {
        let (c, f, b, l) = manager.cleanup_history();
        cleanups += c;
        files += f;
        bytes += b;
        last = l;
    }
    for record in opencleaner_core::scheduler::ScheduledRunJournal::read_latest(200, None) {
        cleanups += 1;
        files += record.files_cleaned;
        bytes += record.bytes_processed;
        last = Some(
            last.map_or(record.completed_at, |current: chrono::DateTime<Utc>| {
                current.max(record.completed_at)
            }),
        );
    }
    CleanupHistoryLike {
        cleanups,
        files,
        bytes,
        last_cleanup_utc: last,
    }
}

fn history_dto(history: &CleanupHistoryLike) -> CleanupHistoryDto {
    CleanupHistoryDto {
        cleanups: history.cleanups,
        files: history.files,
        bytes: history.bytes,
        last_cleanup_utc: history.last_cleanup_utc.map(|d| d.to_rfc3339()),
    }
}

fn build_schedule_status(config: &ScheduleConfig) -> ScheduleStatusDto {
    let core = config.to_core();
    let supported = cfg!(windows);
    let task_exists = supported && SchedulerService::scheduled_task_exists();
    let next_run = if config.enabled {
        core.get_next_run_local(chrono::Local::now())
            .map(|d| d.to_rfc3339())
    } else {
        None
    };
    let latest = opencleaner_core::scheduler::ScheduledRunJournal::read_latest(1, None)
        .into_iter()
        .next();
    ScheduleStatusDto {
        supported,
        task_exists,
        next_run,
        last_run_at: latest.as_ref().map(|r| r.completed_at.to_rfc3339()),
        last_run_files: latest.as_ref().map(|r| r.files_cleaned),
        last_run_errors: latest.as_ref().map(|r| r.failures),
    }
}

fn read_system_drive_info() -> Option<SystemDriveInfo> {
    let drive = system::system_drive();
    let (free_bytes, total_bytes) = system::disk_space(&drive)?;
    let info = SystemInfoService::get();
    let fs_name = info
        .disks
        .iter()
        .find(|d| {
            d.name
                .trim_end_matches('\\')
                .eq_ignore_ascii_case(drive.trim_end_matches('\\'))
        })
        .map(|d| d.file_system.clone())
        .unwrap_or_else(|| "NTFS".to_owned());
    Some(SystemDriveInfo {
        drive,
        free_bytes,
        total_bytes,
        file_system: fs_name,
    })
}

// ---------------------------------------------------------------------------
// Shell / Preferences / Recovery
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_app_bootstrap() -> Result<AppBootstrap, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let load = PreferencesStore::default_path().load_with_report();
        configure_language(load.preferences.language);

        let (journal_notice, unfinished_transactions) = if let Some(manager) = tx_manager() {
            let notice = match manager.status() {
                opencleaner_core::legacy_journal::JournalStatus::Absent
                | opencleaner_core::legacy_journal::JournalStatus::Valid => None,
                status => Some(status.message_fr()),
            };
            let unfinished = manager
                .unfinished_details()
                .into_iter()
                .map(
                    |(id, created_at, operation_count)| UnfinishedTransactionDto {
                        id,
                        created_at: created_at.to_rfc3339(),
                        operation_count,
                    },
                )
                .collect();
            (notice, unfinished)
        } else {
            (None, Vec::new())
        };

        let sys_info = SystemInfoService::get();
        let low_space_alert = DiskSpaceAlertService::find_low_space(
            &sys_info.disks,
            load.preferences.low_space_threshold as f64 / 100.0,
        )
        .map(|alert| LowSpaceAlertDto {
            drive: alert.drive.clone(),
            free_percent: alert.free_percent(),
            free_bytes: alert.free_bytes,
            total_bytes: alert.total_bytes,
        });

        let schedule_status = build_schedule_status(&load.preferences.schedule);
        Ok(AppBootstrap {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            preferences: load.preferences,
            import_message: load.import_message,
            journal_notice,
            unfinished_transactions,
            system_drive: read_system_drive_info(),
            low_space_alert,
            schedule_status,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn run_recovery(backend: State<'_, Arc<AppBackend>>) -> Result<String, String> {
    let backend = backend.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(manager) = tx_manager() else {
            return Ok("0".to_owned());
        };
        let backups = backend.backups();
        let mut restored = 0usize;
        let mut errors = Vec::new();
        for id in manager.unfinished() {
            match manager.rollback(&id, backups.as_ref()) {
                Ok(_) => restored += 1,
                Err(error) => errors.push(error),
            }
        }
        if errors.is_empty() {
            Ok(format!(
                "Reprise terminée : {restored} transaction(s) restaurée(s)."
            ))
        } else {
            Err(format!(
                "Reprise partielle : {restored} restaurée(s), erreurs : {}",
                errors.join(" ; ")
            ))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn get_preferences() -> AppPreferences {
    let prefs = PreferencesStore::default_path()
        .load_with_report()
        .preferences;
    configure_language(prefs.language);
    prefs
}

#[tauri::command]
pub fn save_preferences(mut preferences: AppPreferences) {
    preferences.sanitize();
    configure_language(preferences.language);
    PreferencesStore::default_path().save(&preferences);
}

#[tauri::command]
pub fn cancel_operation(backend: State<'_, Arc<AppBackend>>) {
    backend.cancel_active();
}

#[tauri::command]
pub fn reveal_in_explorer(path: String) -> Result<(), String> {
    #[cfg(windows)]
    {
        let p = Path::new(&path);
        if p.is_file() {
            std::process::Command::new("explorer.exe")
                .args(["/select,", &path])
                .spawn()
                .map_err(|e| e.to_string())?;
        } else if p.is_dir() {
            std::process::Command::new("explorer.exe")
                .arg(&path)
                .spawn()
                .map_err(|e| e.to_string())?;
        } else if let Some(parent) = p.parent().filter(|parent| parent.exists()) {
            std::process::Command::new("explorer.exe")
                .arg(parent)
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            return Err("Chemin introuvable dans l'Explorateur.".to_owned());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        Err("Explorateur Windows indisponible.".to_owned())
    }
}

// ---------------------------------------------------------------------------
// Smart Clean
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_system_drive_info() -> Option<SystemDriveInfo> {
    read_system_drive_info()
}

#[tauri::command]
pub async fn smart_analyze(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
) -> Result<Vec<SmartScanResult>, String> {
    let backend = backend.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        let _ = app.emit(
            "job:progress",
            ProgressPayload {
                job: "smart_analyze".to_owned(),
                progress: 0.1,
            },
        );
        let res = backend.smart_analyze_sync(ct);
        let _ = app.emit(
            "job:progress",
            ProgressPayload {
                job: "smart_analyze".to_owned(),
                progress: 1.0,
            },
        );
        res
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn smart_clean(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    create_backup: bool,
) -> Result<SmartCleanResult, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "smart_clean");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        backend.smart_clean_sync(create_backup, ct, progress)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Detailed Clean
// ---------------------------------------------------------------------------

fn localize_plugin(
    plugin: &dyn opencleaner_contracts::CleanerPlugin,
    lang: Language,
) -> (String, String) {
    if lang == Language::French {
        return (plugin.name().to_owned(), plugin.description().to_owned());
    }
    let (name, desc) = match plugin.id() {
        "system.temp" => (
            "Temporary files",
            "Old temporary files, excluding Prefetch",
        ),
        "system.thumbnailcache" => (
            "Thumbnails & icon cache",
            "Regenerable Windows Explorer caches when unlocked",
        ),
        "system.windowsupdate" => (
            "Windows Update",
            "Use Windows Settings > Storage > Temporary files for updates",
        ),
        "dev.cleaner" => (
            "Developer caches",
            "npm, Yarn, NuGet, pip, Gradle, VS Code, JetBrains and AI app caches",
        ),
        "browser.chrome" => (
            "Browsers (Chrome, Edge, Brave, Firefox, Opera, Vivaldi)",
            "Profile caches; history and cookies only on request when closed",
        ),
        "applications.caches" => (
            "Application caches",
            "Caches and logs for Slack, Notion, WhatsApp, Signal, Zoom, Store, OneDrive and crash dumps",
        ),
        "games.steam" => (
            "Steam caches",
            "Old caches and logs; active downloads are preserved",
        ),
        "applications.office" => (
            "Office & Thunderbird",
            "Office telemetry logs and Thunderbird caches; recovery documents preserved",
        ),
        "registry.safe" => (
            "Registry histories",
            "Explorer RunMRU and RecentDocs history keys",
        ),
        _ => (plugin.name(), plugin.description()),
    };
    (name.to_owned(), desc.to_owned())
}

#[tauri::command]
pub fn list_plugins(
    backend: State<'_, Arc<AppBackend>>,
    language: Option<Language>,
) -> Vec<PluginDescriptor> {
    let lang = language.unwrap_or(Language::French);
    backend
        .plugins()
        .iter()
        .filter(|p| {
            !matches!(
                p.id(),
                "system.duplicates" | "disk.analyzer" | "privacy.scanner"
            )
        })
        .map(|p| {
            let (name, description) = localize_plugin(p.as_ref(), lang);
            PluginDescriptor {
                id: p.id().to_owned(),
                name,
                description,
                category: p.category(),
                available: p.is_available(),
            }
        })
        .collect()
}

#[tauri::command]
pub fn get_clean_options() -> CleanOptionsDto {
    CleanOptionsDto {
        browser: BrowserOptionsDto {
            include_cache: BrowserCleanOptions::include_cache(),
            include_code_cache: BrowserCleanOptions::include_code_cache(),
            include_gpu_cache: BrowserCleanOptions::include_gpu_cache(),
            include_service_workers: BrowserCleanOptions::include_service_workers(),
            include_cookies: BrowserCleanOptions::include_cookies(),
            include_history: BrowserCleanOptions::include_history(),
            include_favicons: BrowserCleanOptions::include_favicons(),
        },
        dev: dev_options(),
    }
}

#[tauri::command]
pub fn set_clean_options(options: CleanOptionsDto) {
    BrowserCleanOptions::set_include_cache(options.browser.include_cache);
    BrowserCleanOptions::set_include_code_cache(options.browser.include_code_cache);
    BrowserCleanOptions::set_include_gpu_cache(options.browser.include_gpu_cache);
    BrowserCleanOptions::set_include_service_workers(options.browser.include_service_workers);
    BrowserCleanOptions::set_include_cookies(options.browser.include_cookies);
    BrowserCleanOptions::set_include_history(options.browser.include_history);
    BrowserCleanOptions::set_include_favicons(options.browser.include_favicons);
    set_dev_options(options.dev);
}

#[tauri::command]
pub async fn detailed_analyze(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    plugin_ids: Vec<String>,
) -> Result<ScanReportDto, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "detailed_analyze");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        let (items, errors) = backend.analyze_plugins_sync(&plugin_ids, ct, progress);
        Ok(ScanReportDto { items, errors })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn detailed_clean(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    items: Vec<CleanableItem>,
    create_backup: bool,
) -> Result<Vec<OperationResult>, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "detailed_clean");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        backend.clean_items_sync(items, create_backup, ct, progress)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn export_scan_report(items: Vec<CleanableItem>) -> Result<String, String> {
    let path = opencleaner_core::paths::open_cleaner_appdata().join("scan-report.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

// ---------------------------------------------------------------------------
// Health
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn health_quick_snapshot() -> Result<HealthQuickSnapshot, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let info = SystemInfoService::get();
        let recycle = RecycleBinService::query();
        let startup = StartupItemService::get_items();
        let enabled_startup_count = startup.iter().filter(|i| i.is_enabled).count();
        let disabled_startup_count = startup.len().saturating_sub(enabled_startup_count);

        let primary = system::system_drive()
            .trim_end_matches(['\\', '/'])
            .to_owned();
        let trend = SpaceTrendService::new(None)
            .record_and_get(&info.disks, Utc::now(), &primary, 30)
            .unwrap_or(SpaceTrendResult {
                drive: primary,
                latest_free_bytes: None,
                delta_bytes: None,
                points: Vec::new(),
            });

        let history = history_dto(&read_cleanup_history());
        let disks = info
            .disks
            .into_iter()
            .map(|d| SystemDriveInfo {
                drive: d.name,
                free_bytes: d.free_bytes,
                total_bytes: d.total_bytes,
                file_system: d.file_system,
            })
            .collect();

        Ok(HealthQuickSnapshot {
            os_name: info.os_name,
            os_version: info.os_version,
            cpu_name: info.cpu_name,
            logical_processors: info.logical_processors,
            total_memory_bytes: info.total_memory_bytes,
            available_memory_bytes: info.available_memory_bytes,
            uptime_secs: info.uptime.as_secs(),
            disks,
            recycle_items: recycle.item_count,
            recycle_bytes: recycle.size_bytes,
            enabled_startup_count,
            disabled_startup_count,
            reboot_pending: false,
            history,
            trend,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn health_full_analyze(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
) -> Result<HealthFullResult, String> {
    let backend = backend.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        let _ = app.emit(
            "job:progress",
            ProgressPayload {
                job: "health_full_analyze".to_owned(),
                progress: 0.15,
            },
        );
        let plugins = opencleaner_plugins::PluginRegistry::new(backend.guardian());
        let scan = |id: &str| -> Result<Vec<CleanableItem>, String> {
            ct.throw_if_cancelled().map_err(|e| e.to_string())?;
            match plugins.by_id(id) {
                Some(plugin) if plugin.is_available() => {
                    futures_block_on(plugin.analyze(None, ct.clone()))
                }
                _ => Ok(Vec::new()),
            }
        };

        let temp = scan("system.temp")?;
        let _ = app.emit(
            "job:progress",
            ProgressPayload {
                job: "health_full_analyze".to_owned(),
                progress: 0.50,
            },
        );
        let browser = scan("browser.chrome")?;
        let cache = CacheSnapshot {
            temporary_bytes: temp.iter().map(|i| i.size.max(0)).sum(),
            temporary_items: temp.len().min(i32::MAX as usize) as i32,
            browser_cache_bytes: browser.iter().map(|i| i.size.max(0)).sum(),
            browser_cache_items: browser.len().min(i32::MAX as usize) as i32,
        };
        ct.throw_if_cancelled().map_err(|e| e.to_string())?;

        let info = SystemInfoService::get();
        let recycle = RecycleBinService::query();
        let startup = StartupItemService::get_items();
        let startup_like: Vec<StartupItemLike> = startup
            .iter()
            .map(|item| StartupItemLike {
                is_enabled: item.is_enabled,
            })
            .collect();
        let system_like = SystemInfoLike {
            disks: info
                .disks
                .iter()
                .map(|d| {
                    opencleaner_core::health::HealthDisk::new(
                        d.name.clone(),
                        d.total_bytes,
                        d.free_bytes,
                    )
                })
                .collect(),
            total_memory_bytes: info.total_memory_bytes,
            available_memory_bytes: info.available_memory_bytes,
            uptime: info.uptime,
        };
        let metrics = HealthCheckService::collect_with(
            &cache,
            Some(system_like),
            Some(RecycleBinLike {
                item_count: recycle.item_count,
                size_bytes: recycle.size_bytes,
            }),
            Some(&startup_like),
            None,
        );
        let report = evaluate_health(&metrics);

        let primary = system::system_drive()
            .trim_end_matches(['\\', '/'])
            .to_owned();
        let trend = SpaceTrendService::new(None)
            .record_and_get(&info.disks, Utc::now(), &primary, 30)
            .unwrap_or(SpaceTrendResult {
                drive: primary,
                latest_free_bytes: None,
                delta_bytes: None,
                points: Vec::new(),
            });

        let history = read_cleanup_history();
        let out = HealthFullResult {
            report: report.clone(),
            metrics: HealthMetricsDto {
                disks: metrics.disks.clone(),
                total_memory_bytes: metrics.total_memory_bytes,
                available_memory_bytes: metrics.available_memory_bytes,
                uptime_secs: metrics.uptime.as_secs(),
                recycle_bin_bytes: metrics.recycle_bin_bytes,
                recycle_bin_items: metrics.recycle_bin_items,
                enabled_startup_items: metrics.enabled_startup_items,
                disabled_startup_items: metrics.disabled_startup_items,
                temporary_bytes: metrics.temporary_bytes,
                temporary_items: metrics.temporary_items,
                browser_cache_bytes: metrics.browser_cache_bytes,
                browser_cache_items: metrics.browser_cache_items,
                reboot_pending: metrics.reboot_pending,
            },
            history: history_dto(&history),
            trend: trend.clone(),
            recycle_items: recycle.item_count,
        };

        if let Ok(mut slot) = backend.last_health.lock() {
            *slot = Some(HealthFullData {
                report,
                metrics,
                history,
                trend,
            });
        }

        let _ = app.emit(
            "job:progress",
            ProgressPayload {
                job: "health_full_analyze".to_owned(),
                progress: 1.0,
            },
        );
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn trend_like(trend: &SpaceTrendResult) -> SpaceTrendLike {
    SpaceTrendLike {
        drive: trend.drive.clone(),
        latest_free_bytes: trend.latest_free_bytes,
        delta_bytes: trend.delta_bytes,
        points: trend
            .points
            .iter()
            .map(|p| SpaceTrendPointLike {
                date: Utc.from_utc_datetime(&p.date.and_hms_opt(0, 0, 0).unwrap_or_default()),
                free_bytes: p.free_bytes,
            })
            .collect(),
    }
}

#[tauri::command]
pub fn health_export(backend: State<'_, Arc<AppBackend>>) -> Result<String, String> {
    let guard = backend
        .last_health
        .lock()
        .map_err(|_| "Verrou interne indisponible.".to_owned())?;
    let data = guard
        .as_ref()
        .ok_or_else(|| "Lancez un diagnostic complet avant d'exporter.".to_owned())?;
    let trend = trend_like(&data.trend);
    let document = create_health_export(
        &data.report,
        &data.metrics,
        Some(&data.history),
        Some(&trend),
        None,
        "OpenCleaner 2.0",
    );
    let json = health_export_to_json(&document);
    let path = opencleaner_core::paths::open_cleaner_appdata().join("rapport-sante.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(path.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn empty_recycle_bin(backend: State<'_, Arc<AppBackend>>) -> Result<String, String> {
    let backend = backend.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        ct.throw_if_cancelled()
            .map_err(|_| "Opération annulée.".to_owned())?;
        RecycleBinService::empty()?;
        Ok("Corbeille vidée.".to_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn flush_dns(backend: State<'_, Arc<AppBackend>>) -> Result<String, String> {
    let backend = backend.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        ct.throw_if_cancelled()
            .map_err(|_| "Opération annulée.".to_owned())?;
        let mut cmd = std::process::Command::new("ipconfig");
        cmd.arg("/flushdns");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("ipconfig introuvable : {e}"))?;
        if output.status.success() {
            Ok("Cache DNS vidé.".to_owned())
        } else {
            Err(format!(
                "ipconfig a retourné le code {}.",
                output.status.code().unwrap_or(-1)
            ))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Disk Space & Treemap
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn list_drives_info() -> Vec<SystemDriveInfo> {
    let info = SystemInfoService::get();
    if !info.disks.is_empty() {
        return info
            .disks
            .into_iter()
            .map(|d| SystemDriveInfo {
                drive: d.name,
                free_bytes: d.free_bytes,
                total_bytes: d.total_bytes,
                file_system: d.file_system,
            })
            .collect();
    }
    system::list_drives()
        .into_iter()
        .map(|drive| {
            let (free_bytes, total_bytes) = system::disk_space(&drive).unwrap_or((0, 0));
            SystemDriveInfo {
                drive,
                free_bytes,
                total_bytes,
                file_system: "NTFS".to_owned(),
            }
        })
        .collect()
}

#[tauri::command]
pub async fn disk_scan(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    path: String,
) -> Result<DiskScanDto, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "disk_scan");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        let guardian = backend.guardian();
        let checker = ProtectedChecker::new(move |candidate: &str| {
            guardian.is_system_critical_path_for_scan(candidate)
        });
        let options = DiskUsageOptions {
            is_protected: checker,
            ..DiskUsageOptions::default()
        };
        let result = DiskUsageService::scan(&path, Some(options), Some(progress), ct)
            .map_err(|e| e.to_string())?;
        let programs = InstalledProgramService::get_installed_programs();
        let raw_apps = InstalledSpaceMapper::map(&result.root, &programs, 200);
        let applications = raw_apps
            .into_iter()
            .map(|entry| {
                let matched = programs
                    .iter()
                    .find(|p| p.name.trim().eq_ignore_ascii_case(&entry.name));
                let icon_data_url = matched.and_then(program_icon_data_url);
                InstalledSpaceEntryDto {
                    name: entry.name,
                    publisher: entry.publisher,
                    location: entry.location,
                    size: entry.size,
                    measured: entry.measured,
                    icon_data_url,
                }
            })
            .collect();
        Ok(DiskScanDto {
            result,
            applications,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn compute_treemap(items: Vec<TreemapInput>, width: f64, height: f64) -> Vec<TreemapTile> {
    opencleaner_core::tools::squarify(&items, width, height, 3.0)
}

// ---------------------------------------------------------------------------
// Duplicates & Privacy
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn duplicates_scan(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    root: String,
) -> Result<Vec<CleanableItem>, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "duplicates_scan");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        backend.duplicate_scan_sync(root, ct, progress)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn duplicates_clean(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    items: Vec<CleanableItem>,
    create_backup: bool,
) -> Result<OperationResult, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "duplicates_clean");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        backend.duplicate_clean_sync(items, create_backup, ct, progress)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn privacy_scan(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
) -> Result<ScanReportDto, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "privacy_scan");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        let (items, errors) =
            backend.analyze_plugins_sync(&["privacy.scanner".to_owned()], ct, progress);
        Ok(ScanReportDto { items, errors })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn privacy_clean(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    items: Vec<CleanableItem>,
    create_backup: bool,
) -> Result<Vec<OperationResult>, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "privacy_clean");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        backend.clean_items_sync(items, create_backup, ct, progress)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Startup & Uninstall
// ---------------------------------------------------------------------------

fn enrich_startup(entry: StartupEntry) -> StartupEntryDto {
    let icon_data_url = IconPathResolver::extract_executable(Some(&entry.command))
        .and_then(|exe| app_icons::extract_data_url_for_path(&exe))
        .or_else(|| {
            IconPathResolver::from_start_menu_shortcut(Some(&entry.name))
                .and_then(|p| app_icons::extract_data_url_for_path(&p))
        });
    StartupEntryDto {
        name: entry.name,
        command: entry.command,
        location: entry.location,
        hive: entry.hive,
        impact: entry.impact,
        value_type: entry.value_type,
        registry_key: entry.registry_key,
        restore_key: entry.restore_key,
        icon_data_url,
    }
}

#[tauri::command]
pub async fn startup_list() -> Result<StartupListDto, String> {
    tauri::async_runtime::spawn_blocking(|| StartupListDto {
        enabled: system::startup_entries()
            .into_iter()
            .map(enrich_startup)
            .collect(),
        disabled: system::startup_entries_disabled()
            .into_iter()
            .map(enrich_startup)
            .collect(),
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn startup_set_enabled(entry: StartupEntryInput, enable: bool) -> Result<(), String> {
    let native = StartupEntry {
        name: entry.name,
        command: entry.command,
        location: entry.location,
        hive: entry.hive,
        impact: "medium",
        value_type: entry.value_type,
        registry_key: entry.registry_key,
        restore_key: entry.restore_key,
    };
    system::set_startup(&native, enable)
}

fn program_icon_data_url(
    program: &opencleaner_core::tools::installed::InstalledProgram,
) -> Option<String> {
    program
        .icon_path
        .as_deref()
        .and_then(app_icons::extract_data_url_for_path)
        .or_else(|| {
            opencleaner_core::tools::startup::IconPathResolver::extract_executable(
                program.uninstall_string.as_deref(),
            )
            .and_then(|exe| app_icons::extract_data_url_for_path(&exe))
        })
}

#[tauri::command]
pub async fn installed_programs_list() -> Result<Vec<InstalledProgramDto>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        InstalledProgramService::get_installed_programs()
            .into_iter()
            .map(|program| {
                let icon_data_url = program_icon_data_url(&program);
                InstalledProgramDto {
                    program,
                    icon_data_url,
                }
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn uninstall_program(program: InstalledProgram) -> Result<(), String> {
    InstalledProgramService::launch_uninstall(&program)
}

// ---------------------------------------------------------------------------
// Updates (Winget + Self-Update)
// ---------------------------------------------------------------------------

fn match_winget_icon(
    item_name: &str,
    item_id: &str,
    programs: &[InstalledProgram],
) -> Option<String> {
    let clean_name = item_name.trim().to_lowercase();
    let id_tail = item_id
        .split('.')
        .next_back()
        .unwrap_or("")
        .trim()
        .to_lowercase();

    let matched = programs.iter().find(|p| {
        let pname = p.name.trim().to_lowercase();
        pname == clean_name
            || (!clean_name.is_empty()
                && (pname.contains(&clean_name) || clean_name.contains(&pname)))
            || (!id_tail.is_empty() && id_tail.len() >= 3 && pname.contains(&id_tail))
    });

    if let Some(program) = matched {
        if let Some(url) = program_icon_data_url(program) {
            return Some(url);
        }
    }

    IconPathResolver::from_start_menu_shortcut(Some(item_name))
        .and_then(|path| app_icons::extract_data_url_for_path(&path))
}

#[tauri::command]
pub async fn winget_check(
    backend: State<'_, Arc<AppBackend>>,
) -> Result<WingetUpgradeListDto, String> {
    let backend = backend.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        let list = WingetUpgradeService::list(ct, None, "winget")?;
        let programs = InstalledProgramService::get_installed_programs();
        let items = list
            .items
            .into_iter()
            .map(|item| {
                let icon_data_url = match_winget_icon(&item.name, &item.id, &programs);
                WingetUpgradeItemDto {
                    id: item.id,
                    name: item.name,
                    current_version: item.current_version,
                    available_version: item.available_version,
                    source: item.source,
                    has_unknown_version: item.has_unknown_version,
                    name_truncated: item.name_truncated,
                    icon_data_url,
                }
            })
            .collect();
        Ok(WingetUpgradeListDto {
            items,
            warnings: list.warnings,
            exit_code: list.exit_code,
            parse_failed: list.parse_failed,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn winget_upgrade(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    targets: Vec<WingetUpgradeTarget>,
) -> Result<WingetBatchResult, String> {
    let backend = backend.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        let _ = app.emit(
            "job:progress",
            ProgressPayload {
                job: "winget_upgrade".to_owned(),
                progress: 0.2,
            },
        );
        let res = WingetUpgradeService::upgrade_batch(&targets, ct, None, "winget");
        let _ = app.emit(
            "job:progress",
            ProgressPayload {
                job: "winget_upgrade".to_owned(),
                progress: 1.0,
            },
        );
        Ok(res)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn app_update_check() -> Result<Option<AppUpdate>, String> {
    tauri::async_runtime::spawn_blocking(app_update::check_latest)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn app_update_download(update: AppUpdate) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let zip = app_update::download(&update)?;
        let staged = app_update::stage(&zip)?;
        Ok(staged.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn app_update_install(app: AppHandle, staged_dir: String) -> Result<(), String> {
    app_update::launch_install(Path::new(&staged_dir))?;
    app.exit(0);
    Ok(())
}

// ---------------------------------------------------------------------------
// Secure Shredder
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn shred_files(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    paths: Vec<String>,
    passes: i32,
) -> Result<SecureDeleteOutcome, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "shred_files");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        SecureDeleteService::shred(&paths, passes, Some(progress), ct)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Restore & Backups
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn backup_inventory(
    backend: State<'_, Arc<AppBackend>>,
) -> Result<BackupInventoryDto, String> {
    let backend = backend.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let backups = backend.backups();
        let inv = futures_block_on(backups.inventory())?;
        Ok(BackupInventoryDto {
            backups: inv.backups,
            issues: inv.issues,
            key_available: backups.is_backup_key_available(),
            has_recovery_code: backups.has_recovery_code(),
            quarantine_root: backups.quarantine_root(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn backup_restore(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    backup_ids: Vec<String>,
) -> Result<BatchOutcomeDto, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "backup_restore");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        let backups = backend.backups();
        let total = backup_ids.len().max(1) as f64;
        let mut succeeded = 0usize;
        let mut failed = 0usize;
        let mut details = Vec::new();
        for (idx, id) in backup_ids.iter().enumerate() {
            ct.throw_if_cancelled()
                .map_err(|_| "Opération annulée.".to_owned())?;
            match futures_block_on(backups.restore(id, ct.clone())) {
                Ok(true) => succeeded += 1,
                Ok(false) => {
                    failed += 1;
                    details.push(format!("{id} : échec"));
                }
                Err(error) => {
                    failed += 1;
                    details.push(format!("{id} : {error}"));
                }
            }
            progress((idx + 1) as f64 / total);
        }
        Ok(BatchOutcomeDto {
            succeeded,
            failed,
            details,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn backup_delete(
    app: AppHandle,
    backend: State<'_, Arc<AppBackend>>,
    backup_ids: Vec<String>,
) -> Result<BatchOutcomeDto, String> {
    let backend = backend.inner().clone();
    let progress = progress_emitter(app, "backup_delete");
    tauri::async_runtime::spawn_blocking(move || {
        let (_guard, ct) = backend.acquire_operation()?;
        let backups = backend.backups();
        let total = backup_ids.len().max(1) as f64;
        let mut succeeded = 0usize;
        let mut failed = 0usize;
        let mut details = Vec::new();
        for (idx, id) in backup_ids.iter().enumerate() {
            ct.throw_if_cancelled()
                .map_err(|_| "Opération annulée.".to_owned())?;
            match futures_block_on(backups.delete_backup(id, ct.clone())) {
                Ok(true) => succeeded += 1,
                Ok(false) => {
                    failed += 1;
                    details.push(format!("{id} : échec"));
                }
                Err(error) => {
                    failed += 1;
                    details.push(format!("{id} : {error}"));
                }
            }
            progress((idx + 1) as f64 / total);
        }
        Ok(BatchOutcomeDto {
            succeeded,
            failed,
            details,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn backup_get_recovery_code(
    backend: State<'_, Arc<AppBackend>>,
    regenerate: bool,
) -> Result<Option<String>, String> {
    let backups = backend.backups();
    tauri::async_runtime::spawn_blocking(move || {
        let ct = opencleaner_contracts::CancellationToken::new();
        if regenerate {
            let code = futures_block_on(backups.regenerate_recovery_code(ct))?;
            Ok(Some(code))
        } else {
            futures_block_on(backups.ensure_recovery_code(ct))
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn backup_recover_key(
    backend: State<'_, Arc<AppBackend>>,
    code: String,
) -> Result<bool, String> {
    let backups = backend.backups();
    tauri::async_runtime::spawn_blocking(move || {
        let ct = opencleaner_contracts::CancellationToken::new();
        futures_block_on(backups.recover_key(&code, ct))
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------------------------------------------------------------------------
// Exclusions & Schedule
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn exclusions_list() -> Vec<String> {
    exclusions::paths()
}

#[tauri::command]
pub fn exclusions_add(path: String) -> Result<Vec<String>, String> {
    if !exclusions::add(&path) {
        return Err("Impossible d'enregistrer cette exclusion. Vérifiez le chemin.".to_owned());
    }
    let mut prefs = PreferencesStore::default_path()
        .load_with_report()
        .preferences;
    prefs.exclusions = exclusions::paths();
    PreferencesStore::default_path().save(&prefs);
    Ok(prefs.exclusions)
}

#[tauri::command]
pub fn exclusions_remove(path: String) -> Vec<String> {
    exclusions::remove(&path);
    let mut prefs = PreferencesStore::default_path()
        .load_with_report()
        .preferences;
    prefs.exclusions = exclusions::paths();
    PreferencesStore::default_path().save(&prefs);
    prefs.exclusions
}

#[tauri::command]
pub fn schedule_save(
    schedule: ScheduleConfig,
    confirm_replace: bool,
) -> Result<ScheduleStatusDto, String> {
    if !cfg!(windows) {
        return Err("Le nettoyage planifié est indisponible dans cette version.".to_owned());
    }
    let core = schedule.to_core();
    core.validate()?;
    if core.is_enabled && SchedulerService::scheduled_task_exists() && !confirm_replace {
        return Err("TASK_EXISTS".to_owned());
    }

    let store = PreferencesStore::default_path();
    let mut prefs = store.load_with_report().preferences;
    prefs.schedule = schedule.clone();
    store.save(&prefs);

    if !SchedulerService::save_config(&core, None) {
        return Err("La configuration de planification n'a pas pu être enregistrée.".to_owned());
    }
    if core.is_enabled {
        if !SchedulerService::create_or_update_scheduled_task(&core) {
            return Err(
                "La tâche planifiée n'a pas pu être créée. Vérifiez les droits et le Planificateur Windows."
                    .to_owned(),
            );
        }
    } else if SchedulerService::scheduled_task_exists()
        && !SchedulerService::delete_scheduled_task()
    {
        return Err("La tâche planifiée n'a pas pu être supprimée.".to_owned());
    }

    Ok(build_schedule_status(&schedule))
}

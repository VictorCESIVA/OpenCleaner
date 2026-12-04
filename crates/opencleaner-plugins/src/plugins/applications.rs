//! Application plugins: generic app caches, Steam, Office/Thunderbird and
//! developer-tool caches.

use super::super::base::{days, enumerate_directories, SafeFileCleaner, ScanTarget};
use super::super::process;
use super::super::win_paths;
use opencleaner_contracts::{PluginCategory, RiskLevel};
use opencleaner_core::security::FileGuardianTrait;
use std::path::Path;
use std::sync::{Arc, RwLock};

// ---------------------------------------------------------------------------
// applications.caches
// ---------------------------------------------------------------------------

/// `applications.caches`
pub struct AppCacheCleanerPlugin(SafeFileCleaner);

impl AppCacheCleanerPlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        Self(SafeFileCleaner::new(
            "applications.caches",
            "Caches d'applications",
            "Caches et journaux de Slack, Notion, WhatsApp, Signal, Zoom, Microsoft Store, OneDrive et rapports de plantage",
            PluginCategory::Applications,
            RiskLevel::Safe,
            guardian,
            app_cache_targets,
        ))
    }
}

struct AppCacheTarget {
    root: AppRoot,
    segments: Vec<String>,
    description: String,
    age: std::time::Duration,
    process: Option<&'static str>,
}

#[derive(Clone, Copy)]
enum AppRoot {
    LocalAppData,
    AppData,
    #[allow(dead_code)]
    UserProfile,
}

fn app_cache_targets() -> Vec<ScanTarget> {
    let mut targets = Vec::new();
    let Some(local) = win_paths::local_appdata() else {
        return targets;
    };
    let Some(roaming) = win_paths::appdata() else {
        return targets;
    };
    let profile = win_paths::user_profile().unwrap_or_default();

    for app in electron_apps() {
        if app.process.map_or(false, process::is_running) {
            continue;
        }
        let root = match app.root {
            AppRoot::LocalAppData => &local,
            AppRoot::AppData => &roaming,
            AppRoot::UserProfile => &profile,
        };
        if root.is_empty() {
            continue;
        }
        let segments: Vec<&str> = app.segments.iter().map(String::as_str).collect();
        targets.push(
            ScanTarget::new(win_paths::join(root, &segments), app.description)
                .with_min_age(app.age),
        );
    }
    targets
}

fn segments(values: &[&str]) -> Vec<String> {
    values.iter().map(|s| (*s).to_owned()).collect()
}

fn electron_apps() -> Vec<AppCacheTarget> {
    let cache_age = days(7);
    let log_age = days(30);
    let mut targets = Vec::new();
    for (app, process_name) in [
        ("Slack", "slack"),
        ("Notion", "Notion"),
        ("WhatsApp", "WhatsApp"),
        ("Signal", "Signal"),
    ] {
        for directory in ["Cache", "Code Cache", "GPUCache"] {
            targets.push(AppCacheTarget {
                root: AppRoot::AppData,
                segments: segments(&[app, directory]),
                description: format!("Cache {app}"),
                age: cache_age,
                process: Some(process_name),
            });
        }
        targets.push(AppCacheTarget {
            root: AppRoot::AppData,
            segments: segments(&[app, "logs"]),
            description: format!("Journaux {app}"),
            age: cache_age,
            process: Some(process_name),
        });
    }
    targets.push(AppCacheTarget {
        root: AppRoot::AppData,
        segments: segments(&["Zoom", "logs"]),
        description: "Journaux Zoom".to_owned(),
        age: log_age,
        process: Some("Zoom"),
    });
    targets.push(AppCacheTarget {
        root: AppRoot::LocalAppData,
        segments: segments(&[
            "Packages",
            "Microsoft.WindowsStore_8wekyb3d8bbwe",
            "LocalCache",
        ]),
        description: "Cache du Microsoft Store".to_owned(),
        age: cache_age,
        process: None,
    });
    targets.push(AppCacheTarget {
        root: AppRoot::LocalAppData,
        segments: segments(&["Microsoft", "OneDrive", "logs"]),
        description: "Journaux OneDrive".to_owned(),
        age: log_age,
        process: None,
    });
    targets.push(AppCacheTarget {
        root: AppRoot::LocalAppData,
        segments: segments(&["Microsoft", "OneDrive", "setup", "logs"]),
        description: "Journaux d'installation OneDrive".to_owned(),
        age: log_age,
        process: None,
    });
    targets.push(AppCacheTarget {
        root: AppRoot::LocalAppData,
        segments: segments(&["Crashpad", "reports"]),
        description: "Rapport de plantage d'application".to_owned(),
        age: cache_age,
        process: None,
    });
    targets
}

// ---------------------------------------------------------------------------
// games.steam
// ---------------------------------------------------------------------------

/// `games.steam`
pub struct SteamCleanerPlugin(SafeFileCleaner);

impl SteamCleanerPlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        Self(
            SafeFileCleaner::new(
                "games.steam",
                "Caches Steam",
                "Caches et journaux anciens ; téléchargements en cours conservés",
                PluginCategory::Applications,
                RiskLevel::Recommended,
                guardian,
                steam_targets,
            )
            .with_can_clean(|| !process::is_running("steam")),
        )
    }
}

fn steam_targets() -> Vec<ScanTarget> {
    let mut targets = Vec::new();
    if process::is_running("steam") {
        return targets;
    }
    let mut roots = Vec::new();
    for base in [
        win_paths::program_files_x86(),
        win_paths::local_appdata(),
        win_paths::program_files(),
        win_paths::user_profile(),
    ] {
        if let Some(base) = base {
            roots.push(win_paths::join(&base, &["Steam"]));
        }
    }
    // Fixed drives, mirroring `DriveInfo.GetDrives()` for ready fixed disks.
    for letter in b'A'..=b'Z' {
        let drive_root = format!("{}:\\", letter as char);
        let path = Path::new(&drive_root);
        if !path.exists() {
            continue;
        }
        roots.push(win_paths::join(&drive_root, &["Steam"]));
        roots.push(win_paths::join(
            &drive_root,
            &["Program Files (x86)", "Steam"],
        ));
    }

    let mut seen = std::collections::HashSet::new();
    for root in roots {
        let key = root.to_ascii_lowercase();
        if !seen.insert(key) || !Path::new(&root).is_dir() {
            continue;
        }
        targets.push(
            ScanTarget::new(
                win_paths::join(&root, &["appcache", "httpcache"]),
                "Cache HTTP Steam",
            )
            .with_min_age(days(7)),
        );
        targets.push(
            ScanTarget::new(win_paths::join(&root, &["logs"]), "Journal Steam")
                .with_min_age(days(30)),
        );
        targets.push(
            ScanTarget::new(
                win_paths::join(&root, &["appcache", "librarycache"]),
                "Images Steam",
            )
            .with_min_age(days(30)),
        );
        targets.push(
            ScanTarget::new(
                win_paths::join(&root, &["steamapps", "shadercache"]),
                "Cache shaders Steam",
            )
            .with_risk(RiskLevel::Recommended)
            .with_min_age(days(30)),
        );
    }
    targets
}

// ---------------------------------------------------------------------------
// applications.office
// ---------------------------------------------------------------------------

/// `applications.office`
pub struct OfficeCleanerPlugin(SafeFileCleaner);

impl OfficeCleanerPlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        Self(SafeFileCleaner::new(
            "applications.office",
            "Office et Thunderbird",
            "Journaux Office et caches Thunderbird ; documents de récupération conservés",
            PluginCategory::Applications,
            RiskLevel::Safe,
            guardian,
            office_targets,
        ))
    }
}

fn office_targets() -> Vec<ScanTarget> {
    let mut targets = Vec::new();
    let (Some(local), Some(roaming)) = (win_paths::local_appdata(), win_paths::appdata()) else {
        return targets;
    };
    let office = win_paths::join(&local, &["Microsoft", "Office", "16.0"]);
    targets.push(
        ScanTarget::new(win_paths::join(&office, &["Telemetry"]), "Journal Office")
            .with_pattern("*.log")
            .with_min_age(days(30)),
    );

    let age = days(7);
    for root in [
        win_paths::join(&local, &["Thunderbird", "Profiles"]),
        win_paths::join(&roaming, &["Thunderbird", "Profiles"]),
    ] {
        for profile in enumerate_directories(&root, "*") {
            targets.push(
                ScanTarget::new(
                    win_paths::join(&profile, &["cache2", "entries"]),
                    "Cache Thunderbird",
                )
                .with_min_age(age),
            );
            targets.push(
                ScanTarget::new(
                    win_paths::join(&profile, &["startupCache"]),
                    "Cache de démarrage Thunderbird",
                )
                .with_min_age(age),
            );
            targets.push(
                ScanTarget::new(
                    win_paths::join(&profile, &["thumbnails"]),
                    "Miniatures Thunderbird",
                )
                .with_min_age(age),
            );
        }
    }
    targets
}

// ---------------------------------------------------------------------------
// dev.cleaner
// ---------------------------------------------------------------------------

/// Mutable toggles for the developer plugin. `scan_node_modules` and
/// `scan_docker` are kept for API compatibility but intentionally unused:
/// they contain working configuration/dependencies, not disposable caches.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct DevOptions {
    pub scan_node_modules: bool,
    pub scan_docker: bool,
    pub scan_npm_cache: bool,
    pub scan_yarn_cache: bool,
    pub scan_nuget_cache: bool,
    pub scan_pip_cache: bool,
    pub scan_gradle_cache: bool,
    pub scan_vs_code: bool,
    pub scan_discord: bool,
    pub scan_spotify: bool,
    pub scan_teams: bool,
    pub scan_jetbrains: bool,
    pub scan_ai_tools: bool,
}

impl Default for DevOptions {
    fn default() -> Self {
        Self {
            scan_node_modules: false,
            scan_docker: false,
            scan_npm_cache: true,
            scan_yarn_cache: true,
            scan_nuget_cache: true,
            scan_pip_cache: true,
            scan_gradle_cache: true,
            scan_vs_code: true,
            scan_discord: true,
            scan_spotify: true,
            scan_teams: true,
            scan_jetbrains: true,
            scan_ai_tools: true,
        }
    }
}

static DEV_OPTIONS: std::sync::OnceLock<RwLock<DevOptions>> = std::sync::OnceLock::new();

fn dev_options_store() -> &'static RwLock<DevOptions> {
    DEV_OPTIONS.get_or_init(|| RwLock::new(DevOptions::default()))
}

/// Process-wide developer-cache selections, set by the UI before a scan.
pub fn dev_options() -> DevOptions {
    dev_options_store()
        .read()
        .expect("dev options lock poisoned")
        .clone()
}

pub fn set_dev_options(options: DevOptions) {
    *dev_options_store()
        .write()
        .expect("dev options lock poisoned") = options;
}

pub fn reset_dev_options() {
    set_dev_options(DevOptions::default());
}

/// `dev.cleaner`
pub struct DevCleanerPlugin {
    inner: SafeFileCleaner,
    options: Arc<RwLock<DevOptions>>,
}

impl DevCleanerPlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        Self::with_options(guardian, DevOptions::default())
    }

    pub fn with_options(guardian: Arc<dyn FileGuardianTrait>, options: DevOptions) -> Self {
        let shared = Arc::new(RwLock::new(options));
        let captured = Arc::clone(&shared);
        let inner = SafeFileCleaner::new(
            "dev.cleaner",
            "Caches des développeurs",
            "Caches npm, Yarn, VS Code, applications et journaux JetBrains",
            PluginCategory::System,
            RiskLevel::Safe,
            guardian,
            move || dev_targets(&captured),
        )
        .with_can_clean({
            let captured = Arc::clone(&shared);
            move || {
                let options = captured.read().expect("dev options lock poisoned").clone();
                (!options.scan_vs_code || !process::is_running("Code"))
                    && (!options.scan_discord || !process::is_running("Discord"))
                    && (!options.scan_spotify || !process::is_running("Spotify"))
                    && (!options.scan_teams
                        || (!process::is_running("ms-teams") && !process::is_running("Teams")))
            }
        });
        Self {
            inner,
            options: shared,
        }
    }

    pub fn options(&self) -> DevOptions {
        self.options
            .read()
            .expect("dev options lock poisoned")
            .clone()
    }

    pub fn set_options(&self, options: DevOptions) {
        *self.options.write().expect("dev options lock poisoned") = options;
    }
}

#[async_trait::async_trait]
impl opencleaner_contracts::CleanerPlugin for DevCleanerPlugin {
    fn id(&self) -> &str {
        self.inner.id()
    }
    fn name(&self) -> &str {
        self.inner.name()
    }
    fn description(&self) -> &str {
        self.inner.description()
    }
    fn category(&self) -> PluginCategory {
        self.inner.category()
    }
    fn max_risk_level(&self) -> RiskLevel {
        self.inner.max_risk_level()
    }
    fn is_available(&self) -> bool {
        self.inner.is_available()
    }
    fn requires_admin(&self) -> bool {
        self.inner.requires_admin()
    }
    async fn analyze(
        &self,
        progress: Option<opencleaner_contracts::ProgressFn>,
        ct: opencleaner_contracts::CancellationToken,
    ) -> Result<Vec<opencleaner_contracts::CleanableItem>, String> {
        self.set_options(dev_options());
        self.inner.analyze(progress, ct).await
    }
    async fn clean(
        &self,
        items: &[opencleaner_contracts::CleanableItem],
        backup_manager: &dyn opencleaner_contracts::BackupManager,
        progress: Option<opencleaner_contracts::ProgressFn>,
        ct: opencleaner_contracts::CancellationToken,
    ) -> Result<opencleaner_contracts::OperationResult, String> {
        self.inner.clean(items, backup_manager, progress, ct).await
    }
}

fn dev_targets(options: &Arc<RwLock<DevOptions>>) -> Vec<ScanTarget> {
    let mut targets = Vec::new();
    let options = options.read().expect("dev options lock poisoned").clone();
    let (Some(roaming), Some(local)) = (win_paths::appdata(), win_paths::local_appdata()) else {
        return targets;
    };
    let profile = win_paths::user_profile().unwrap_or_default();
    let age = days(7);

    if options.scan_npm_cache {
        targets.push(
            ScanTarget::new(
                win_paths::join(&local, &["npm-cache", "_cacache"]),
                "Cache npm",
            )
            .with_min_age(age),
        );
        targets.push(
            ScanTarget::new(
                win_paths::join(&roaming, &["npm-cache", "_cacache"]),
                "Cache npm",
            )
            .with_min_age(age),
        );
        targets.push(
            ScanTarget::new(
                win_paths::join(&local, &["npm-cache", "_logs"]),
                "Journal npm",
            )
            .with_min_age(age),
        );
    }
    if options.scan_yarn_cache {
        targets.push(
            ScanTarget::new(win_paths::join(&local, &["Yarn", "Cache"]), "Cache Yarn")
                .with_min_age(age),
        );
    }
    if options.scan_nuget_cache {
        targets.push(
            ScanTarget::new(
                win_paths::join(&local, &["NuGet", "v3-cache"]),
                "Cache HTTP NuGet",
            )
            .with_min_age(days(14)),
        );
    }
    if options.scan_pip_cache {
        targets.push(
            ScanTarget::new(
                win_paths::join(&local, &["pip", "cache", "http"]),
                "Cache HTTP pip",
            )
            .with_min_age(days(14)),
        );
        targets.push(
            ScanTarget::new(
                win_paths::join(&local, &["pip", "cache", "http-v2"]),
                "Cache HTTP pip",
            )
            .with_min_age(days(14)),
        );
    }
    if options.scan_gradle_cache && !profile.is_empty() {
        targets.push(
            ScanTarget::new(
                win_paths::join(&profile, &[".gradle", "daemon"]),
                "Journal démon Gradle",
            )
            .with_pattern("*.out.log")
            .with_min_age(days(14)),
        );
        targets.push(
            ScanTarget::new(
                win_paths::join(&profile, &[".gradle", "caches", "build-cache-1"]),
                "Cache de build Gradle",
            )
            .with_min_age(days(30)),
        );
    }
    if options.scan_vs_code && !process::is_running("Code") {
        for directory in ["logs", "CachedExtensionVSIXs", "Cache", "CachedData"] {
            targets.push(
                ScanTarget::new(
                    win_paths::join(&roaming, &["Code", directory]),
                    "Cache VS Code",
                )
                .with_min_age(age),
            );
        }
    }
    if options.scan_discord && !process::is_running("Discord") {
        for directory in ["Cache", "Code Cache", "GPUCache"] {
            targets.push(
                ScanTarget::new(
                    win_paths::join(&roaming, &["discord", directory]),
                    "Cache Discord",
                )
                .with_min_age(age),
            );
        }
    }
    if options.scan_spotify && !process::is_running("Spotify") {
        targets.push(
            ScanTarget::new(
                win_paths::join(&local, &["Spotify", "Browser", "Cache"]),
                "Cache Spotify",
            )
            .with_min_age(age),
        );
    }
    if options.scan_teams && !process::is_running("ms-teams") && !process::is_running("Teams") {
        for directory in ["Cache", "Code Cache", "GPUCache"] {
            targets.push(
                ScanTarget::new(
                    win_paths::join(&roaming, &["Microsoft", "Teams", directory]),
                    "Cache Teams",
                )
                .with_min_age(age),
            );
        }
        targets.push(
            ScanTarget::new(
                win_paths::join(
                    &local,
                    &[
                        "Packages",
                        "MSTeams_8wekyb3d8bbwe",
                        "LocalCache",
                        "Microsoft",
                        "MSTeams",
                        "Logs",
                    ],
                ),
                "Journaux Teams",
            )
            .with_pattern("*.log")
            .with_min_age(age),
        );
    }
    if options.scan_jetbrains {
        for ide in enumerate_directories(&win_paths::join(&local, &["JetBrains"]), "*") {
            targets.push(
                ScanTarget::new(win_paths::join(&ide, &["log"]), "Journaux JetBrains")
                    .with_min_age(days(30)),
            );
        }
    }
    if options.scan_ai_tools {
        for (root, name) in [
            (win_paths::join(&roaming, &["Cursor"]), "Cursor"),
            (win_paths::join(&roaming, &["Claude"]), "Claude"),
            (win_paths::join(&roaming, &["ChatGPT"]), "ChatGPT"),
        ] {
            for directory in ["Cache", "Code Cache", "GPUCache", "logs"] {
                targets.push(
                    ScanTarget::new(
                        win_paths::join(&root, &[directory]),
                        format!("Cache {name}"),
                    )
                    .with_min_age(age),
                );
            }
        }
        for package in
            enumerate_directories(&win_paths::join(&local, &["Packages"]), "OpenAI.ChatGPT*")
        {
            for directory in ["Cache", "Code Cache", "GPUCache", "logs"] {
                targets.push(
                    ScanTarget::new(
                        win_paths::join(&package, &["LocalCache", "Roaming", "ChatGPT", directory]),
                        "Cache ChatGPT",
                    )
                    .with_min_age(age),
                );
            }
        }
        for directory in ["Cache", "Code Cache", "GPUCache", "logs"] {
            targets.push(
                ScanTarget::new(
                    win_paths::join(&local, &["Cursor", directory]),
                    "Cache Cursor",
                )
                .with_min_age(age),
            );
        }
    }
    targets
}

delegate_cleaner_plugin!(AppCacheCleanerPlugin);
delegate_cleaner_plugin!(SteamCleanerPlugin);
delegate_cleaner_plugin!(OfficeCleanerPlugin);

//! System plugins: temporary files, thumbnails and the disabled Windows
//! Update plugin.

use super::super::base::{days, hours, SafeFileCleaner, ScanTarget};
use super::super::win_paths;
use opencleaner_contracts::{PluginCategory, RiskLevel};
use opencleaner_core::security::FileGuardianTrait;
use std::path::Path;
use std::sync::Arc;

/// `system.temp`
pub struct SystemTempPlugin(SafeFileCleaner);

impl SystemTempPlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        Self(SafeFileCleaner::new(
            "system.temp",
            "Fichiers temporaires",
            "Fichiers temporaires anciens, hors Prefetch",
            PluginCategory::System,
            RiskLevel::ExpertOnly,
            guardian,
            system_temp_targets,
        ))
    }
}

fn system_temp_targets() -> Vec<ScanTarget> {
    let mut targets = Vec::new();
    if let Some(local) = win_paths::local_appdata() {
        let user_temp = win_paths::join(&local, &["Temp"]);
        if Path::new(&user_temp).is_dir() {
            targets.push(ScanTarget::new(&user_temp, "Fichier temporaire").with_min_age(hours(24)));
        }
        targets.push(
            ScanTarget::new(
                win_paths::join(&local, &["Microsoft", "Windows", "WER", "ReportArchive"]),
                "Rapport d'erreur Windows archivé",
            )
            .with_min_age(days(7)),
        );
        targets.push(
            ScanTarget::new(
                win_paths::join(&local, &["Microsoft", "Windows", "WER", "ReportQueue"]),
                "Rapport d'erreur Windows en attente",
            )
            .with_min_age(days(7)),
        );
        targets.push(
            ScanTarget::new(
                win_paths::join(&local, &["CrashDumps"]),
                "Vidage mémoire d'application (CrashDump)",
            )
            .with_risk(RiskLevel::Recommended)
            .with_pattern("*.dmp")
            .with_min_age(days(7)),
        );
        targets.push(
            ScanTarget::new(
                win_paths::join(&local, &["D3DSCache"]),
                "Cache de shaders DirectX",
            )
            .with_min_age(days(7)),
        );
    }
    if let Some(windows) = win_paths::windows_dir() {
        targets.push(
            ScanTarget::new(win_paths::join(&windows, &["Temp"]), "Temporaire Windows")
                .with_risk(RiskLevel::Recommended)
                .with_min_age(days(7)),
        );
        targets.push(
            ScanTarget::new(win_paths::join(&windows, &["Prefetch"]), "Prefetch Windows")
                .with_risk(RiskLevel::ExpertOnly)
                .with_pattern("*.pf")
                .non_recursive()
                .with_min_age(days(30)),
        );
    }
    targets
}

/// `system.thumbnailcache`
pub struct ThumbnailCachePlugin(SafeFileCleaner);

impl ThumbnailCachePlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        Self(SafeFileCleaner::new(
            "system.thumbnailcache",
            "Miniatures et icônes",
            "Caches régénérables de l'Explorateur, lorsqu'ils ne sont pas verrouillés",
            PluginCategory::System,
            RiskLevel::Safe,
            guardian,
            thumbnail_targets,
        ))
    }
}

fn thumbnail_targets() -> Vec<ScanTarget> {
    let mut targets = Vec::new();
    if let Some(local) = win_paths::local_appdata() {
        let explorer = win_paths::join(&local, &["Microsoft", "Windows", "Explorer"]);
        targets.push(
            ScanTarget::new(&explorer, "Miniatures Explorer")
                .with_pattern("thumbcache_*.db")
                .non_recursive(),
        );
        targets.push(
            ScanTarget::new(&explorer, "Icônes Explorer")
                .with_pattern("iconcache*.db")
                .non_recursive(),
        );
    }
    targets
}

/// `system.windowsupdate` — intentionally disabled.
pub struct WindowsUpdatePlugin(SafeFileCleaner);

impl WindowsUpdatePlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        Self(
            SafeFileCleaner::new(
                "system.windowsupdate",
                "Windows Update",
                "Utilisez Paramètres Windows > Stockage > Fichiers temporaires pour les mises à jour",
                PluginCategory::System,
                RiskLevel::ExpertOnly,
                guardian,
                || Vec::new(),
            )
            .with_available(false)
            .with_requires_admin(true),
        )
    }
}

delegate_cleaner_plugin!(SystemTempPlugin);
delegate_cleaner_plugin!(ThumbnailCachePlugin);
delegate_cleaner_plugin!(WindowsUpdatePlugin);

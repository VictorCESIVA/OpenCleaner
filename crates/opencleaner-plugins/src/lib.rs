//! # OpenCleaner plugins
//!
//! Rust port of the twelve C# cleaner plugins. Every destructive operation
//! goes through the shared `FileGuardian` (mandatory backup + TOCTOU
//! re-validation) or the Windows `RegistryGuardian`; scans are read-only and
//! fail closed on reparse points, exclusions, locked files and stale
//! selections.

pub mod base;
pub mod browser_options;
pub mod duplicate;
pub mod plugins;
mod process;
pub mod scheduled_run;
pub mod win_paths;

#[cfg(test)]
mod tests;

pub use base::{SafeFileCleaner, ScanTarget};
pub use plugins::*;

use opencleaner_contracts::CleanerPlugin;
use opencleaner_core::security::FileGuardianTrait;
use std::sync::Arc;

/// Registry of all built-in plugins. The UI and CLI consume this type rather
/// than constructing individual plugins themselves.
pub struct PluginRegistry {
    plugins: Vec<Arc<dyn CleanerPlugin>>,
}

impl PluginRegistry {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        let plugins: Vec<Arc<dyn CleanerPlugin>> = vec![
            Arc::new(SystemTempPlugin::new(guardian.clone())),
            Arc::new(ThumbnailCachePlugin::new(guardian.clone())),
            Arc::new(WindowsUpdatePlugin::new(guardian.clone())),
            Arc::new(RegistryCleanerPlugin::new()),
            Arc::new(PrivacyScannerPlugin::new(guardian.clone())),
            Arc::new(DiskAnalyzerPlugin::new(guardian.clone())),
            Arc::new(ChromeCleanerPlugin::new(guardian.clone())),
            Arc::new(AppCacheCleanerPlugin::new(guardian.clone())),
            Arc::new(SteamCleanerPlugin::new(guardian.clone())),
            Arc::new(OfficeCleanerPlugin::new(guardian.clone())),
            Arc::new(DevCleanerPlugin::new(guardian.clone())),
            Arc::new(DuplicateFinderPlugin::new(guardian)),
        ];
        Self { plugins }
    }

    /// All plugins, in display order.
    pub fn plugins(&self) -> Vec<Arc<dyn CleanerPlugin>> {
        self.plugins.clone()
    }

    pub fn by_id(&self, id: &str) -> Option<Arc<dyn CleanerPlugin>> {
        self.plugins
            .iter()
            .find(|plugin| plugin.id() == id)
            .cloned()
    }

    pub fn ids(&self) -> Vec<String> {
        self.plugins
            .iter()
            .map(|plugin| plugin.id().to_owned())
            .collect()
    }
}

/// Stable list of every plugin id, useful for assertions and docs.
pub const PLUGIN_IDS: &[&str] = &[
    "system.temp",
    "system.thumbnailcache",
    "system.windowsupdate",
    "registry.safe",
    "privacy.scanner",
    "disk.analyzer",
    "browser.chrome",
    "applications.caches",
    "games.steam",
    "applications.office",
    "dev.cleaner",
    "system.duplicates",
];

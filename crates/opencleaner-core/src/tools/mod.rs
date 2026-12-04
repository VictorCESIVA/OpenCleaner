//! Tooling services ported from `OpenCleaner.Core.Tools`.
//!
//! Everything that touches Windows (registry, shell32, winget) is behind
//! `#[cfg(windows)]` with inert fallbacks so the pure logic stays testable.

pub mod disk_usage;
pub mod installed;
pub mod maintenance;
pub mod startup;
pub mod system_info;
pub mod treemap;
pub mod winget;

pub use disk_usage::{
    DiskUsageNode, DiskUsageOptions, DiskUsageResult, DiskUsageService, ExtensionUsage,
    ProtectedChecker, ScanError,
};
pub use installed::{
    InstalledProgram, InstalledProgramService, InstalledSpaceEntry, InstalledSpaceMapper,
};
pub use maintenance::{
    RecycleBinInfo, RecycleBinService, SecureDeleteOutcome, SecureDeleteService, SpaceTrendPoint,
    SpaceTrendResult, SpaceTrendService,
};
pub use startup::{
    IconPathResolver, MachineStartupAction, MachineStartupKey, MachineStartupRequest,
    MachineStartupResult, MachineStartupService, StartupImpact, StartupImpactEstimator,
    StartupItem, StartupItemLocation, StartupItemService,
};
pub use system_info::{
    DiskSpaceAlert, DiskSpaceAlertService, SystemDiskInfo, SystemHealthInfo, SystemInfoService,
};
pub use treemap::{
    move_tile, squarify, TreemapBounds, TreemapDirection, TreemapInput, TreemapLayout,
    TreemapNavigator, TreemapTile,
};
pub use winget::{
    is_allowed_scope, is_allowed_source, WingetBatchResult, WingetPackageId, WingetPackageUpdate,
    WingetProgressFn, WingetResult, WingetUpgradeItem, WingetUpgradeList, WingetUpgradeParser,
    WingetUpgradePhase, WingetUpgradeService, WingetUpgradeTarget,
};

/// Expands `%NAME%` (and `$NAME` on non-Windows) environment variables the
/// same way the Windows registry returns expanded string values.
pub(crate) fn expand_env(input: &str) -> String {
    let mut value = input.trim().to_owned();
    // Iterate a bounded number of times to handle nested variables without
    // looping forever on a self-referential value.
    for _ in 0..8 {
        let before = value.clone();
        for (name, replacement) in std::env::vars() {
            let pattern = format!("%{name}%");
            if value.contains(&pattern) {
                value = value.replace(&pattern, &replacement);
            }
            if cfg!(not(windows)) {
                let pattern = format!("${name}");
                if value.contains(&pattern) {
                    value = value.replace(&pattern, &replacement);
                }
            }
        }
        if value == before {
            break;
        }
    }
    value
}

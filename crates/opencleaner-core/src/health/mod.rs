//! PC health diagnostics: a pure 100-point scorer, read-only collection and a
//! privacy-safe JSON export. Port of the C# `OpenCleaner.Core.Health` namespace.

pub mod check;
pub mod export;
pub mod models;
pub mod score;

pub use check::{is_reboot_pending, HealthCheckService};
pub use export::{
    create as create_health_export, create_default as create_default_health_export,
    to_json as health_export_to_json, HealthExportDisk, HealthExportDocument, HealthExportFinding,
    HealthExportHistory, HealthExportMetrics, HealthExportSection, HealthExportTrend,
    HealthExportTrendPoint, CURRENT_FORMAT_VERSION,
};
pub use models::{
    CacheSnapshot, CleanupHistoryLike, HealthArg, HealthDisk, HealthFinding, HealthMetrics,
    HealthReport, HealthSection, HealthSeverity, RecycleBinLike, SpaceTrendLike,
    SpaceTrendPointLike, StartupItemLike, SystemInfoLike,
};
pub use score::{evaluate as evaluate_health, format_uptime, grade_for, MAX_SCORE};

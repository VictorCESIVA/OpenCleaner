//! Export JSON d'un diagnostic, sans information personnelle.
//!
//! Aucun chemin de fichier, nom d'utilisateur ou contenu personnel ne figure
//! dans le document exporté : volumes, mesures, constats et compteurs seulement.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use super::models::{CleanupHistoryLike, HealthMetrics, HealthReport, SpaceTrendLike};

pub const CURRENT_FORMAT_VERSION: i32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthExportDisk {
    pub name: String,
    pub total_bytes: i64,
    pub free_bytes: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthExportMetrics {
    pub disks: Vec<HealthExportDisk>,
    pub total_memory_bytes: u64,
    pub available_memory_bytes: u64,
    pub uptime_hours: f64,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthExportSection {
    pub id: String,
    pub title: String,
    pub score: i32,
    pub max_score: i32,
    pub measured: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthExportFinding {
    pub id: String,
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub recommendation: String,
    pub action: Option<String>,
    pub reclaimable_bytes: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthExportHistory {
    pub cleanups: i32,
    pub files: i32,
    pub bytes: i64,
    pub last_cleanup_utc: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthExportTrendPoint {
    pub date: DateTime<Utc>,
    pub free_bytes: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthExportTrend {
    pub drive: String,
    pub latest_free_bytes: Option<i64>,
    pub delta_bytes: Option<i64>,
    pub points: Vec<HealthExportTrendPoint>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthExportDocument {
    pub format_version: i32,
    pub exported_at_utc: DateTime<Utc>,
    pub application: String,
    pub score: i32,
    pub max_score: i32,
    pub grade: String,
    pub reclaimable_bytes: i64,
    pub sections: Vec<HealthExportSection>,
    pub findings: Vec<HealthExportFinding>,
    pub metrics: HealthExportMetrics,
    pub history: Option<HealthExportHistory>,
    pub trend: Option<HealthExportTrend>,
}

/// Construit le document d'export à partir du rapport, des mesures et
/// d'historique/tendance facultatifs.
pub fn create(
    report: &HealthReport,
    metrics: &HealthMetrics,
    history: Option<&CleanupHistoryLike>,
    trend: Option<&SpaceTrendLike>,
    exported_at_utc: Option<DateTime<Utc>>,
    application: &str,
) -> HealthExportDocument {
    HealthExportDocument {
        format_version: CURRENT_FORMAT_VERSION,
        exported_at_utc: exported_at_utc.unwrap_or_else(Utc::now),
        application: application.to_owned(),
        score: report.score,
        max_score: report.max_score,
        grade: report.grade.clone(),
        reclaimable_bytes: report.reclaimable_bytes,
        sections: report
            .sections
            .iter()
            .map(|section| HealthExportSection {
                id: section.id.clone(),
                title: section.title.clone(),
                score: section.score,
                max_score: section.max_score,
                measured: section.measured,
            })
            .collect(),
        findings: report
            .findings
            .iter()
            .map(|finding| HealthExportFinding {
                id: finding.id.clone(),
                severity: finding.severity.as_str().to_owned(),
                title: finding.title.clone(),
                detail: finding.detail.clone(),
                recommendation: finding.recommendation.clone(),
                action: finding.action.clone(),
                reclaimable_bytes: finding.reclaimable_bytes,
            })
            .collect(),
        metrics: HealthExportMetrics {
            disks: metrics
                .disks
                .iter()
                .map(|disk| HealthExportDisk {
                    name: disk.name.clone(),
                    total_bytes: disk.total_bytes,
                    free_bytes: disk.free_bytes,
                })
                .collect(),
            total_memory_bytes: metrics.total_memory_bytes,
            available_memory_bytes: metrics.available_memory_bytes,
            uptime_hours: round_two(metrics.uptime.as_secs_f64() / 3_600.0),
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
        history: history.map(|history| HealthExportHistory {
            cleanups: history.cleanups,
            files: history.files,
            bytes: history.bytes,
            last_cleanup_utc: history.last_cleanup_utc,
        }),
        trend: trend.map(|trend| HealthExportTrend {
            drive: trend.drive.clone(),
            latest_free_bytes: trend.latest_free_bytes,
            delta_bytes: trend.delta_bytes,
            points: trend
                .points
                .iter()
                .map(|point| HealthExportTrendPoint {
                    date: point.date,
                    free_bytes: point.free_bytes,
                })
                .collect(),
        }),
    }
}

/// Variante sans historique ni tendance, avec l'horodatage courant.
pub fn create_default(report: &HealthReport, metrics: &HealthMetrics) -> HealthExportDocument {
    create(report, metrics, None, None, None, "OpenCleaner")
}

/// Sérialise le document en JSON indenté.
pub fn to_json(document: &HealthExportDocument) -> String {
    serde_json::to_string_pretty(document).expect("HealthExportDocument is always serializable")
}

fn round_two(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use chrono::{TimeZone, Utc};

    use super::*;
    use crate::health::models::{HealthDisk, SpaceTrendPointLike};
    use crate::health::score::evaluate;

    fn fixtures() -> (HealthReport, HealthMetrics) {
        let metrics = HealthMetrics {
            disks: vec![HealthDisk::new("C:", 1_000, 500)],
            total_memory_bytes: 8_000,
            available_memory_bytes: 4_000,
            uptime: Duration::from_secs(5_400), // 1,5 h
            recycle_bin_bytes: 100,
            recycle_bin_items: 2,
            enabled_startup_items: 12,
            disabled_startup_items: 3,
            temporary_bytes: 200,
            temporary_items: 4,
            browser_cache_bytes: 300,
            browser_cache_items: 5,
            reboot_pending: false,
        };
        (evaluate(&metrics), metrics)
    }

    #[test]
    fn create_builds_private_document() {
        let (report, metrics) = fixtures();
        let at = Utc.with_ymd_and_hms(2024, 3, 4, 5, 6, 7).unwrap();
        let history = CleanupHistoryLike {
            cleanups: 3,
            files: 42,
            bytes: 9_000,
            last_cleanup_utc: Some(at),
        };
        let trend = SpaceTrendLike {
            drive: "C:".to_owned(),
            latest_free_bytes: Some(500),
            delta_bytes: Some(-10),
            points: vec![SpaceTrendPointLike {
                date: at,
                free_bytes: 510,
            }],
        };
        let document = create(
            &report,
            &metrics,
            Some(&history),
            Some(&trend),
            Some(at),
            "OpenCleaner",
        );

        assert_eq!(document.format_version, 1);
        assert_eq!(document.exported_at_utc, at);
        assert_eq!(document.application, "OpenCleaner");
        assert_eq!(document.score, report.score);
        assert_eq!(document.sections.len(), 5);
        assert_eq!(document.findings.len(), report.findings.len());
        assert_eq!(document.metrics.uptime_hours, 1.5);
        assert_eq!(document.metrics.disks[0].name, "C:");
        assert_eq!(document.history.as_ref().unwrap().cleanups, 3);
        assert_eq!(document.trend.as_ref().unwrap().points.len(), 1);
        assert_eq!(document.trend.as_ref().unwrap().delta_bytes, Some(-10));
    }

    #[test]
    fn create_default_has_no_history_or_trend() {
        let (report, metrics) = fixtures();
        let document = create_default(&report, &metrics);
        assert!(document.history.is_none());
        assert!(document.trend.is_none());
        assert_eq!(document.application, "OpenCleaner");
    }

    #[test]
    fn export_json_is_indented_and_privacy_safe() {
        let (report, metrics) = fixtures();
        let at = Utc.with_ymd_and_hms(2024, 3, 4, 5, 6, 7).unwrap();
        let mut metrics_with_path = metrics;
        metrics_with_path.disks = vec![HealthDisk::new("C:", 1_000, 500)];
        let document = create(
            &report,
            &metrics_with_path,
            None,
            None,
            Some(at),
            "OpenCleaner",
        );
        let json = to_json(&document);

        assert!(json.contains('\n'));
        assert!(json.contains("\"format_version\": 1"));
        assert!(json.contains("\"grade\": \"Excellent\""));
        assert!(json.contains("\"uptime_hours\": 1.5"));
        // Les clés de traduction et les chemins personnels ne sont jamais exportés.
        assert!(!json.contains("title_key"));
        assert!(!json.contains("detail_key"));
        assert!(!json.contains("recommendation_key"));
        assert!(!json.contains("args"));
        assert!(!json.contains("C:\\Users"));
    }

    #[test]
    fn exported_severity_uses_stable_names() {
        let mut metrics = HealthMetrics::default();
        metrics.disks = vec![HealthDisk::new("C:", 100, 1)];
        let report = evaluate(&metrics);
        let document = create_default(&report, &metrics);
        let critical = document
            .findings
            .iter()
            .find(|finding| finding.id.starts_with("storage.low."))
            .unwrap();
        assert_eq!(critical.severity, "Critical");
        let json = to_json(&document);
        assert!(json.contains("\"severity\": \"Critical\""));
    }

    #[test]
    fn to_json_round_trips_with_serde() {
        let (report, metrics) = fixtures();
        let document = create_default(&report, &metrics);
        let json = to_json(&document);
        let decoded: HealthExportDocument = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, document);
    }
}

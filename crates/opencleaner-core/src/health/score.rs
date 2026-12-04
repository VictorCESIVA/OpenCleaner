//! Évaluation pure des mesures de santé en un score explicable.
//!
//! Toute la logique de cette module est une fonction pure : aucune lecture
//! disque, aucun registre, aucun accès réseau. Les seuils et les messages sont
//! portés fidèlement de `HealthScoreCalculator` (C#).

use std::time::Duration;

use super::models::{
    HealthArg, HealthFinding, HealthMetrics, HealthReport, HealthSection, HealthSeverity,
};

pub const MAX_SCORE: i32 = 100;
pub const STORAGE_MAX: i32 = 40;
pub const MEMORY_MAX: i32 = 20;
pub const STARTUP_MAX: i32 = 15;
pub const MAINTENANCE_MAX: i32 = 15;
pub const CLEANLINESS_MAX: i32 = 10;

const GIGA_BYTE: i64 = 1024 * 1024 * 1024;
const MEGA_BYTE: i64 = 1024 * 1024;

/// Calcule le rapport complet à partir des mesures (fonction pure).
pub fn evaluate(metrics: &HealthMetrics) -> HealthReport {
    let sections = vec![
        evaluate_storage(metrics),
        evaluate_memory(metrics),
        evaluate_startup(metrics),
        evaluate_maintenance(metrics),
        evaluate_cleanliness(metrics),
    ];

    let score: i32 = sections.iter().map(|section| section.score).sum();
    let reclaimable = add_saturated(
        add_saturated(
            metrics.temporary_bytes.max(0),
            metrics.browser_cache_bytes.max(0),
        ),
        metrics.recycle_bin_bytes.max(0),
    );

    let mut findings: Vec<HealthFinding> = sections
        .iter()
        .flat_map(|section| section.findings.iter().cloned())
        .collect();
    sort_findings(&mut findings);

    HealthReport {
        score,
        max_score: MAX_SCORE,
        grade: grade_for(score).to_owned(),
        sections,
        findings,
        reclaimable_bytes: reclaimable,
    }
}

/// Note qualitative d'un score.
pub fn grade_for(score: i32) -> &'static str {
    match score {
        90.. => "Excellent",
        75.. => "Bon",
        55.. => "À surveiller",
        _ => "Critique",
    }
}

/// Formate une durée en texte français (équivalent de `FormatUptime`).
pub fn format_uptime(uptime: Duration) -> String {
    let secs = uptime.as_secs();
    let total_days = secs as f64 / 86_400.0;
    if total_days >= 1.0 {
        let days = (secs / 86_400) as i64;
        let hours = (secs % 86_400) / 3_600;
        let word = if total_days < 2.0 { "jour" } else { "jours" };
        format!("{days} {word} et {hours} h")
    } else {
        let hours = (secs % 86_400) / 3_600;
        let minutes = (secs % 3_600) / 60;
        format!("{hours} h {minutes} min")
    }
}

// ---------------------------------------------------------------------------
// Sections
// ---------------------------------------------------------------------------

fn evaluate_storage(metrics: &HealthMetrics) -> HealthSection {
    let mut findings = Vec::new();
    let measured: Vec<&super::models::HealthDisk> = metrics
        .disks
        .iter()
        .filter(|disk| disk.total_bytes > 0)
        .collect();

    if measured.is_empty() {
        findings.push(
            HealthFinding::new(
                "storage.unknown",
                HealthSeverity::Advice,
                "Stockage non mesuré",
                "Windows n'a pas communiqué la capacité des disques.",
                "Vérifiez l'espace libre dans l'Explorateur de fichiers.",
                Some("disk"),
                None,
            )
            .with_keys(
                Some("Health.Storage.Unknown.Title"),
                Some("Health.Storage.Unknown.Detail"),
                Some("Health.Storage.Unknown.Recommendation"),
                None,
            ),
        );
        return section(
            "storage",
            "Stockage",
            STORAGE_MAX - 8,
            STORAGE_MAX,
            false,
            findings,
        );
    }

    let mut measured_with_ratio: Vec<(f64, &super::models::HealthDisk)> = measured
        .into_iter()
        .map(|disk| (free_ratio(disk), disk))
        .collect();
    measured_with_ratio.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut deduction = 0;
    for (free, disk) in measured_with_ratio {
        let (severity, points) = match free {
            f if f < 0.03 => (HealthSeverity::Critical, 30),
            f if f < 0.07 => (HealthSeverity::Critical, 24),
            f if f < 0.10 => (HealthSeverity::Warning, 16),
            f if f < 0.15 => (HealthSeverity::Advice, 8),
            f if f < 0.20 => (HealthSeverity::Advice, 4),
            _ => (HealthSeverity::Ok, 0),
        };
        if points <= 0 {
            continue;
        }
        deduction = deduction.max(points);
        let free_bytes = disk.free_bytes.max(0);
        let free_text = format_percent(free, 1);
        let size_free = format_size(free_bytes);
        let size_total = format_size(disk.total_bytes);
        let id = format!(
            "storage.low.{}",
            disk.name
                .trim_end_matches(|c| c == '\\' || c == '/')
                .to_lowercase()
        );
        findings.push(
            HealthFinding::new(
                id,
                severity,
                format!("Espace faible sur {}", disk.name),
                format!("{size_free} libres sur {size_total} ({free_text} disponible)."),
                "Repérez les dossiers volumineux avant de supprimer quoi que ce soit.",
                Some("disk"),
                None,
            )
            .with_keys(
                Some("Health.Storage.Low.Title"),
                Some("Health.Storage.Low.Detail"),
                Some("Health.Storage.Low.Recommendation"),
                Some(vec![
                    HealthArg::from(disk.name.as_str()),
                    HealthArg::from(size_free.as_str()),
                    HealthArg::from(size_total.as_str()),
                    HealthArg::from(free_text.as_str()),
                ]),
            ),
        );
    }

    if findings.is_empty() {
        findings.push(
            HealthFinding::new(
                "storage.ok",
                HealthSeverity::Ok,
                "Espace disque suffisant",
                "Chaque disque mesuré dispose d'au moins 20 % d'espace libre.",
                "Aucune action nécessaire.",
                Some("disk"),
                None,
            )
            .with_keys(
                Some("Health.Storage.Ok.Title"),
                Some("Health.Storage.Ok.Detail"),
                Some("Health.Storage.Ok.Recommendation"),
                None,
            ),
        );
    }

    section(
        "storage",
        "Stockage",
        STORAGE_MAX - deduction,
        STORAGE_MAX,
        true,
        findings,
    )
}

fn evaluate_memory(metrics: &HealthMetrics) -> HealthSection {
    let mut findings = Vec::new();
    if metrics.total_memory_bytes == 0 {
        findings.push(
            HealthFinding::new(
                "memory.unknown",
                HealthSeverity::Advice,
                "Mémoire non mesurée",
                "Windows n'a pas communiqué la mémoire installée.",
                "Vérifiez la mémoire dans le Gestionnaire des tâches.",
                None,
                None,
            )
            .with_keys(
                Some("Health.Memory.Unknown.Title"),
                Some("Health.Memory.Unknown.Detail"),
                Some("Health.Memory.Unknown.Recommendation"),
                None,
            ),
        );
        return section(
            "memory",
            "Mémoire",
            MEMORY_MAX - 6,
            MEMORY_MAX,
            false,
            findings,
        );
    }

    let total = metrics.total_memory_bytes;
    let available = metrics.available_memory_bytes.min(total);
    let used = (total - available) as f64 / total as f64;
    let (severity, deduction) = if used > 0.92 {
        (HealthSeverity::Critical, 16)
    } else if used > 0.85 {
        (HealthSeverity::Warning, 10)
    } else if used > 0.75 {
        (HealthSeverity::Advice, 4)
    } else {
        (HealthSeverity::Ok, 0)
    };

    let used_text = format_percent(used, 0);
    if deduction > 0 {
        let used_bytes = format_size((total - available) as i64);
        let total_text = format_size(total as i64);
        findings.push(
            HealthFinding::new(
                "memory.pressure",
                severity,
                "Mémoire très sollicitée",
                format!("{used_text} de la mémoire est utilisée ({used_bytes} sur {total_text})."),
                "Fermez les applications inutilisées et vérifiez les programmes lancés au démarrage.",
                Some("startup"),
                None,
            )
            .with_keys(
                Some("Health.Memory.Pressure.Title"),
                Some("Health.Memory.Pressure.Detail"),
                Some("Health.Memory.Pressure.Recommendation"),
                Some(vec![
                    HealthArg::from(used_text.as_str()),
                    HealthArg::from(used_bytes.as_str()),
                    HealthArg::from(total_text.as_str()),
                ]),
            ),
        );
    } else {
        findings.push(
            HealthFinding::new(
                "memory.ok",
                HealthSeverity::Ok,
                "Mémoire disponible",
                format!("{used_text} de la mémoire est utilisée."),
                "Aucune action nécessaire.",
                None,
                None,
            )
            .with_keys(
                Some("Health.Memory.Ok.Title"),
                Some("Health.Memory.Ok.Detail"),
                Some("Health.Memory.Ok.Recommendation"),
                Some(vec![HealthArg::from(used_text.as_str())]),
            ),
        );
    }

    section(
        "memory",
        "Mémoire",
        MEMORY_MAX - deduction,
        MEMORY_MAX,
        true,
        findings,
    )
}

fn evaluate_startup(metrics: &HealthMetrics) -> HealthSection {
    let enabled = metrics.enabled_startup_items.max(0);
    let (severity, deduction) = if enabled >= 35 {
        (HealthSeverity::Warning, 12)
    } else if enabled >= 25 {
        (HealthSeverity::Warning, 8)
    } else if enabled >= 15 {
        (HealthSeverity::Advice, 4)
    } else {
        (HealthSeverity::Ok, 0)
    };

    let mut findings = Vec::new();
    if deduction > 0 {
        findings.push(
            HealthFinding::new(
                "startup.many",
                severity,
                "Nombreux programmes au démarrage",
                format!("{enabled} éléments s'exécutent à l'ouverture de session. Chacun allonge le démarrage."),
                "Désactivez ceux que vous n'utilisez pas au quotidien ; OpenCleaner peut les réactiver.",
                Some("startup"),
                None,
            )
            .with_keys(
                Some("Health.Startup.Many.Title"),
                Some("Health.Startup.Many.Detail"),
                Some("Health.Startup.Many.Recommendation"),
                Some(vec![HealthArg::from(enabled as i64)]),
            ),
        );
    } else {
        findings.push(
            HealthFinding::new(
                "startup.ok",
                HealthSeverity::Ok,
                "Démarrage maîtrisé",
                format!("{enabled} élément(s) au démarrage."),
                "Aucune action nécessaire.",
                Some("startup"),
                None,
            )
            .with_keys(
                Some("Health.Startup.Ok.Title"),
                Some("Health.Startup.Ok.Detail"),
                Some("Health.Startup.Ok.Recommendation"),
                Some(vec![HealthArg::from(enabled as i64)]),
            ),
        );
    }

    section(
        "startup",
        "Démarrage",
        STARTUP_MAX - deduction,
        STARTUP_MAX,
        true,
        findings,
    )
}

fn evaluate_maintenance(metrics: &HealthMetrics) -> HealthSection {
    let mut findings = Vec::new();
    let mut deduction = 0;

    if metrics.reboot_pending {
        deduction += 8;
        findings.push(
            HealthFinding::new(
                "maintenance.reboot",
                HealthSeverity::Warning,
                "Redémarrage en attente",
                "Windows a terminé une installation qui nécessite un redémarrage.",
                "Redémarrez quand votre travail est enregistré pour appliquer les mises à jour.",
                Some("updates"),
                None,
            )
            .with_keys(
                Some("Health.Maintenance.Reboot.Title"),
                Some("Health.Maintenance.Reboot.Detail"),
                Some("Health.Maintenance.Reboot.Recommendation"),
                None,
            ),
        );
    }

    let (total_days, days, hours) = uptime_parts(metrics.uptime);
    if metrics.uptime > Duration::from_secs(30 * 86_400) {
        deduction += 4;
        let detail_key = if total_days < 2.0 {
            "Health.Maintenance.Uptime.DaysOne.Detail"
        } else {
            "Health.Maintenance.Uptime.Days.Detail"
        };
        let args: Vec<HealthArg> = if total_days < 2.0 {
            vec![HealthArg::from(hours as i64)]
        } else {
            vec![HealthArg::from(days), HealthArg::from(hours as i64)]
        };
        findings.push(
            HealthFinding::new(
                "maintenance.uptime",
                HealthSeverity::Advice,
                "Windows tourne depuis longtemps",
                format!("La session dure depuis {}.", format_uptime(metrics.uptime)),
                "Un redémarrage libère les ressources accumulées par les applications.",
                None,
                None,
            )
            .with_keys(
                Some("Health.Maintenance.Uptime.Title"),
                Some(detail_key),
                Some("Health.Maintenance.Uptime.Recommendation"),
                Some(args),
            ),
        );
    } else if metrics.uptime > Duration::from_secs(14 * 86_400) {
        deduction += 2;
        findings.push(
            HealthFinding::new(
                "maintenance.uptime",
                HealthSeverity::Advice,
                "Session longue",
                format!("La session dure depuis {}.", format_uptime(metrics.uptime)),
                "Un redémarrage occasionnel évite l'accumulation de ressources.",
                None,
                None,
            )
            .with_keys(
                Some("Health.Maintenance.Session.Title"),
                Some("Health.Maintenance.Uptime.Days.Detail"),
                Some("Health.Maintenance.Session.Recommendation"),
                Some(vec![HealthArg::from(days), HealthArg::from(hours as i64)]),
            ),
        );
    }

    if findings.is_empty() {
        findings.push(
            HealthFinding::new(
                "maintenance.ok",
                HealthSeverity::Ok,
                "Aucune maintenance en attente",
                "Pas de redémarrage requis et session récente.",
                "Aucune action nécessaire.",
                Some("updates"),
                None,
            )
            .with_keys(
                Some("Health.Maintenance.Ok.Title"),
                Some("Health.Maintenance.Ok.Detail"),
                Some("Health.Maintenance.Ok.Recommendation"),
                None,
            ),
        );
    }

    section(
        "maintenance",
        "Entretien",
        MAINTENANCE_MAX - deduction,
        MAINTENANCE_MAX,
        true,
        findings,
    )
}

fn evaluate_cleanliness(metrics: &HealthMetrics) -> HealthSection {
    let mut findings = Vec::new();
    let mut deduction = 0;

    let temporary = metrics.temporary_bytes.max(0);
    if temporary > 0 {
        let points = if temporary > 10 * GIGA_BYTE {
            5
        } else if temporary > 2 * GIGA_BYTE {
            3
        } else if temporary > 500 * MEGA_BYTE {
            1
        } else {
            0
        };
        deduction += points;
        if points > 0 {
            let size = format_size(temporary);
            let items = metrics.temporary_items.max(0);
            findings.push(
                HealthFinding::new(
                    "cleanliness.temporary",
                    HealthSeverity::Advice,
                    "Fichiers temporaires accumulés",
                    format!("{size} dans {items} élément(s)."),
                    "Analysez-les puis nettoyez uniquement ce que vous acceptez de perdre.",
                    Some("cleanTemp"),
                    Some(temporary),
                )
                .with_keys(
                    Some("Health.Cleanliness.Temporary.Title"),
                    Some("Health.Cleanliness.Temporary.Detail"),
                    Some("Health.Cleanliness.Temporary.Recommendation"),
                    Some(vec![
                        HealthArg::from(size.as_str()),
                        HealthArg::from(items as i64),
                    ]),
                ),
            );
        }
    }

    let browser = metrics.browser_cache_bytes.max(0);
    if browser > GIGA_BYTE {
        let points = if browser > 5 * GIGA_BYTE { 3 } else { 1 };
        deduction += points;
        let size = format_size(browser);
        let items = metrics.browser_cache_items.max(0);
        findings.push(
            HealthFinding::new(
                "cleanliness.browser",
                HealthSeverity::Advice,
                "Caches de navigateurs volumineux",
                format!("{size} de caches dans {items} fichier(s)."),
                "Fermez les navigateurs, puis nettoyez leurs caches. Vos favoris et mots de passe sont conservés.",
                Some("cleanBrowser"),
                Some(browser),
            )
            .with_keys(
                Some("Health.Cleanliness.Browser.Title"),
                Some("Health.Cleanliness.Browser.Detail"),
                Some("Health.Cleanliness.Browser.Recommendation"),
                Some(vec![
                    HealthArg::from(size.as_str()),
                    HealthArg::from(items as i64),
                ]),
            ),
        );
    }

    let recycle = metrics.recycle_bin_bytes.max(0);
    if recycle > 0 {
        let points = if recycle > 10 * GIGA_BYTE {
            4
        } else if recycle > 2 * GIGA_BYTE {
            2
        } else if recycle > 500 * MEGA_BYTE {
            1
        } else {
            0
        };
        deduction += points;
        if points > 0 {
            let size = format_size(recycle);
            let items = metrics.recycle_bin_items.max(0);
            findings.push(
                HealthFinding::new(
                    "cleanliness.recycle",
                    HealthSeverity::Advice,
                    "Corbeille volumineuse",
                    format!("{size} dans {items} élément(s)."),
                    "Vérifiez son contenu dans l'Explorateur : le vidage est définitif.",
                    Some("recycle"),
                    Some(recycle),
                )
                .with_keys(
                    Some("Health.Cleanliness.Recycle.Title"),
                    Some("Health.Cleanliness.Recycle.Detail"),
                    Some("Health.Cleanliness.Recycle.Recommendation"),
                    Some(vec![
                        HealthArg::from(size.as_str()),
                        HealthArg::from(items as i64),
                    ]),
                ),
            );
        }
    }

    if findings.is_empty() {
        findings.push(
            HealthFinding::new(
                "cleanliness.ok",
                HealthSeverity::Ok,
                "Peu de fichiers temporaires",
                "Les caches mesurés restent modestes.",
                "Aucune action nécessaire.",
                None,
                None,
            )
            .with_keys(
                Some("Health.Cleanliness.Ok.Title"),
                Some("Health.Cleanliness.Ok.Detail"),
                Some("Health.Cleanliness.Ok.Recommendation"),
                None,
            ),
        );
    }

    section(
        "cleanliness",
        "Propreté",
        CLEANLINESS_MAX - deduction,
        CLEANLINESS_MAX,
        true,
        findings,
    )
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn section(
    id: &str,
    title: &str,
    score: i32,
    max_score: i32,
    measured: bool,
    mut findings: Vec<HealthFinding>,
) -> HealthSection {
    sort_findings(&mut findings);
    HealthSection {
        id: id.to_owned(),
        title: title.to_owned(),
        score: score.clamp(0, max_score),
        max_score,
        measured,
        findings,
    }
}

fn sort_findings(findings: &mut [HealthFinding]) {
    findings.sort_by(|a, b| b.severity.cmp(&a.severity).then_with(|| a.id.cmp(&b.id)));
}

fn free_ratio(disk: &super::models::HealthDisk) -> f64 {
    if disk.total_bytes <= 0 {
        1.0
    } else {
        (disk.free_bytes as f64 / disk.total_bytes as f64).clamp(0.0, 1.0)
    }
}

fn add_saturated(left: i64, right: i64) -> i64 {
    left.saturating_add(right)
}

fn uptime_parts(uptime: Duration) -> (f64, i64, u64) {
    let secs = uptime.as_secs();
    (
        secs as f64 / 86_400.0,
        (secs / 86_400) as i64,
        (secs % 86_400) / 3_600,
    )
}

/// Formatte un nombre avec un séparateur décimal virgule (culture française).
fn format_decimal(value: f64, decimals: usize) -> String {
    let text = match decimals {
        0 => format!("{value:.0}"),
        1 => format!("{value:.1}"),
        _ => format!("{value:.2}"),
    };
    let mut text = text.replace('.', ",");
    if decimals > 0 && text.contains(',') {
        text = text.trim_end_matches('0').trim_end_matches(',').to_owned();
        if text.is_empty() || text == "-" {
            text = "0".to_owned();
        }
    }
    text
}

fn format_percent(ratio: f64, decimals: usize) -> String {
    format!("{} %", format_decimal(ratio * 100.0, decimals))
}

/// Équivalent local de `SizeFormatter.Format` (unités françaises par défaut).
fn format_size(bytes: i64) -> String {
    if bytes >= 1_099_511_627_776 {
        format!(
            "{} To",
            format_decimal(bytes as f64 / 1_099_511_627_776.0, 2)
        )
    } else if bytes >= 1_073_741_824 {
        format!("{} Go", format_decimal(bytes as f64 / 1_073_741_824.0, 2))
    } else if bytes >= 1_048_576 {
        format!("{} Mo", format_decimal(bytes as f64 / 1_048_576.0, 1))
    } else if bytes >= 1_024 {
        format!("{} Ko", (bytes as f64 / 1_024.0).round() as i64)
    } else {
        format!("{bytes} o")
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::health::models::HealthDisk;

    fn healthy() -> HealthMetrics {
        HealthMetrics {
            disks: vec![HealthDisk::new("C:", 1_000, 500)],
            total_memory_bytes: 1_000,
            available_memory_bytes: 500,
            uptime: Duration::from_secs(3_600),
            ..Default::default()
        }
    }

    fn section_score(report: &HealthReport, id: &str) -> i32 {
        report
            .sections
            .iter()
            .find(|section| section.id == id)
            .unwrap()
            .score
    }

    #[test]
    fn max_scores_sum_to_one_hundred() {
        assert_eq!(
            STORAGE_MAX + MEMORY_MAX + STARTUP_MAX + MAINTENANCE_MAX + CLEANLINESS_MAX,
            MAX_SCORE
        );
    }

    #[test]
    fn grade_boundaries() {
        assert_eq!(grade_for(89), "Bon");
        assert_eq!(grade_for(90), "Excellent");
        assert_eq!(grade_for(100), "Excellent");
        assert_eq!(grade_for(74), "À surveiller");
        assert_eq!(grade_for(75), "Bon");
        assert_eq!(grade_for(54), "Critique");
        assert_eq!(grade_for(55), "À surveiller");
    }

    #[test]
    fn healthy_metrics_give_full_score() {
        let report = evaluate(&healthy());
        assert_eq!(report.score, 100);
        assert_eq!(report.grade, "Excellent");
        assert_eq!(report.ratio(), 1.0);
        assert_eq!(report.sections.len(), 5);
        assert_eq!(report.reclaimable_bytes, 0);
    }

    #[test]
    fn storage_free_ratio_thresholds() {
        let cases: [(i64, i32, HealthSeverity); 6] = [
            (2, 10, HealthSeverity::Critical), // < 3 % => 30
            (5, 16, HealthSeverity::Critical), // < 7 % => 24
            (9, 24, HealthSeverity::Warning),  // < 10 % => 16
            (12, 32, HealthSeverity::Advice),  // < 15 % => 8
            (18, 36, HealthSeverity::Advice),  // < 20 % => 4
            (25, 40, HealthSeverity::Ok),      // >= 20 % => 0
        ];
        for (free, expected_score, expected_severity) in cases {
            let mut metrics = healthy();
            metrics.disks = vec![HealthDisk::new("C:\\", 100, free)];
            let report = evaluate(&metrics);
            assert_eq!(
                section_score(&report, "storage"),
                expected_score,
                "free={free}"
            );
            if expected_score < 40 {
                let finding = report
                    .findings
                    .iter()
                    .find(|finding| finding.id.starts_with("storage.low."))
                    .unwrap();
                assert_eq!(finding.severity, expected_severity);
                assert_eq!(finding.id, "storage.low.c:");
            }
        }
    }

    #[test]
    fn storage_takes_worst_disk_only() {
        let mut metrics = healthy();
        metrics.disks = vec![
            HealthDisk::new("C:", 100, 90),
            HealthDisk::new("D:", 100, 1),
        ];
        let report = evaluate(&metrics);
        assert_eq!(section_score(&report, "storage"), 10); // max(30, 0)
    }

    #[test]
    fn unknown_storage_and_memory_deduct_fixed_points() {
        let mut metrics = healthy();
        metrics.disks.clear();
        metrics.total_memory_bytes = 0;
        let report = evaluate(&metrics);
        assert_eq!(section_score(&report, "storage"), STORAGE_MAX - 8);
        assert_eq!(section_score(&report, "memory"), MEMORY_MAX - 6);
        let storage = report.sections.iter().find(|s| s.id == "storage").unwrap();
        assert!(!storage.measured);
        let memory = report.sections.iter().find(|s| s.id == "memory").unwrap();
        assert!(!memory.measured);
    }

    #[test]
    fn memory_used_thresholds() {
        let cases: [(u64, i32, HealthSeverity); 4] = [
            (7, MEMORY_MAX - 16, HealthSeverity::Critical), // 93 % -> > 0.92 => 16
            (13, MEMORY_MAX - 10, HealthSeverity::Warning), // 87 % -> > 0.85 => 10
            (20, MEMORY_MAX - 4, HealthSeverity::Advice),   // 80 % -> > 0.75 => 4
            (30, MEMORY_MAX, HealthSeverity::Ok),           // 70 % -> no deduction
        ];
        for (available, expected_score, expected_severity) in cases {
            let mut metrics = healthy();
            metrics.total_memory_bytes = 100;
            metrics.available_memory_bytes = available;
            let report = evaluate(&metrics);
            assert_eq!(
                section_score(&report, "memory"),
                expected_score,
                "available={available}"
            );
            let finding = report
                .findings
                .iter()
                .find(|finding| finding.id.starts_with("memory."))
                .unwrap();
            assert_eq!(finding.severity, expected_severity);
        }
    }

    #[test]
    fn available_memory_is_clamped_to_total() {
        let mut metrics = healthy();
        metrics.total_memory_bytes = 100;
        metrics.available_memory_bytes = 500; // > total
        let report = evaluate(&metrics);
        assert_eq!(section_score(&report, "memory"), MEMORY_MAX);
    }

    #[test]
    fn startup_count_thresholds() {
        let cases: [(i32, i32); 4] = [(35, 3), (25, 7), (15, 11), (14, 15)];
        for (enabled, expected) in cases {
            let mut metrics = healthy();
            metrics.enabled_startup_items = enabled;
            let report = evaluate(&metrics);
            assert_eq!(
                section_score(&report, "startup"),
                expected,
                "enabled={enabled}"
            );
        }
    }

    #[test]
    fn maintenance_reboot_and_uptime_deductions() {
        let mut metrics = healthy();
        metrics.reboot_pending = true;
        metrics.uptime = Duration::from_secs(31 * 86_400);
        let report = evaluate(&metrics);
        assert_eq!(
            section_score(&report, "maintenance"),
            MAINTENANCE_MAX - 8 - 4
        );
        assert!(report.findings.iter().any(|f| f.id == "maintenance.reboot"));
        assert!(report.findings.iter().any(|f| f.id == "maintenance.uptime"));
    }

    #[test]
    fn maintenance_long_session_deduction() {
        let mut metrics = healthy();
        metrics.uptime = Duration::from_secs(15 * 86_400);
        let report = evaluate(&metrics);
        assert_eq!(section_score(&report, "maintenance"), MAINTENANCE_MAX - 2);
        let finding = report
            .findings
            .iter()
            .find(|f| f.id == "maintenance.uptime")
            .unwrap();
        assert_eq!(finding.title, "Session longue");
    }

    #[test]
    fn cleanliness_deductions_and_reclaimable() {
        let mut metrics = healthy();
        metrics.temporary_bytes = 11 * GIGA_BYTE;
        metrics.browser_cache_bytes = 6 * GIGA_BYTE;
        metrics.recycle_bin_bytes = 11 * GIGA_BYTE;
        let report = evaluate(&metrics);
        assert_eq!(section_score(&report, "cleanliness"), 0); // 5+3+4 clamped
        let expected_reclaimable = 11 * GIGA_BYTE + 6 * GIGA_BYTE + 11 * GIGA_BYTE;
        assert_eq!(report.reclaimable_bytes, expected_reclaimable);
        for id in [
            "cleanliness.temporary",
            "cleanliness.browser",
            "cleanliness.recycle",
        ] {
            assert!(report.findings.iter().any(|f| f.id == id), "missing {id}");
        }
    }

    #[test]
    fn cleanliness_ignores_small_temp_and_negative_values() {
        let mut metrics = healthy();
        metrics.temporary_bytes = 500 * MEGA_BYTE; // exactly at threshold: 0 points
        metrics.recycle_bin_bytes = -100;
        metrics.browser_cache_bytes = -100;
        let report = evaluate(&metrics);
        assert_eq!(section_score(&report, "cleanliness"), CLEANLINESS_MAX);
        assert_eq!(report.reclaimable_bytes, 500 * MEGA_BYTE);
    }

    #[test]
    fn findings_sorted_by_severity_desc_then_id() {
        let mut metrics = healthy();
        metrics.disks = vec![HealthDisk::new("Z:", 100, 1)]; // Critical
        metrics.reboot_pending = true; // Warning
        metrics.temporary_bytes = 11 * GIGA_BYTE; // Advice
        let report = evaluate(&metrics);
        let severities: Vec<HealthSeverity> = report.findings.iter().map(|f| f.severity).collect();
        let mut sorted = severities.clone();
        sorted.sort_by(|a, b| b.cmp(a));
        assert_eq!(severities, sorted);
        // Ordre des identifiants à sévérité égale.
        let advice: Vec<&str> = report
            .findings
            .iter()
            .filter(|f| f.severity == HealthSeverity::Advice)
            .map(|f| f.id.as_str())
            .collect();
        let mut sorted_advice = advice.clone();
        sorted_advice.sort_unstable();
        assert_eq!(advice, sorted_advice);
    }

    #[test]
    fn uptime_formatting_french() {
        assert_eq!(format_uptime(Duration::from_secs(0)), "0 h 0 min");
        assert_eq!(
            format_uptime(Duration::from_secs(2 * 3_600 + 7 * 60)),
            "2 h 7 min"
        );
        assert_eq!(format_uptime(Duration::from_secs(30 * 60)), "0 h 30 min");
        assert_eq!(
            format_uptime(Duration::from_secs(86_400 + 3 * 3_600)),
            "1 jour et 3 h"
        );
        assert_eq!(
            format_uptime(Duration::from_secs(3 * 86_400 + 5 * 3_600)),
            "3 jours et 5 h"
        );
    }

    #[test]
    fn section_findings_also_sorted() {
        let mut metrics = healthy();
        metrics.reboot_pending = true;
        metrics.uptime = Duration::from_secs(31 * 86_400);
        let report = evaluate(&metrics);
        let maintenance = report
            .sections
            .iter()
            .find(|s| s.id == "maintenance")
            .unwrap();
        assert_eq!(maintenance.findings[0].severity, HealthSeverity::Warning);
        assert_eq!(maintenance.findings[1].severity, HealthSeverity::Advice);
    }
}

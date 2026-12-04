//! Headless scheduled cleanup shared by the GUI binary and tests.
//!
//! Mirrors the C# 1.7.1 background mode: only whitelisted plugin ids, only
//! `RiskLevel::Safe` file items, one transaction, a 25-minute timeout,
//! rollback on failure and a durable journal record. Cookies and history are
//! forced off for the duration of the run.

use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;
use opencleaner_contracts::{BackupManager, CancellationToken, CleanableItem, ItemType, RiskLevel};
use opencleaner_core::browser_clean_options::BrowserCleanOptions;
use opencleaner_core::scheduler::{ScheduleConfig, ScheduledRunJournal, ScheduledRunRecord};
use opencleaner_core::security::exclusions;
use opencleaner_core::security::FileGuardianTrait;
use opencleaner_core::transactions::{futures_block_on, CleanupTransactionScope};

use crate::PluginRegistry;

#[derive(Debug, Clone)]
pub struct ScheduledRunReport {
    pub record: ScheduledRunRecord,
    pub problems: Vec<String>,
}

impl ScheduledRunReport {
    pub fn exit_code(&self) -> i32 {
        if self.record.failures == 0 {
            0
        } else {
            1
        }
    }
}

pub fn is_safe_scheduled_item(item: &CleanableItem) -> bool {
    item.risk_level == RiskLevel::Safe
        && item.item_type == ItemType::File
        && !exclusions::is_excluded(&item.path)
        && !opencleaner_core::security::path_safety::is_critical(&item.path)
}

/// Runs the scheduled cleanup. The caller must initialise the transaction
/// manager (normally via `TransactionManager::new(None)`) and provide the
/// cancellation token that enforces the time limit.
pub fn run_scheduled_cleanup(
    config: &ScheduleConfig,
    backups: Arc<dyn BackupManager>,
    guardian: Arc<dyn FileGuardianTrait>,
    ct: CancellationToken,
) -> ScheduledRunReport {
    let mut problems = Vec::new();
    let mut files_processed = 0i32;
    let mut bytes_processed = 0i64;
    let mut failures = 0i32;

    if let Err(error) = config.validate() {
        problems.push(error);
        return finish(
            ScheduledRunRecord {
                completed_at: Utc::now(),
                files_cleaned: 0,
                bytes_processed: 0,
                failures: 1,
            },
            problems,
        );
    }

    if opencleaner_core::transactions::manager()
        .map(|manager| !manager.status().is_writable())
        .unwrap_or(false)
    {
        problems.push(
            opencleaner_core::transactions::manager()
                .map(|manager| manager.status().message_fr())
                .unwrap_or_else(|| "Journal de nettoyage indisponible.".to_owned()),
        );
        return finish(
            ScheduledRunRecord {
                completed_at: Utc::now(),
                files_cleaned: 0,
                bytes_processed: 0,
                failures: 1,
            },
            problems,
        );
    }

    if opencleaner_core::transactions::manager()
        .map(|manager| !manager.unfinished().is_empty())
        .unwrap_or(false)
    {
        problems.push(
            "Nettoyage automatique suspendu : une reprise est nécessaire dans OpenCleaner."
                .to_owned(),
        );
        return finish(
            ScheduledRunRecord {
                completed_at: Utc::now(),
                files_cleaned: 0,
                bytes_processed: 0,
                failures: 1,
            },
            problems,
        );
    }

    // The automatic mode never touches cookies or history, even if the user
    // enabled them for a manual browser cleanup.
    let previous_cookies = BrowserCleanOptions::include_cookies();
    let previous_history = BrowserCleanOptions::include_history();
    BrowserCleanOptions::set_include_cookies(false);
    BrowserCleanOptions::set_include_history(false);

    let scope = match CleanupTransactionScope::begin(config.create_backup) {
        Ok(scope) => Some(scope),
        Err(error) => {
            problems.push(format!("Transaction de nettoyage impossible : {error}"));
            failures += 1;
            None
        }
    };

    if scope.is_some() {
        let registry = PluginRegistry::new(guardian);
        let mut seen = std::collections::HashSet::new();
        for raw_id in &config.plugin_ids {
            if ct.is_cancelled() {
                problems.push("Durée limite atteinte : nettoyage interrompu.".to_owned());
                failures += 1;
                break;
            }
            let id = raw_id.trim();
            if !seen.insert(id.to_owned()) {
                continue;
            }
            if !ScheduleConfig::is_automatic_plugin(id) {
                problems.push(format!("Plugin non autorisé en mode automatique : {id}"));
                failures += 1;
                continue;
            }
            let Some(plugin) = registry.by_id(id) else {
                problems.push(format!("Plugin indisponible : {id}"));
                failures += 1;
                continue;
            };
            if !plugin.is_available() {
                problems.push(format!("Plugin non disponible sur ce système : {id}"));
                failures += 1;
                continue;
            }
            let items = match futures_block_on(plugin.analyze(None, ct.clone())) {
                Ok(items) => items
                    .into_iter()
                    .filter(is_safe_scheduled_item)
                    .collect::<Vec<_>>(),
                Err(error) => {
                    problems.push(format!("Analyse {id} : {error}"));
                    failures += 1;
                    continue;
                }
            };
            if items.is_empty() {
                continue;
            }
            if ct.is_cancelled() {
                problems.push(format!("Durée limite atteinte avant le nettoyage de {id}."));
                failures += 1;
                break;
            }
            match futures_block_on(plugin.clean(&items, backups.as_ref(), None, ct.clone())) {
                Ok(result) => {
                    let processed = result
                        .items_processed
                        .unwrap_or(0)
                        .clamp(0, items.len() as i32);
                    files_processed += processed;
                    bytes_processed += items.iter().map(|item| item.size.max(0)).sum::<i64>();
                    if !result.success {
                        problems.push(format!("{id} : {}", result.message));
                        failures += 1;
                    }
                }
                Err(error) => {
                    problems.push(format!("Nettoyage {id} : {error}"));
                    failures += 1;
                }
            }
        }
    }

    if let Some(scope) = scope {
        let outcome = if failures == 0 {
            scope.commit().map(|_| ())
        } else {
            scope
                .rollback(backups.as_ref())
                .map(|_| ())
                .map_err(|error| format!("Rollback incomplet : {error}"))
        };
        if let Err(error) = outcome {
            problems.push(error);
            failures += 1;
        }
    }

    BrowserCleanOptions::set_include_cookies(previous_cookies);
    BrowserCleanOptions::set_include_history(previous_history);

    finish(
        ScheduledRunRecord {
            completed_at: Utc::now(),
            files_cleaned: files_processed,
            bytes_processed,
            failures,
        },
        problems,
    )
}

fn finish(record: ScheduledRunRecord, problems: Vec<String>) -> ScheduledRunReport {
    ScheduledRunJournal::append(&record, None);
    append_background_log(&record);
    ScheduledRunReport { record, problems }
}

pub fn background_log_path() -> PathBuf {
    opencleaner_core::paths::open_cleaner_appdata().join("background.log")
}

fn append_background_log(record: &ScheduledRunRecord) {
    use std::io::Write;
    let path = background_log_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let line = format!(
        "[{}] {} fichier(s) - {:.1} Mo traités, {} erreur(s).\n",
        record.completed_at.format("%Y-%m-%d %H:%M:%S"),
        record.files_cleaned,
        record.bytes_processed as f64 / 1_048_576.0,
        record.failures
    );
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = file.write_all(line.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::DateTime;

    fn item(risk: RiskLevel, item_type: ItemType, path: &str) -> CleanableItem {
        let mut item = CleanableItem::new(
            uuid::Uuid::new_v4().to_string(),
            path,
            1,
            "test",
            risk,
            item_type,
        );
        item.parent_plugin_id = Some("test".to_owned());
        item
    }

    #[test]
    fn automatic_mode_accepts_only_safe_files_outside_exclusions() {
        assert!(is_safe_scheduled_item(&item(
            RiskLevel::Safe,
            ItemType::File,
            r"C:\Users\Test\AppData\Local\Temp\a.tmp"
        )));
        assert!(!is_safe_scheduled_item(&item(
            RiskLevel::Recommended,
            ItemType::File,
            r"C:\Users\Test\AppData\Local\Temp\a.tmp"
        )));
        assert!(!is_safe_scheduled_item(&item(
            RiskLevel::Safe,
            ItemType::Directory,
            r"C:\Users\Test\AppData\Local\Temp"
        )));
        let _guard = exclusions::override_for_tests([r"C:\Users\Test\Keep".to_owned()]);
        assert!(!is_safe_scheduled_item(&item(
            RiskLevel::Safe,
            ItemType::File,
            r"C:\Users\Test\Keep\a.tmp"
        )));
    }

    #[test]
    fn report_exit_code_matches_failures() {
        let ok = ScheduledRunReport {
            record: ScheduledRunRecord {
                completed_at: DateTime::from_timestamp(0, 0).unwrap(),
                files_cleaned: 1,
                bytes_processed: 1,
                failures: 0,
            },
            problems: Vec::new(),
        };
        assert_eq!(ok.exit_code(), 0);
        let bad = ScheduledRunReport {
            record: ScheduledRunRecord {
                failures: 1,
                ..ok.record
            },
            problems: Vec::new(),
        };
        assert_eq!(bad.exit_code(), 1);
    }
}

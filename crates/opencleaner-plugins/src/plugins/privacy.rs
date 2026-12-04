//! `privacy.scanner` — heuristic alerting only; never auto-cleaned.

use super::super::base::{enumerate_files, is_regular_path, ScannedFileSelection};
use super::super::win_paths;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use opencleaner_contracts::{
    CancellationToken, CleanableItem, CleanerPlugin, OperationResult, PluginCategory, ProgressFn,
    RiskLevel,
};
use opencleaner_core::security::FileGuardianTrait;
use regex::RegexBuilder;
use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::sync::Arc;
use uuid::Uuid;

const SUSPECT_NAMES: &[&str] = &[
    "password",
    "passwd",
    "mdp",
    "pwd",
    "secret",
    "token",
    "apikey",
    "api_key",
    "credentials",
    "private_key",
];
const TEXT_EXTENSIONS: &[&str] = &[
    ".log", ".txt", ".env", ".json", ".xml", ".yaml", ".yml", ".cfg", ".ini", ".config",
];
const CONTENT_PATTERN: &str =
    r"(token\s*=|api_key\s*=|bearer\s+|password\s*=|Authorization\s*:|private_key\s*=|secret\s*=)";
const MAX_DEPTH: usize = 3;
const MAX_CONTENT_BYTES: u64 = 102_400;
const MAX_FILE_BYTES: i64 = 512_000;

/// `privacy.scanner`
pub struct PrivacyScannerPlugin {
    guardian: Arc<dyn FileGuardianTrait>,
    roots: Vec<String>,
    pattern: regex::Regex,
    selection: ScannedFileSelection,
}

impl PrivacyScannerPlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        let mut roots = Vec::new();
        if let Some(local) = win_paths::local_appdata() {
            roots.push(win_paths::join(&local, &["Temp"]));
        }
        if let Some(profile) = win_paths::user_profile() {
            roots.push(win_paths::join(&profile, &["Downloads"]));
            roots.push(win_paths::join(&profile, &["Desktop"]));
        }
        Self::with_roots(guardian, roots)
    }

    /// Explicit roots — used by tests and by callers that want a narrower scan.
    pub fn with_roots<S: Into<String>>(
        guardian: Arc<dyn FileGuardianTrait>,
        roots: impl IntoIterator<Item = S>,
    ) -> Self {
        let mut unique = Vec::new();
        let mut seen = HashSet::new();
        for root in roots {
            let root = root.into();
            if root.trim().is_empty() {
                continue;
            }
            if seen.insert(root.to_ascii_lowercase()) {
                unique.push(root);
            }
        }
        Self {
            guardian,
            roots: unique,
            pattern: RegexBuilder::new(CONTENT_PATTERN)
                .case_insensitive(true)
                .build()
                .expect("valid sensitive-content regex"),
            selection: ScannedFileSelection::new(),
        }
    }
}

#[async_trait]
impl CleanerPlugin for PrivacyScannerPlugin {
    fn id(&self) -> &str {
        "privacy.scanner"
    }
    fn name(&self) -> &str {
        "Analyse de confidentialité"
    }
    fn description(&self) -> &str {
        "Signale les fichiers potentiellement sensibles pour examen manuel"
    }
    fn category(&self) -> PluginCategory {
        PluginCategory::System
    }
    fn max_risk_level(&self) -> RiskLevel {
        RiskLevel::ExpertOnly
    }
    fn is_available(&self) -> bool {
        cfg!(windows)
    }
    fn requires_admin(&self) -> bool {
        false
    }

    async fn analyze(
        &self,
        progress: Option<ProgressFn>,
        ct: CancellationToken,
    ) -> Result<Vec<CleanableItem>, String> {
        self.selection.reset();
        let mut items = Vec::new();
        let mut published: Vec<(CleanableItem, DateTime<Utc>)> = Vec::new();
        let mut visited = HashSet::new();

        for (index, root) in self.roots.iter().enumerate() {
            ct.throw_if_cancelled().map_err(|e| e.to_string())?;
            let files = enumerate_files(root, "*", true, MAX_DEPTH, &ct);
            for info in files {
                ct.throw_if_cancelled().map_err(|e| e.to_string())?;
                if !visited.insert(info.path.to_ascii_lowercase()) {
                    continue;
                }
                if self.guardian.is_system_critical_path_for_scan(&info.path) {
                    continue;
                }
                let suspect = SUSPECT_NAMES
                    .iter()
                    .find(|token| {
                        info.name
                            .as_bytes()
                            .windows(token.len())
                            .any(|window| window.eq_ignore_ascii_case(token.as_bytes()))
                    })
                    .copied();
                let can_inspect = suspect.is_none()
                    && info.size > 0
                    && info.size < MAX_FILE_BYTES
                    && (TEXT_EXTENSIONS
                        .iter()
                        .any(|ext| info.name.to_ascii_lowercase().ends_with(ext))
                        || info.name.to_ascii_lowercase().starts_with(".env"));

                let description = if let Some(token) = suspect {
                    Some(format!("Nom à vérifier — « {token} »"))
                } else if can_inspect && self.contains_sensitive_content(&info.path) {
                    Some(
                        "Motif d'identifiant sensible détecté — vérifier avant toute suppression"
                            .to_owned(),
                    )
                } else {
                    None
                };

                if let Some(description) = description {
                    if !is_regular_path(&info.path) {
                        continue;
                    }
                    let mut item = CleanableItem::new(
                        Uuid::new_v4().to_string(),
                        info.path.as_str(),
                        info.size,
                        description,
                        RiskLevel::ExpertOnly,
                        opencleaner_contracts::ItemType::File,
                    );
                    item.last_access_time = Some(info.last_access_utc);
                    item.parent_plugin_id = Some("privacy.scanner".to_owned());
                    published.push((item.clone(), info.last_write_utc));
                    items.push(item);
                }
            }
            if let Some(report) = &progress {
                report((index + 1) as f64 / self.roots.len().max(1) as f64);
            }
        }
        ct.throw_if_cancelled().map_err(|e| e.to_string())?;
        self.selection.publish_known(published);
        if let Some(report) = &progress {
            report(1.0);
        }
        Ok(items)
    }

    async fn clean(
        &self,
        items: &[CleanableItem],
        _backup_manager: &dyn opencleaner_contracts::BackupManager,
        progress: Option<ProgressFn>,
        ct: CancellationToken,
    ) -> Result<OperationResult, String> {
        ct.throw_if_cancelled().map_err(|e| e.to_string())?;
        Ok(self
            .selection
            .clean(items, self.guardian.as_ref(), progress, ct, None)
            .await)
    }
}

impl PrivacyScannerPlugin {
    fn contains_sensitive_content(&self, path: &str) -> bool {
        let Ok(file) = File::open(path) else {
            return false;
        };
        let mut buffer = Vec::new();
        if file
            .take(MAX_CONTENT_BYTES)
            .read_to_end(&mut buffer)
            .is_err()
        {
            return false;
        }
        let text = String::from_utf8_lossy(&buffer);
        self.pattern.is_match(&text)
    }
}

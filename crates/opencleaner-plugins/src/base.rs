//! Shared, fail-closed file-cleaning machinery.
//!
//! Port of the C# `SafeFileCleanerPlugin`, `PluginFileSafety` and
//! `ScannedFileSelection`. Every file plugin in this crate funnels its scan and
//! clean through here so that exclusions, system paths, reparse points, locked
//! files, stale selections and mandatory backups are enforced in one place.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use opencleaner_contracts::{
    CancellationToken, CleanableItem, CleanerPlugin, OperationResult, PluginCategory, ProgressFn,
    RiskLevel, SizeFormatter,
};
use opencleaner_core::security::exclusions;
use opencleaner_core::security::file_guardian::{glob_matches, FileGuardianTrait};
use opencleaner_core::security::path_safety;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use uuid::Uuid;

/// Message shown when an application that owns a cache is still running.
pub const APP_RUNNING_MESSAGE: &str =
    "Fermez les applications concernées puis relancez l'analyse avant de nettoyer.";

pub(crate) fn hours(n: u64) -> Duration {
    Duration::from_secs(n.saturating_mul(3_600))
}
pub(crate) fn days(n: u64) -> Duration {
    Duration::from_secs(n.saturating_mul(86_400))
}

/// A single directory to scan. Paths are built by the individual plugins from
/// Windows environment variables and therefore use backslashes.
#[derive(Debug, Clone)]
pub struct ScanTarget {
    pub path: String,
    pub description: String,
    pub risk: RiskLevel,
    pub pattern: String,
    pub min_age: Option<Duration>,
    pub recursive: bool,
    pub max_depth: usize,
}

impl ScanTarget {
    pub fn new(path: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            description: description.into(),
            risk: RiskLevel::Safe,
            pattern: "*".to_owned(),
            min_age: None,
            recursive: true,
            max_depth: usize::MAX,
        }
    }
    pub fn with_risk(mut self, risk: RiskLevel) -> Self {
        self.risk = risk;
        self
    }
    pub fn with_pattern(mut self, pattern: impl Into<String>) -> Self {
        self.pattern = pattern.into();
        self
    }
    pub fn with_min_age(mut self, age: Duration) -> Self {
        self.min_age = Some(age);
        self
    }
    pub fn non_recursive(mut self) -> Self {
        self.recursive = false;
        self
    }
    pub fn with_max_depth(mut self, depth: usize) -> Self {
        self.max_depth = depth;
        self
    }
}

fn to_utc(time: std::io::Result<SystemTime>) -> DateTime<Utc> {
    time.map(DateTime::<Utc>::from)
        .unwrap_or_else(|_| Utc::now())
}

/// Minimal `FileInfo` equivalent collected during a safe enumeration.
#[derive(Debug, Clone)]
pub(crate) struct FileInfo {
    pub path: String,
    pub name: String,
    pub size: i64,
    pub last_write_utc: DateTime<Utc>,
    pub last_access_utc: DateTime<Utc>,
}

/// True only for a fully qualified path whose chain contains no reparse point
/// (junction / symlink). Mirrors `PluginFileSafety.IsRegularPath`.
pub(crate) fn is_regular_path(path: &str) -> bool {
    Path::new(path).is_absolute() && !path_safety::has_reparse_point(path)
}

/// Non-recursive directory enumeration (`PluginFileSafety.GetEntries` with
/// `directories: true`), skipping reparse points and inaccessible folders.
pub(crate) fn enumerate_directories(root: &str, pattern: &str) -> Vec<String> {
    if !Path::new(root).is_dir() || path_safety::has_reparse_point(root) {
        return Vec::new();
    }
    let mut result = Vec::new();
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(_) => return result,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path_safety::has_reparse_point(&path.to_string_lossy()) {
            continue;
        }
        if !path.is_dir() {
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if glob_matches(&name, pattern) {
            result.push(path.to_string_lossy().into_owned());
        }
    }
    result
}

/// Stack-based enumeration faithful to the C# original: reparse points and
/// inaccessible entries are skipped, `pattern` is matched against the file
/// name only, and recursion is bounded by `max_depth`.
pub(crate) fn enumerate_files(
    root: &str,
    pattern: &str,
    recursive: bool,
    max_depth: usize,
    ct: &CancellationToken,
) -> Vec<FileInfo> {
    let mut result = Vec::new();
    if !Path::new(root).is_dir() || path_safety::has_reparse_point(root) {
        return result;
    }
    let mut pending: Vec<(PathBuf, usize)> = vec![(PathBuf::from(root), 0)];
    while let Some((directory, depth)) = pending.pop() {
        if ct.is_cancelled() {
            break;
        }
        if path_safety::has_reparse_point(&directory.to_string_lossy()) {
            continue;
        }
        let entries = match fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path_safety::has_reparse_point(&path.to_string_lossy()) {
                continue;
            }
            let metadata = match entry.metadata() {
                Ok(metadata) => metadata,
                Err(_) => continue,
            };
            if metadata.is_dir() {
                if recursive && depth < max_depth {
                    pending.push((path, depth + 1));
                }
                continue;
            }
            if !metadata.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            if !glob_matches(&name, pattern) {
                continue;
            }
            result.push(FileInfo {
                path: path.to_string_lossy().into_owned(),
                name,
                size: metadata.len() as i64,
                last_write_utc: to_utc(metadata.modified()),
                last_access_utc: to_utc(metadata.accessed()),
            });
        }
    }
    result
}

#[derive(Clone)]
struct ScannedEntry {
    item: CleanableItem,
    last_write_utc: DateTime<Utc>,
}

/// Selection published by the last scan. A clean request is honoured only when
/// the exact item instance is still present and its file is unchanged.
pub(crate) struct ScannedFileSelection {
    entries: Mutex<HashMap<String, ScannedEntry>>,
}

impl ScannedFileSelection {
    pub(crate) fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn reset(&self) {
        if let Ok(mut entries) = self.entries.lock() {
            entries.clear();
        }
    }

    pub(crate) fn publish_known(&self, published: Vec<(CleanableItem, DateTime<Utc>)>) {
        let mut entries = match self.entries.lock() {
            Ok(entries) => entries,
            Err(poisoned) => poisoned.into_inner(),
        };
        entries.clear();
        for (item, last_write_utc) in published {
            entries.insert(
                item.id.clone(),
                ScannedEntry {
                    item,
                    last_write_utc,
                },
            );
        }
    }

    pub(crate) fn is_valid(&self, item: &CleanableItem) -> bool {
        if item.item_type != opencleaner_contracts::ItemType::File {
            return false;
        }
        let entry = match self.entries.lock() {
            Ok(entries) => entries.get(&item.id).cloned(),
            Err(poisoned) => poisoned.into_inner().get(&item.id).cloned(),
        };
        let Some(entry) = entry else { return false };
        if entry.item != *item || !is_regular_path(&item.path) {
            return false;
        }
        match fs::metadata(&item.path) {
            Ok(metadata) => {
                metadata.is_file()
                    && metadata.len() as i64 == item.size
                    && to_utc(metadata.modified()) == entry.last_write_utc
            }
            Err(_) => false,
        }
    }

    /// Deletes the valid subset through the guardian (always with a backup),
    /// aggregates counts/bytes and reports French progress. `validate` lets
    /// the duplicate plugin add an extra safety check before each deletion.
    pub(crate) async fn clean(
        &self,
        items: &[CleanableItem],
        guardian: &dyn FileGuardianTrait,
        progress: Option<ProgressFn>,
        ct: CancellationToken,
        validate: Option<&(dyn Fn(&CleanableItem, &CancellationToken) -> bool + Sync)>,
    ) -> OperationResult {
        let mut unique: Vec<&CleanableItem> = Vec::new();
        let mut seen = HashSet::new();
        for item in items {
            if seen.insert(item.id.as_str()) {
                unique.push(item);
            }
        }
        let total = unique.len();
        let mut success = 0i32;
        let mut bytes = 0i64;
        for (index, item) in unique.iter().enumerate() {
            if ct.is_cancelled() {
                break;
            }
            let allowed = self.is_valid(item)
                && !guardian.is_system_critical_path(&item.path)
                && validate.map_or(true, |check| check(item, &ct));
            if allowed {
                let result = guardian.safe_delete(&item.path, true, ct.clone()).await;
                if result.success {
                    success += 1;
                    bytes += result.bytes_recovered.unwrap_or(0);
                } else {
                    log::warn!("Suppression refusée : {} ({})", item.path, result.message);
                }
            } else {
                log::warn!("Sélection absente, modifiée ou protégée : {}", item.path);
            }
            if let Some(report) = &progress {
                report((index + 1) as f64 / total.max(1) as f64);
            }
        }
        if let Some(report) = &progress {
            report(1.0);
        }
        OperationResult {
            success: success as usize == total,
            message: format!(
                "{}/{} fichiers supprimés ({} d'espace net récupéré)",
                success,
                total,
                SizeFormatter::format(bytes)
            ),
            transaction_id: Uuid::new_v4(),
            original_file: None,
            backup_path: None,
            items_processed: Some(success),
            bytes_recovered: Some(bytes),
            backup_id: None,
        }
    }
}

/// Reusable implementation behind most of the plugins.
pub struct SafeFileCleaner {
    id: String,
    name: String,
    description: String,
    category: PluginCategory,
    max_risk: RiskLevel,
    available: bool,
    requires_admin: bool,
    guardian: Arc<dyn FileGuardianTrait>,
    targets: Box<dyn Fn() -> Vec<ScanTarget> + Send + Sync>,
    can_clean: Box<dyn Fn() -> bool + Send + Sync>,
    selection: ScannedFileSelection,
}

impl SafeFileCleaner {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        description: impl Into<String>,
        category: PluginCategory,
        max_risk: RiskLevel,
        guardian: Arc<dyn FileGuardianTrait>,
        targets: impl Fn() -> Vec<ScanTarget> + Send + Sync + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            description: description.into(),
            category,
            max_risk,
            available: cfg!(windows),
            requires_admin: false,
            guardian,
            targets: Box::new(targets),
            can_clean: Box::new(|| true),
            selection: ScannedFileSelection::new(),
        }
    }

    pub fn with_available(mut self, available: bool) -> Self {
        self.available = available;
        self
    }

    pub fn with_requires_admin(mut self, requires_admin: bool) -> Self {
        self.requires_admin = requires_admin;
        self
    }

    pub fn with_can_clean(mut self, can_clean: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        self.can_clean = Box::new(can_clean);
        self
    }

    pub fn guardian(&self) -> &Arc<dyn FileGuardianTrait> {
        &self.guardian
    }
}

#[async_trait]
impl CleanerPlugin for SafeFileCleaner {
    fn id(&self) -> &str {
        &self.id
    }
    fn name(&self) -> &str {
        &self.name
    }
    fn description(&self) -> &str {
        &self.description
    }
    fn category(&self) -> PluginCategory {
        self.category
    }
    fn max_risk_level(&self) -> RiskLevel {
        self.max_risk
    }
    fn is_available(&self) -> bool {
        self.available
    }
    fn requires_admin(&self) -> bool {
        self.requires_admin
    }

    async fn analyze(
        &self,
        progress: Option<ProgressFn>,
        ct: CancellationToken,
    ) -> Result<Vec<CleanableItem>, String> {
        self.selection.reset();
        ct.throw_if_cancelled().map_err(|e| e.to_string())?;
        let targets = (self.targets)();
        let mut items = Vec::new();
        let mut published = Vec::new();
        let mut visited = HashSet::new();
        let now = Utc::now();
        let target_count = targets.len();

        for (index, target) in targets.into_iter().enumerate() {
            ct.throw_if_cancelled().map_err(|e| e.to_string())?;
            let files = enumerate_files(
                &target.path,
                &target.pattern,
                target.recursive,
                target.max_depth,
                &ct,
            );
            for info in files {
                ct.throw_if_cancelled().map_err(|e| e.to_string())?;
                let key = info.path.to_ascii_lowercase();
                if !visited.insert(key) {
                    continue;
                }
                if exclusions::is_excluded(&info.path) {
                    continue;
                }
                let last_use = if info.last_write_utc > info.last_access_utc {
                    info.last_write_utc
                } else {
                    info.last_access_utc
                };
                if let Some(min_age) = target.min_age {
                    if now
                        .signed_duration_since(last_use)
                        .to_std()
                        .unwrap_or_default()
                        < min_age
                    {
                        continue;
                    }
                }
                if self.guardian.is_system_critical_path_for_scan(&info.path)
                    || self.guardian.is_file_locked(&info.path)
                {
                    continue;
                }
                let mut item = CleanableItem::new_file(
                    info.path.as_str(),
                    info.size,
                    format!("{} — {}", target.description, info.name),
                    target.risk,
                    &self.id,
                );
                item.last_access_time = Some(info.last_access_utc);
                published.push((item.clone(), info.last_write_utc));
                items.push(item);
            }
            if let Some(report) = &progress {
                report((index + 1) as f64 / target_count.max(1) as f64);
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
        if !(self.can_clean)() {
            return Ok(OperationResult::failure(
                APP_RUNNING_MESSAGE,
                Uuid::new_v4(),
            ));
        }
        Ok(self
            .selection
            .clean(items, self.guardian.as_ref(), progress, ct, None)
            .await)
    }
}

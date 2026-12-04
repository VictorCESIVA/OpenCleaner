//! `system.duplicates` — personal-file duplicates with a guaranteed keeper.

use super::super::base::{enumerate_files, is_regular_path, ScannedFileSelection};
use super::super::duplicate::{self, Candidate};
use super::super::win_paths;
use async_trait::async_trait;
use opencleaner_contracts::{
    CancellationToken, CleanableItem, CleanerPlugin, ItemType, OperationResult, PluginCategory,
    ProgressFn, RiskLevel,
};
use opencleaner_core::hash::compute_hash;
use opencleaner_core::security::exclusions;
use opencleaner_core::security::hard_link::has_single_link;
use opencleaner_core::security::FileGuardianTrait;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};
use uuid::Uuid;

const DEFAULT_MIN_SIZE_BYTES: i64 = 1024 * 1024;
const HASH_THREADS: usize = 4;

#[derive(Clone)]
struct DuplicateEvidence {
    group_id: String,
    hash: String,
}

/// `system.duplicates`
pub struct DuplicateFinderPlugin {
    guardian: Arc<dyn FileGuardianTrait>,
    roots: Vec<String>,
    min_size_bytes: AtomicI64,
    selection: ScannedFileSelection,
    members: Mutex<HashMap<String, Vec<String>>>,
    evidence: Mutex<HashMap<String, DuplicateEvidence>>,
}

impl DuplicateFinderPlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        Self::with_roots(guardian, default_roots())
    }

    /// Explicit roots — used by tests and embedders that scan custom folders.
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
            min_size_bytes: AtomicI64::new(DEFAULT_MIN_SIZE_BYTES),
            selection: ScannedFileSelection::new(),
            members: Mutex::new(HashMap::new()),
            evidence: Mutex::new(HashMap::new()),
        }
    }

    pub fn min_file_size_bytes(&self) -> i64 {
        self.min_size_bytes.load(Ordering::Relaxed)
    }

    /// The value is clamped to at least 1 KiB.
    pub fn set_min_file_size_bytes(&self, value: i64) {
        self.min_size_bytes
            .store(value.max(1024), Ordering::Relaxed);
    }
}

fn default_roots() -> Vec<String> {
    let Some(profile) = win_paths::user_profile() else {
        return Vec::new();
    };
    [
        "Documents",
        "Desktop",
        "Pictures",
        "Videos",
        "Music",
        "Downloads",
    ]
    .iter()
    .map(|folder| win_paths::join(&profile, &[folder]))
    .collect()
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

#[async_trait]
impl CleanerPlugin for DuplicateFinderPlugin {
    fn id(&self) -> &str {
        "system.duplicates"
    }
    fn name(&self) -> &str {
        "Détecteur de doublons"
    }
    fn description(&self) -> &str {
        "Compare les fichiers personnels de plus de 1 Mo ; suppression après vérification"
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
        if let Ok(mut members) = self.members.lock() {
            members.clear();
        }
        if let Ok(mut evidence) = self.evidence.lock() {
            evidence.clear();
        }
        ct.throw_if_cancelled().map_err(|e| e.to_string())?;

        let minimum = self.min_file_size_bytes();
        let mut candidates = Vec::new();
        let mut last_access: HashMap<String, chrono::DateTime<chrono::Utc>> = HashMap::new();
        let mut visited = HashSet::new();
        for root in &self.roots {
            ct.throw_if_cancelled().map_err(|e| e.to_string())?;
            for info in enumerate_files(root, "*", true, usize::MAX, &ct) {
                ct.throw_if_cancelled().map_err(|e| e.to_string())?;
                if !visited.insert(info.path.to_ascii_lowercase()) {
                    continue;
                }
                if info.size < minimum
                    || exclusions::is_excluded(&info.path)
                    || self.guardian.is_system_critical_path_for_scan(&info.path)
                {
                    continue;
                }
                last_access.insert(info.path.to_ascii_lowercase(), info.last_access_utc);
                candidates.push(Candidate {
                    path: info.path,
                    size: info.size,
                    last_write_utc: info.last_write_utc,
                });
            }
        }

        let size_groups = duplicate::group_by_size(candidates);
        let suspects = duplicate::partial_suspects(&size_groups);
        let total = suspects.len();
        let hashes = duplicate::group_by_full_hash(suspects, HASH_THREADS);
        if let Some(report) = &progress {
            report(1.0);
        }
        let _ = total;

        let mut items = Vec::new();
        let mut published = Vec::new();
        let mut sorted_groups: Vec<_> = hashes.into_iter().collect();
        sorted_groups.sort_by(|left, right| left.0.cmp(&right.0));
        for (hash, group) in sorted_groups {
            ct.throw_if_cancelled().map_err(|e| e.to_string())?;
            if group.len() < 2 {
                continue;
            }
            let mut sorted = group;
            sorted.sort_by(|left, right| {
                left.path
                    .to_ascii_lowercase()
                    .cmp(&right.path.to_ascii_lowercase())
            });
            let eligible: Vec<Candidate> = sorted
                .into_iter()
                .filter(|candidate| {
                    if !is_regular_path(&candidate.path) || !has_single_link(&candidate.path) {
                        log::debug!(
                            "Doublon ignoré : plusieurs liens physiques ({})",
                            candidate.path
                        );
                        false
                    } else {
                        true
                    }
                })
                .collect();
            if eligible.len() < 2 {
                continue;
            }

            let reference = eligible[0].path.clone();
            let group_id = Uuid::new_v4().to_string();
            if let Ok(mut members) = self.members.lock() {
                members.insert(
                    group_id.clone(),
                    eligible
                        .iter()
                        .map(|candidate| candidate.path.clone())
                        .collect(),
                );
            }
            for candidate in eligible {
                let mut item = CleanableItem::new(
                    Uuid::new_v4().to_string(),
                    candidate.path.as_str(),
                    candidate.size,
                    format!("Identique à « {} »", file_name(&reference)),
                    RiskLevel::ExpertOnly,
                    ItemType::File,
                );
                item.last_access_time = last_access
                    .get(&candidate.path.to_ascii_lowercase())
                    .copied();
                item.parent_plugin_id = Some("system.duplicates".to_owned());
                item.duplicate_group_id = Some(group_id.clone());
                item.original_path = Some(reference.clone());
                if let Ok(mut evidence) = self.evidence.lock() {
                    evidence.insert(
                        item.id.clone(),
                        DuplicateEvidence {
                            group_id: group_id.clone(),
                            hash: hash.clone(),
                        },
                    );
                }
                published.push((item.clone(), candidate.last_write_utc));
                items.push(item);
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
        let mut requested: Vec<&CleanableItem> = Vec::new();
        let mut seen = HashSet::new();
        for item in items {
            if seen.insert(item.id.as_str()) {
                requested.push(item);
            }
        }
        let deleted_paths: HashSet<String> = requested
            .iter()
            .map(|item| item.path.to_ascii_lowercase())
            .collect();

        let mut keepers_by_group: HashMap<String, String> = HashMap::new();
        if let Ok(members) = self.members.lock() {
            for (group_id, paths) in members.iter() {
                if let Some(keeper) = paths.iter().find(|path| {
                    !deleted_paths.contains(&path.to_ascii_lowercase())
                        && std::path::Path::new(path).is_file()
                }) {
                    keepers_by_group.insert(group_id.clone(), keeper.clone());
                }
            }
        }

        let keepers: Mutex<HashMap<String, (File, String)>> = Mutex::new(HashMap::new());
        let validate = |item: &CleanableItem, _ct: &CancellationToken| -> bool {
            let evidence = match self
                .evidence
                .lock()
                .ok()
                .and_then(|map| map.get(&item.id).cloned())
            {
                Some(evidence) => evidence,
                None => return false,
            };
            let keeper = match keepers_by_group.get(&evidence.group_id) {
                Some(keeper) => keeper,
                None => return false,
            };
            if item.path.eq_ignore_ascii_case(keeper)
                || !is_regular_path(keeper)
                || !has_single_link(&item.path)
            {
                return false;
            }

            let mut cache = match keepers.lock() {
                Ok(cache) => cache,
                Err(poisoned) => poisoned.into_inner(),
            };
            let keeper_hash = if let Some((_, hash)) = cache.get(keeper) {
                hash.clone()
            } else {
                let hash = match compute_hash(keeper) {
                    Ok(hash) => hash,
                    Err(_) => return false,
                };
                // Keep the surviving copy open throughout the cleanup so its
                // identity cannot change underneath us.
                let handle = match File::open(keeper) {
                    Ok(handle) => handle,
                    Err(_) => return false,
                };
                cache.insert(keeper.clone(), (handle, hash.clone()));
                hash
            };
            drop(cache);

            let copy_hash = match compute_hash(&item.path) {
                Ok(hash) => hash,
                Err(_) => return false,
            };
            keeper_hash.eq_ignore_ascii_case(&evidence.hash)
                && copy_hash.eq_ignore_ascii_case(&evidence.hash)
        };

        let owned: Vec<CleanableItem> = requested.into_iter().cloned().collect();
        Ok(self
            .selection
            .clean(
                &owned,
                self.guardian.as_ref(),
                progress,
                ct,
                Some(&validate),
            )
            .await)
    }
}

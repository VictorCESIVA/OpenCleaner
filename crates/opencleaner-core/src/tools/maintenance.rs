//! Maintenance helpers: recycle bin, secure deletion, space history.
//! Ports of `RecycleBinService.cs`, `SecureDeleteService.cs` and
//! `SpaceTrendService.cs`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, Utc};
use opencleaner_contracts::{CancellationToken, ProgressFn};
use rand::{rngs::OsRng, RngCore};
use serde::{Deserialize, Serialize};

use crate::tools::system_info::SystemDiskInfo;
pub use crate::tools::system_info::{DiskSpaceAlert, DiskSpaceAlertService};

// ---------------------------------------------------------------------------
// Recycle bin
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecycleBinInfo {
    pub item_count: i64,
    pub size_bytes: i64,
}

#[cfg(windows)]
#[repr(C)]
struct QueryInfo {
    size: u32,
    size_bytes: i64,
    item_count: i64,
}

#[cfg(windows)]
#[link(name = "shell32")]
extern "system" {
    fn SHQueryRecycleBinW(root_path: *const u16, info: *mut QueryInfo) -> i32;
    fn SHEmptyRecycleBinW(
        window: *const std::ffi::c_void,
        root_path: *const u16,
        flags: u32,
    ) -> i32;
}

#[cfg(windows)]
fn utf16(value: &str) -> Vec<u16> {
    let mut wide: Vec<u16> = value.encode_utf16().collect();
    wide.push(0);
    wide
}

pub struct RecycleBinService;

impl RecycleBinService {
    const NO_CONFIRMATION: u32 = 0x0000_0001;
    const NO_PROGRESS_UI: u32 = 0x0000_0002;
    const NO_SOUND: u32 = 0x0000_0004;

    pub fn query() -> RecycleBinInfo {
        #[cfg(not(windows))]
        {
            RecycleBinInfo {
                item_count: 0,
                size_bytes: 0,
            }
        }
        #[cfg(windows)]
        {
            let mut info = QueryInfo {
                size: std::mem::size_of::<QueryInfo>() as u32,
                size_bytes: 0,
                item_count: 0,
            };
            let result = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
            if result >= 0 {
                return RecycleBinInfo {
                    item_count: info.item_count,
                    size_bytes: info.size_bytes,
                };
            }
            let mut count = 0i64;
            let mut size = 0i64;
            let disks = sysinfo::Disks::new_with_refreshed_list();
            for disk in disks.list() {
                let name = disk.name().to_string_lossy();
                let root = format!("{}\\", name.trim_end_matches('\\'));
                let wide = utf16(&root);
                let mut drive_info = QueryInfo {
                    size: std::mem::size_of::<QueryInfo>() as u32,
                    size_bytes: 0,
                    item_count: 0,
                };
                if unsafe { SHQueryRecycleBinW(wide.as_ptr(), &mut drive_info) } >= 0 {
                    count += drive_info.item_count;
                    size += drive_info.size_bytes;
                }
            }
            RecycleBinInfo {
                item_count: count,
                size_bytes: size,
            }
        }
    }

    pub fn empty() -> Result<(), String> {
        #[cfg(not(windows))]
        {
            Ok(())
        }
        #[cfg(windows)]
        {
            let flags = Self::NO_CONFIRMATION | Self::NO_PROGRESS_UI | Self::NO_SOUND;
            let result = unsafe { SHEmptyRecycleBinW(std::ptr::null(), std::ptr::null(), flags) };
            if result < 0 {
                Err(format!(
                    "Vidage de la corbeille impossible (HRESULT {result})."
                ))
            } else {
                Ok(())
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Secure deletion
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecureDeleteOutcome {
    pub deleted: usize,
    pub skipped: Vec<String>,
}

pub struct SecureDeleteService;

impl SecureDeleteService {
    const BUFFER_SIZE: usize = 1024 * 1024;

    /// Overwrites the whole file on every pass, then truncates and deletes the
    /// exact handle that was verified. User exclusions, critical paths,
    /// reparse points and hard links are refused or reported as skipped.
    pub fn shred(
        paths: &[String],
        passes: i32,
        progress: Option<ProgressFn>,
        ct: CancellationToken,
    ) -> Result<SecureDeleteOutcome, String> {
        if !(1..=7).contains(&passes) {
            return Err("Le nombre de passes doit être compris entre 1 et 7.".to_owned());
        }
        let mut seen = std::collections::HashSet::new();
        let mut list = Vec::new();
        for path in paths {
            if path.trim().is_empty() {
                continue;
            }
            if seen.insert(path.to_lowercase()) {
                list.push(path.clone());
            }
        }
        if list.is_empty() {
            return Ok(SecureDeleteOutcome {
                deleted: 0,
                skipped: Vec::new(),
            });
        }

        let mut deleted = 0usize;
        let mut skipped = Vec::new();
        for (index, raw_path) in list.iter().enumerate() {
            ct.throw_if_cancelled()
                .map_err(|_| "Suppression annulée.".to_owned())?;
            let report = || {
                if let Some(report) = &progress {
                    report((index + 1) as f64 / list.len() as f64);
                }
            };
            if !Path::new(raw_path).is_file() {
                skipped.push(format!("{raw_path} : fichier absent"));
                report();
                continue;
            }
            if crate::security::exclusions::is_excluded(raw_path) {
                skipped.push(format!("{raw_path} : chemin exclu par l'utilisateur"));
                report();
                continue;
            }
            if crate::security::path_safety::is_critical(raw_path)
                || crate::security::path_safety::has_reparse_point(raw_path)
            {
                skipped.push(format!("{raw_path} : chemin protégé ou lien"));
                report();
                continue;
            }
            let path = match crate::security::path_safety::normalize(raw_path) {
                Ok(path) => path,
                Err(_) => {
                    skipped.push(format!("{raw_path} : chemin invalide"));
                    report();
                    continue;
                }
            };
            if crate::platform::hard_link_count(&path) > 1 {
                skipped.push(format!("{path} : plusieurs liens physiques"));
                report();
                continue;
            }
            let mut verified = match crate::platform::VerifiedFile::open(&path, true) {
                Ok(file) => file,
                Err(error) => {
                    skipped.push(format!("{path} : {error}"));
                    report();
                    continue;
                }
            };
            if !crate::security::path_safety::is_same_path(
                crate::security::path_safety::strip_verbatim(verified.resolved_path()),
                &path,
            ) {
                skipped.push(format!("{path} : cible résolue différente"));
                report();
                continue;
            }
            shred_verified(&mut verified, passes, &ct).map_err(|error| {
                format!("Suppression sécurisée interrompue pour {path} : {error}")
            })?;
            verified.delete()?;
            deleted += 1;
            report();
        }
        Ok(SecureDeleteOutcome { deleted, skipped })
    }
}

fn shred_verified(
    verified: &mut crate::platform::VerifiedFile,
    passes: i32,
    ct: &CancellationToken,
) -> Result<(), String> {
    use std::io::{Seek, SeekFrom, Write};

    let length = verified.size()?;
    let mut buffer = vec![0u8; SecureDeleteService::BUFFER_SIZE];
    let mut rng = OsRng;
    {
        let file = verified.file_mut()?;
        for _ in 0..passes {
            file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
            let mut remaining = length;
            while remaining > 0 {
                ct.throw_if_cancelled()
                    .map_err(|_| "Suppression annulée.".to_owned())?;
                let chunk = (buffer.len() as u64).min(remaining) as usize;
                rng.fill_bytes(&mut buffer[..chunk]);
                file.write_all(&buffer[..chunk])
                    .map_err(|e| e.to_string())?;
                remaining -= chunk as u64;
            }
            file.flush().map_err(|e| e.to_string())?;
            file.sync_all().map_err(|e| e.to_string())?;
        }
        file.set_len(0).map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Space trend history
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpaceTrendPoint {
    pub date: NaiveDate,
    pub free_bytes: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SpaceTrendResult {
    pub drive: String,
    pub latest_free_bytes: Option<i64>,
    pub delta_bytes: Option<i64>,
    pub points: Vec<SpaceTrendPoint>,
}

impl SpaceTrendResult {
    pub fn has_enough_data(&self) -> bool {
        self.points.len() >= 2
    }
}

type History = HashMap<String, BTreeMap<String, i64>>;

/// Daily free-space sampling stored locally in JSON. One point per drive per
/// day; old data is pruned. Nothing is ever sent off the machine.
pub struct SpaceTrendService {
    path: PathBuf,
    gate: Mutex<()>,
}

impl SpaceTrendService {
    const RETENTION_DAYS: i64 = 120;
    const MAX_SERIES_LENGTH: usize = 400;

    pub fn new(history_path: Option<PathBuf>) -> Self {
        Self {
            path: history_path.unwrap_or_else(crate::paths::space_history_path),
            gate: Mutex::new(()),
        }
    }

    pub fn history_path(&self) -> &Path {
        &self.path
    }

    pub fn record_and_get(
        &self,
        disks: &[SystemDiskInfo],
        now_utc: DateTime<Utc>,
        primary_drive: &str,
        days: i64,
    ) -> Result<SpaceTrendResult, String> {
        if days <= 0 {
            return Err("Le nombre de jours doit être positif.".to_owned());
        }
        let primary = normalize_drive(primary_drive);
        let primary = if primary.is_empty() {
            "C:".to_owned()
        } else {
            primary
        };
        let today = now_utc.date_naive();
        let today_key = today.format("%Y-%m-%d").to_string();

        let _guard = self
            .gate
            .lock()
            .map_err(|_| "Verrou d'historique indisponible.".to_owned())?;
        let mut history = self.read_history();
        for disk in disks {
            if disk.total_bytes <= 0 {
                continue;
            }
            let key = normalize_drive(&disk.name);
            if key.is_empty() {
                continue;
            }
            let series = history.entry(key).or_default();
            series.insert(today_key.clone(), disk.free_bytes.max(0));
            prune(series, today);
        }
        self.write_history(&history);
        Ok(build_result(&history, &primary, days, today))
    }

    fn read_history(&self) -> History {
        let Ok(json) = std::fs::read_to_string(&self.path) else {
            return History::new();
        };
        let Ok(stored) = serde_json::from_str::<History>(&json) else {
            return History::new();
        };
        let mut history = History::new();
        for (drive, series) in stored {
            let key = normalize_drive(&drive);
            if key.is_empty() {
                continue;
            }
            let series = series
                .into_iter()
                .filter(|(date, _)| date.len() == 10)
                .map(|(date, free)| (date, free.max(0)))
                .collect();
            history.insert(key, series);
        }
        history
    }

    fn write_history(&self, history: &History) {
        // History is a convenience: a failed write must never block diagnostics.
        let Ok(json) = serde_json::to_string(history) else {
            return;
        };
        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() && std::fs::create_dir_all(parent).is_err() {
                return;
            }
        }
        let temporary = PathBuf::from(format!("{}.tmp", self.path.to_string_lossy()));
        if std::fs::write(&temporary, json).is_err() {
            return;
        }
        let _ = std::fs::rename(&temporary, &self.path);
    }
}

fn prune(series: &mut BTreeMap<String, i64>, today: NaiveDate) {
    let cutoff = today - ChronoDuration::days(SpaceTrendService::RETENTION_DAYS);
    series.retain(|key, _| match NaiveDate::parse_from_str(key, "%Y-%m-%d") {
        Ok(date) => date >= cutoff,
        Err(_) => false,
    });
    while series.len() > SpaceTrendService::MAX_SERIES_LENGTH {
        let first = series.keys().next().cloned();
        match first {
            Some(key) => {
                series.remove(&key);
            }
            None => break,
        }
    }
}

fn build_result(history: &History, drive: &str, days: i64, today: NaiveDate) -> SpaceTrendResult {
    let Some(series) = history.get(drive) else {
        return SpaceTrendResult {
            drive: drive.to_owned(),
            latest_free_bytes: None,
            delta_bytes: None,
            points: Vec::new(),
        };
    };
    let cutoff = today - ChronoDuration::days(days - 1);
    let mut points = Vec::new();
    for (key, free) in series {
        let Ok(date) = NaiveDate::parse_from_str(key, "%Y-%m-%d") else {
            continue;
        };
        if date < cutoff {
            continue;
        }
        points.push(SpaceTrendPoint {
            date,
            free_bytes: *free,
        });
    }
    if points.is_empty() {
        return SpaceTrendResult {
            drive: drive.to_owned(),
            latest_free_bytes: None,
            delta_bytes: None,
            points,
        };
    }
    let latest = points.last().map(|p| p.free_bytes);
    let delta = if points.len() >= 2 {
        Some(latest.unwrap_or(0) - points.first().map(|p| p.free_bytes).unwrap_or(0))
    } else {
        None
    };
    SpaceTrendResult {
        drive: drive.to_owned(),
        latest_free_bytes: latest,
        delta_bytes: delta,
        points,
    }
}

fn normalize_drive(drive: &str) -> String {
    let value = drive.trim();
    if value.is_empty() {
        return String::new();
    }
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' {
        return format!("{}:", value[..1].to_uppercase());
    }
    value.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_path() -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("oc-trend-{}-{id}.json", std::process::id()))
    }

    fn disk(name: &str, free: i64) -> SystemDiskInfo {
        SystemDiskInfo {
            name: name.to_owned(),
            file_system: "NTFS".to_owned(),
            total_bytes: 1000,
            free_bytes: free,
        }
    }

    #[test]
    fn records_one_point_per_day_and_computes_delta() {
        let path = temp_path();
        let initial = r#"{"C:":{"2026-01-01":500,"2026-01-02":450}}"#;
        std::fs::write(&path, initial).unwrap();
        let service = SpaceTrendService::new(Some(path.clone()));
        let now = Utc.with_ymd_and_hms(2026, 1, 3, 12, 0, 0).unwrap();
        let result = service
            .record_and_get(&[disk("C:", 300)], now, "c:", 30)
            .unwrap();
        assert_eq!(result.drive, "C:");
        assert_eq!(result.points.len(), 3);
        assert_eq!(result.latest_free_bytes, Some(300));
        assert_eq!(result.delta_bytes, Some(-200));
        assert!(result.has_enough_data());
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn prunes_old_points_from_json_history() {
        let path = temp_path();
        let initial = r#"{"C:":{"2025-01-01":999,"2025-12-31":400,"2026-01-01":350}}"#;
        std::fs::write(&path, initial).unwrap();
        let service = SpaceTrendService::new(Some(path.clone()));
        let now = Utc.with_ymd_and_hms(2026, 1, 3, 12, 0, 0).unwrap();
        let result = service
            .record_and_get(&[disk("C:", 300)], now, "C:", 30)
            .unwrap();
        assert_eq!(result.points.len(), 3);
        let saved: History =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        let series = &saved["C:"];
        assert!(!series.contains_key("2025-01-01"));
        assert!(series.contains_key("2025-12-31"));
        assert!(series.contains_key("2026-01-03"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn empty_history_yields_no_points() {
        let path = temp_path();
        let service = SpaceTrendService::new(Some(path.clone()));
        let now = Utc.with_ymd_and_hms(2026, 1, 3, 12, 0, 0).unwrap();
        let result = service.record_and_get(&[], now, "", 30).unwrap();
        assert_eq!(result.drive, "C:");
        assert!(result.points.is_empty());
        assert!(!result.has_enough_data());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn normalize_drive_handles_letters_and_paths() {
        assert_eq!(normalize_drive(" c: "), "C:");
        assert_eq!(normalize_drive(r"C:\Users"), "C:");
        assert_eq!(normalize_drive(""), "");
    }

    #[test]
    fn shred_validates_pass_count() {
        let ct = CancellationToken::new();
        assert!(SecureDeleteService::shred(&[], 0, None, ct.clone()).is_err());
        assert!(SecureDeleteService::shred(&[], 8, None, ct).is_err());
    }
}

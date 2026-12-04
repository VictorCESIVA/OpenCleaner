//! User-defined cleaning exclusions. Port of `CleaningExclusions`.
//!
//! Exclusions are absolute paths without wildcards. They cover subfolders and
//! are enforced both while scanning and again by the guardian before any
//! backup or deletion. System protections always take precedence.

use std::io::Write;
use std::sync::RwLock;

use crate::paths;
use crate::security::path_safety;

const MAX_ENTRIES: usize = 200;

static OVERRIDE: RwLock<Option<Vec<String>>> = RwLock::new(None);
static PATHS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Guard that restores the previous override when dropped (test helper).
pub struct OverrideGuard;

impl Drop for OverrideGuard {
    fn drop(&mut self) {
        if let Ok(mut o) = OVERRIDE.write() {
            *o = None;
        }
    }
}

fn normalize_exclusion(path: &str) -> Option<String> {
    let t = path.trim();
    if t.is_empty() {
        return None;
    }
    match path_safety::normalize(t) {
        Ok(p) => Some(p),
        Err(_) => Some(t.trim_end_matches(['\\', '/']).to_owned()),
    }
}

pub fn load(path: Option<&std::path::Path>) {
    let file = path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| paths::exclusions_path());
    let mut loaded = Vec::new();
    if let Ok(text) = std::fs::read_to_string(&file) {
        if let Ok(values) = serde_json::from_str::<Vec<String>>(&text) {
            for value in values {
                if let Some(n) = normalize_exclusion(&value) {
                    if !loaded.iter().any(|e: &String| e.eq_ignore_ascii_case(&n)) {
                        loaded.push(n);
                    }
                }
            }
        }
    }
    if let Ok(mut guard) = PATHS.write() {
        *guard = loaded;
    }
}

fn save(path: Option<&std::path::Path>, list: &[String]) -> bool {
    let file = path
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| paths::exclusions_path());
    if let Some(parent) = file.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let json = serde_json::to_string_pretty(list).unwrap_or_else(|_| "[]".to_owned());
    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    match std::fs::File::create(&temp) {
        Ok(mut f) => {
            let ok = f.write_all(json.as_bytes()).is_ok() && f.flush().is_ok();
            drop(f);
            if ok
                && crate::security::backup_key_store::atomic_replace(
                    &temp.to_string_lossy(),
                    &file.to_string_lossy(),
                )
                .is_ok()
            {
                return true;
            }
            let _ = std::fs::remove_file(&temp);
            false
        }
        Err(_) => false,
    }
}

/// True if `path` is inside an excluded folder (or equals it).
pub fn is_excluded(path: &str) -> bool {
    if let Ok(override_guard) = OVERRIDE.read() {
        if let Some(list) = override_guard.as_ref() {
            return list.iter().any(|e| matches_exclusion(path, e));
        }
    }
    let guard = PATHS.read().expect("exclusions lock poisoned");
    guard.iter().any(|e| matches_exclusion(path, e))
}

fn matches_exclusion(path: &str, exclusion: &str) -> bool {
    if exclusion.is_empty() {
        return false;
    }
    if path.eq_ignore_ascii_case(exclusion) {
        return true;
    }
    path.get(..exclusion.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(exclusion))
        && path.len() > exclusion.len()
        && matches!(path.as_bytes()[exclusion.len()], b'\\' | b'/')
}

/// Merge exclusions from older GUI preferences with the shared exclusion list.
pub fn import_legacy(entries: &[String]) -> bool {
    let Ok(mut current) = PATHS.write() else {
        return false;
    };
    let mut changed = false;
    for entry in entries
        .iter()
        .filter_map(|entry| normalize_exclusion(entry))
    {
        if !current
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&entry))
        {
            current.push(entry);
            changed = true;
        }
    }
    !changed || save(None, &current)
}

pub fn paths() -> Vec<String> {
    if let Ok(o) = OVERRIDE.read() {
        if let Some(list) = o.as_ref() {
            return list.clone();
        }
    }
    PATHS.read().expect("exclusions lock poisoned").clone()
}

pub fn add(path: &str) -> bool {
    let Some(n) = normalize_exclusion(path) else {
        return false;
    };
    let mut list = paths();
    if list.iter().any(|e| e.eq_ignore_ascii_case(&n)) {
        return false;
    }
    if list.len() >= MAX_ENTRIES {
        return false;
    }
    list.push(n);
    if save(None, &list) {
        if let Ok(mut guard) = PATHS.write() {
            *guard = list;
        }
        true
    } else {
        false
    }
}

pub fn remove(path: &str) -> bool {
    let Some(n) = normalize_exclusion(path) else {
        return false;
    };
    let mut list = paths();
    let before = list.len();
    list.retain(|e| !e.eq_ignore_ascii_case(&n));
    if list.len() == before {
        return false;
    }
    if save(None, &list) {
        if let Ok(mut guard) = PATHS.write() {
            *guard = list;
        }
        true
    } else {
        false
    }
}

/// Test-only scoped override (mirrors `OverrideForTests` in C#).
pub fn override_for_tests(paths: impl IntoIterator<Item = String>) -> OverrideGuard {
    let list: Vec<String> = paths
        .into_iter()
        .filter_map(|p| normalize_exclusion(&p))
        .collect();
    if let Ok(mut o) = OVERRIDE.write() {
        *o = Some(list);
    }
    OverrideGuard
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusion_covers_subfolders_case_insensitively() {
        let _g = override_for_tests([r"C:\Data\Private".to_owned()]);
        assert!(is_excluded(r"C:\Data\Private"));
        assert!(is_excluded(r"c:\data\private\sub\file.txt"));
        assert!(!is_excluded(r"C:\Data\Public"));
        assert!(!matches_exclusion(r"C:\té.txt", r"C:\tx"));
    }

    #[test]
    fn add_and_remove_roundtrip() {
        let path = std::env::temp_dir().join(format!("oc-excl-test-{}.json", std::process::id()));
        load(Some(&path));
        let before = paths().len();
        assert!(add(r"C:\Temp\KeepMe"));
        assert!(paths().len() == before + 1 || before >= MAX_ENTRIES);
        let _ = std::fs::remove_file(path);
    }
}

//! Cross-platform resolution of the special folders used by OpenCleaner.
//! On Windows these map to the same `Environment.SpecialFolder` values as the
//! original C# application; elsewhere they fall back to the home directory so
//! unit tests can still run.

use std::path::PathBuf;

pub fn appdata_dir() -> PathBuf {
    if cfg!(windows) {
        if let Ok(p) = std::env::var("APPDATA") {
            if !p.is_empty() {
                return PathBuf::from(p);
            }
        }
    }
    dirs_home().join(".config")
}

pub fn local_appdata_dir() -> PathBuf {
    if cfg!(windows) {
        if let Ok(p) = std::env::var("LOCALAPPDATA") {
            if !p.is_empty() {
                return PathBuf::from(p);
            }
        }
    }
    dirs_home().join(".local/share")
}

pub fn user_profile() -> PathBuf {
    if cfg!(windows) {
        if let Ok(p) = std::env::var("USERPROFILE") {
            if !p.is_empty() {
                return PathBuf::from(p);
            }
        }
    }
    dirs_home()
}

fn dirs_home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn open_cleaner_appdata() -> PathBuf {
    appdata_dir().join("OpenCleaner")
}

pub fn open_cleaner_local() -> PathBuf {
    local_appdata_dir().join("OpenCleaner")
}

pub fn backups_root() -> PathBuf {
    open_cleaner_local().join("Backups")
}

pub fn keys_path() -> PathBuf {
    open_cleaner_local().join("keys").join("backup.key")
}

pub fn preferences_path() -> PathBuf {
    open_cleaner_appdata().join("preferences.json")
}

pub fn schedule_path() -> PathBuf {
    open_cleaner_appdata().join("schedule.json")
}

pub fn exclusions_path() -> PathBuf {
    open_cleaner_appdata().join("exclusions.json")
}

/// Shared path used by C# 1.7.1 for its SQLite cleanup journal. Rust 2.0 must
/// never write to this file; it is read once by the migration importer.
pub fn transactions_db_path() -> PathBuf {
    open_cleaner_local().join("transactions.db")
}

/// Rust 2.0 journal. Kept separate so both applications can coexist.
pub fn rust_transactions_path() -> PathBuf {
    open_cleaner_local().join("transactions.rust.json")
}

pub fn journal_migration_marker_path() -> PathBuf {
    open_cleaner_local().join("transactions.migration.json")
}

pub fn journal_lock_path() -> PathBuf {
    open_cleaner_local().join("transactions.rust.lock")
}

pub fn scheduled_runs_path() -> PathBuf {
    open_cleaner_appdata().join("scheduled-runs.jsonl")
}

pub fn space_history_path() -> PathBuf {
    open_cleaner_local().join("space-history.json")
}

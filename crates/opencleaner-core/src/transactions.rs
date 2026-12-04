//! Cleanup transactions and the ambient transaction scope.
//!
//! The C# 1.7.1 implementation persists its journal in SQLite at the shared
//! `transactions.db` path. Rust 2.0 keeps its own JSON journal at
//! `transactions.rust.json`; `legacy_journal` imports unfinished C# rows
//! without editing the database. Writes are durable (flush + atomic rename)
//! and journal errors abort the deletion instead of silently losing recovery
//! data.

use chrono::{DateTime, Utc};
use opencleaner_contracts::{BackupManager, OperationResult};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::legacy_journal::{self, JournalReport, JournalStatus};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TransactionState {
    Pending,
    Committed,
    RolledBack,
    Failed,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Transaction {
    pub id: String,
    pub state: TransactionState,
    pub created_at: DateTime<Utc>,
    pub create_backup: bool,
    pub operations: Vec<OperationResult>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RecoveryReport {
    pub transaction_id: String,
    pub rolled_back: bool,
    pub restored: Vec<String>,
    pub failures: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct WalEntry {
    tx_id: String,
    op: OperationResult,
}

fn wal_path_for(path: &Path) -> PathBuf {
    path.with_extension("wal")
}
/// Persisted transaction store.
pub struct TransactionManager {
    path: PathBuf,
    transactions: Mutex<HashMap<String, Transaction>>,
    report: JournalReport,
    writable: bool,
    last_error: Mutex<Option<String>>,
    _lock: crate::platform::JournalLock,
}

impl TransactionManager {
    /// `Some(path)` is an explicit journal for tests/embedders and performs no
    /// discovery. `None` resolves the Rust journal and imports a legacy C#
    /// journal when appropriate.
    pub fn new(path: Option<PathBuf>) -> Self {
        let (path, report) = match path {
            Some(path) => {
                let report = JournalReport {
                    rust_journal: path.to_string_lossy().into_owned(),
                    legacy_path: String::new(),
                    source: legacy_journal::JournalSource::RustJson,
                    status: JournalStatus::Absent,
                    imported_transactions: 0,
                    marker_written: false,
                };
                (path, report)
            }
            None => {
                let report = legacy_journal::prepare_rust_journal();
                (PathBuf::from(&report.rust_journal), report)
            }
        };
        let writable = report.status.is_writable();
        let (transactions, load_error) = match load(&path) {
            Ok(map) => (map, None),
            Err(error) => (HashMap::new(), Some(error)),
        };
        let mut report = report;
        if let Some(error) = &load_error {
            if matches!(report.status, JournalStatus::Absent | JournalStatus::Valid) {
                report.status = JournalStatus::Corrupt(error.clone());
            }
        }
        let writable = writable && load_error.is_none();
        let lock_path = if path == crate::paths::rust_transactions_path() {
            crate::paths::journal_lock_path()
        } else {
            path.with_extension("lock")
        };
        let lock = crate::platform::JournalLock::acquire(&lock_path);
        let writable = writable && lock.is_locked();
        if !lock.is_locked() {
            report.status = JournalStatus::Locked;
        }
        Self {
            path,
            transactions: Mutex::new(transactions),
            report,
            writable,
            last_error: Mutex::new(load_error),
            _lock: lock,
        }
    }

    pub fn report(&self) -> &JournalReport {
        &self.report
    }

    pub fn status(&self) -> &JournalStatus {
        &self.report.status
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|guard| guard.clone())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn begin(&self, create_backup: bool) -> Result<String, String> {
        if !self.writable {
            return Err(self
                .report
                .status
                .message_fr()
                .replace("Journal", "Journal (écriture refusée)"));
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let tx = Transaction {
            id: id.clone(),
            state: TransactionState::Pending,
            created_at: Utc::now(),
            create_backup,
            operations: Vec::new(),
        };
        let mut map = self
            .transactions
            .lock()
            .map_err(|_| "journal lock poisoned".to_owned())?;
        map.insert(id.clone(), tx);
        self.persist(&map)?;
        Ok(id)
    }

    pub fn stage(&self, id: &str, result: OperationResult) -> Result<(), String> {
        let mut map = self
            .transactions
            .lock()
            .map_err(|_| "journal lock poisoned".to_owned())?;
        let tx = map
            .get_mut(id)
            .ok_or_else(|| "transaction not found".to_owned())?;
        if tx.state != TransactionState::Pending {
            return Err("transaction is no longer pending".to_owned());
        }
        // Paths are deliberately not persisted for privacy, matching the
        // original StageOperation() behaviour. BackupId is enough for rollback.
        let scrubbed = OperationResult {
            original_file: None,
            backup_path: None,
            ..result
        };
        self.append_wal(id, &scrubbed)?;
        tx.operations.push(scrubbed);
        Ok(())
    }

    pub fn state(&self, id: &str) -> Option<TransactionState> {
        self.transactions.lock().ok()?.get(id).map(|t| t.state)
    }

    pub fn history(&self, id: &str) -> Vec<OperationResult> {
        self.transactions
            .lock()
            .ok()
            .and_then(|m| m.get(id).map(|t| t.operations.clone()))
            .unwrap_or_default()
    }

    pub fn commit(&self, id: &str, partial: bool) -> Result<(), String> {
        let mut map = self
            .transactions
            .lock()
            .map_err(|_| "lock poisoned".to_owned())?;
        let tx = map
            .get_mut(id)
            .ok_or_else(|| "transaction not found".to_owned())?;
        if tx.state != TransactionState::Pending {
            return Err("transaction is no longer pending".to_owned());
        }
        if !partial && tx.operations.iter().any(|o| !o.success) {
            tx.state = TransactionState::Failed;
            self.persist(&map)?;
            return Err("one or more operations failed".to_owned());
        }
        tx.state = TransactionState::Committed;
        self.persist(&map)
    }

    /// Restores every successful operation that has a backup. Failed
    /// operations are skipped because they did not delete anything. A
    /// partially restored transaction is marked Failed and reported to the
    /// caller; it is never claimed as rolled back.
    pub fn rollback(
        &self,
        id: &str,
        backups: &dyn BackupManager,
    ) -> Result<RecoveryReport, String> {
        let tx = {
            let map = self
                .transactions
                .lock()
                .map_err(|_| "lock poisoned".to_owned())?;
            map.get(id)
                .cloned()
                .ok_or_else(|| "transaction not found".to_owned())?
        };
        if tx.state == TransactionState::RolledBack {
            return Ok(RecoveryReport {
                transaction_id: id.to_owned(),
                rolled_back: true,
                restored: Vec::new(),
                failures: Vec::new(),
            });
        }
        if !tx.create_backup {
            // Permanent deletions remain committed after cancellation/restart.
            let mut map = self
                .transactions
                .lock()
                .map_err(|_| "lock poisoned".to_owned())?;
            if let Some(tx) = map.get_mut(id) {
                tx.state = TransactionState::Committed;
            }
            self.persist(&map)?;
            return Ok(RecoveryReport {
                transaction_id: id.to_owned(),
                rolled_back: false,
                restored: Vec::new(),
                failures: Vec::new(),
            });
        }
        let ct = opencleaner_contracts::CancellationToken::new();
        let mut restored = Vec::new();
        let mut failures = Vec::new();
        for op in tx.operations.iter().rev().filter(|op| op.success) {
            match &op.backup_id {
                None => failures.push(op.message.clone()),
                Some(backup_id) => {
                    let outcome =
                        transactions_block_on(backups.restore_if_missing(backup_id, ct.clone()));
                    match outcome {
                        Ok(true) => restored.push(backup_id.clone()),
                        Ok(false) => failures.push(backup_id.clone()),
                        Err(error) => failures.push(format!("{backup_id}: {error}")),
                    }
                }
            }
        }
        if !failures.is_empty() {
            let mut map = self
                .transactions
                .lock()
                .map_err(|_| "lock poisoned".to_owned())?;
            if let Some(tx) = map.get_mut(id) {
                tx.state = TransactionState::Failed;
            }
            self.persist(&map)?;
            return Err(format!(
                "Rollback incomplete: {} operation(s) could not be restored: {}",
                failures.len(),
                failures.join(", ")
            ));
        }
        let mut map = self
            .transactions
            .lock()
            .map_err(|_| "lock poisoned".to_owned())?;
        if let Some(tx) = map.get_mut(id) {
            tx.state = TransactionState::RolledBack;
        }
        self.persist(&map)?;
        Ok(RecoveryReport {
            transaction_id: id.to_owned(),
            rolled_back: true,
            restored,
            failures,
        })
    }

    pub fn unfinished(&self) -> Vec<String> {
        self.transactions
            .lock()
            .ok()
            .map(|m| {
                m.values()
                    .filter(|t| {
                        matches!(
                            t.state,
                            TransactionState::Pending | TransactionState::Failed
                        )
                    })
                    .map(|t| t.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Aggregated committed cleanup history, used by the health screen and its
    /// privacy-safe export. No paths are returned.
    pub fn cleanup_history(&self) -> (i32, i32, i64, Option<DateTime<Utc>>) {
        let Ok(map) = self.transactions.lock() else {
            return (0, 0, 0, None);
        };
        let mut cleanups = 0i32;
        let mut files = 0i32;
        let mut bytes = 0i64;
        let mut last: Option<DateTime<Utc>> = None;
        for tx in map
            .values()
            .filter(|tx| tx.state == TransactionState::Committed)
        {
            cleanups += 1;
            files += tx
                .operations
                .iter()
                .filter_map(|operation| operation.items_processed)
                .fold(0i32, i32::saturating_add);
            bytes += tx
                .operations
                .iter()
                .filter_map(|operation| operation.bytes_recovered)
                .fold(0i64, i64::saturating_add);
            last = Some(last.map_or(tx.created_at, |current| current.max(tx.created_at)));
        }
        (cleanups, files, bytes, last)
    }

    /// (id, created_at, operation count) for the startup recovery prompt.
    pub fn unfinished_details(&self) -> Vec<(String, DateTime<Utc>, usize)> {
        self.transactions
            .lock()
            .ok()
            .map(|m| {
                let mut list: Vec<_> = m
                    .values()
                    .filter(|t| {
                        matches!(
                            t.state,
                            TransactionState::Pending | TransactionState::Failed
                        )
                    })
                    .map(|t| (t.id.clone(), t.created_at, t.operations.len()))
                    .collect();
                list.sort_by(|a, b| a.1.cmp(&b.1));
                list
            })
            .unwrap_or_default()
    }

    pub fn purge_old(&self, max_age_seconds: i64) -> Result<usize, String> {
        if max_age_seconds <= 0 {
            return Err("maxAge must be positive".to_owned());
        }
        let cutoff = Utc::now() - chrono::Duration::seconds(max_age_seconds);
        let mut removed = 0;
        let mut map = self
            .transactions
            .lock()
            .map_err(|_| "lock poisoned".to_owned())?;
        map.retain(|_, t| {
            let keep = t.created_at >= cutoff
                || matches!(
                    t.state,
                    TransactionState::Pending | TransactionState::Failed
                );
            if !keep {
                removed += 1;
            }
            keep
        });
        self.persist(&map)?;
        Ok(removed)
    }

    fn persist(&self, map: &HashMap<String, Transaction>) -> Result<(), String> {
        let mut list: Vec<Transaction> = map.values().cloned().collect();
        list.sort_by(|a, b| a.created_at.cmp(&b.created_at));
        let result = legacy_journal::write_rust_journal(&self.path, &list);
        match &result {
            Ok(()) => {
                let _ = fs::remove_file(wal_path_for(&self.path));
            }
            Err(error) => {
                if let Ok(mut last) = self.last_error.lock() {
                    *last = Some(error.clone());
                }
            }
        }
        result
    }

    fn append_wal(&self, tx_id: &str, op: &OperationResult) -> Result<(), String> {
        let wal = wal_path_for(&self.path);
        if let Some(parent) = wal.parent() {
            if let Err(error) = fs::create_dir_all(parent) {
                let msg = error.to_string();
                if let Ok(mut last) = self.last_error.lock() {
                    *last = Some(msg.clone());
                }
                return Err(msg);
            }
        }
        let line = serde_json::to_string(&WalEntry {
            tx_id: tx_id.to_owned(),
            op: op.clone(),
        })
        .map_err(|e| e.to_string())?;
        let write_result = (|| -> Result<(), String> {
            let mut file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&wal)
                .map_err(|e| e.to_string())?;
            file.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
            file.write_all(b"\n").map_err(|e| e.to_string())?;
            file.flush().map_err(|e| e.to_string())?;
            Ok(())
        })();
        if let Err(error) = &write_result {
            if let Ok(mut last) = self.last_error.lock() {
                *last = Some(error.clone());
            }
        }
        write_result
    }
}

fn load(path: &Path) -> Result<HashMap<String, Transaction>, String> {
    let mut map = HashMap::new();
    match fs::read_to_string(path) {
        Ok(text) => {
            let list: Vec<Transaction> =
                serde_json::from_str(&text).map_err(|e| format!("invalid journal JSON: {e}"))?;
            for tx in list {
                map.insert(tx.id.clone(), tx);
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.to_string()),
    }

    let wal = wal_path_for(path);
    if wal.is_file() {
        let text = fs::read_to_string(&wal).map_err(|e| format!("invalid journal WAL: {e}"))?;
        let lines: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();
        for (idx, line) in lines.iter().enumerate() {
            match serde_json::from_str::<WalEntry>(line) {
                Ok(entry) => {
                    if let Some(tx) = map.get_mut(&entry.tx_id) {
                        if tx.state == TransactionState::Pending {
                            tx.operations.push(entry.op);
                        }
                    }
                }
                Err(_) if idx + 1 == lines.len() => {
                    // Crash mid-line at the end of the WAL: ignore trailing incomplete line.
                }
                Err(error) => {
                    return Err(format!("invalid journal WAL entry: {error}"));
                }
            }
        }
    }
    Ok(map)
}

static MANAGER: OnceLock<Arc<TransactionManager>> = OnceLock::new();

pub fn init_manager(manager: Arc<TransactionManager>) {
    let _ = MANAGER.set(manager);
}

pub fn manager() -> Option<&'static Arc<TransactionManager>> {
    MANAGER.get()
}

thread_local! {
    static AMBIENT: RefCell<Option<Ambient>> = const { RefCell::new(None) };
}

#[derive(Clone)]
struct Ambient {
    id: String,
    create_backup: bool,
}

/// Ambient scope matching C# `CleanupTransactionScope`.
pub struct CleanupTransactionScope {
    id: String,
    completed: bool,
}

impl CleanupTransactionScope {
    pub fn begin(create_backup: bool) -> Result<Self, String> {
        if AMBIENT.with(|a| a.borrow().is_some()) {
            return Err("Nested cleanup transaction scopes are not allowed".to_owned());
        }
        let mgr = manager().ok_or_else(|| "transaction manager not initialized".to_owned())?;
        let id = mgr.begin(create_backup)?;
        AMBIENT.with(|a| {
            *a.borrow_mut() = Some(Ambient {
                id: id.clone(),
                create_backup,
            })
        });
        Ok(Self {
            id,
            completed: false,
        })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn commit(mut self) -> Result<(), String> {
        let mgr = manager().ok_or_else(|| "transaction manager not initialized".to_owned())?;
        mgr.commit(&self.id, true)?;
        self.completed = true;
        AMBIENT.with(|a| *a.borrow_mut() = None);
        Ok(())
    }

    pub fn rollback(mut self, backups: &dyn BackupManager) -> Result<RecoveryReport, String> {
        let mgr = manager().ok_or_else(|| "transaction manager not initialized".to_owned())?;
        let report = mgr.rollback(&self.id, backups)?;
        self.completed = true;
        AMBIENT.with(|a| *a.borrow_mut() = None);
        Ok(report)
    }
}

impl Drop for CleanupTransactionScope {
    fn drop(&mut self) {
        if !self.completed {
            AMBIENT.with(|a| *a.borrow_mut() = None);
        }
    }
}

pub fn current_transaction_id() -> Option<String> {
    AMBIENT.with(|a| a.borrow().as_ref().map(|x| x.id.clone()))
}

pub fn create_backup_enabled() -> bool {
    AMBIENT.with(|a| a.borrow().as_ref().map(|x| x.create_backup).unwrap_or(true))
}

pub fn stage(result: OperationResult) -> Result<(), String> {
    if let (Some(mgr), Some(id)) = (manager(), current_transaction_id()) {
        mgr.stage(&id, result)?;
    }
    Ok(())
}

/// Small executor for futures with no real awaits (used by rollback).
pub fn futures_block_on<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
    fn noop(_: *const ()) {}
    fn clone(p: *const ()) -> RawWaker {
        RawWaker::new(p, &VTABLE)
    }
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut cx = Context::from_waker(&waker);
    let mut f = Box::pin(f);
    loop {
        match f.as_mut().poll(&mut cx) {
            Poll::Ready(v) => return v,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

/// Alias used by the journal rollback path and callers outside this module.
pub fn transactions_block_on<F: std::future::Future>(f: F) -> F::Output {
    futures_block_on(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transaction_state_machine() {
        let path =
            std::env::temp_dir().join(format!("oc-tx-{}.json", uuid::Uuid::new_v4().simple()));
        let mgr = TransactionManager::new(Some(path.clone()));
        let id = mgr.begin(true).unwrap();
        assert_eq!(mgr.state(&id), Some(TransactionState::Pending));
        mgr.stage(&id, OperationResult::success("ok", uuid::Uuid::new_v4()))
            .unwrap();
        mgr.commit(&id, false).unwrap();
        assert_eq!(mgr.state(&id), Some(TransactionState::Committed));
        assert_eq!(mgr.history(&id).len(), 1);
        fs::remove_file(&path).ok();
        fs::remove_file(path.with_extension("lock")).ok();
        fs::remove_file(path.with_extension("json")).ok();
    }

    #[test]
    fn journal_write_failure_is_reported_to_the_caller() {
        let dir = std::env::temp_dir().join(format!("oc-tx-dir-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        // A directory at the journal path makes the atomic write fail.
        let path = dir.join("journal.json");
        fs::create_dir_all(&path).unwrap();
        let mgr = TransactionManager::new(Some(path.clone()));
        assert!(mgr.begin(true).is_err());
        assert!(mgr.last_error().is_some());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn failed_commit_can_be_rolled_back_without_claiming_success() {
        let path =
            std::env::temp_dir().join(format!("oc-tx-{}.json", uuid::Uuid::new_v4().simple()));
        let mgr = TransactionManager::new(Some(path.clone()));
        let id = mgr.begin(true).unwrap();
        mgr.stage(&id, OperationResult::failure("nope", uuid::Uuid::new_v4()))
            .unwrap();
        assert!(mgr.commit(&id, false).is_err());
        assert_eq!(mgr.state(&id), Some(TransactionState::Failed));
        fs::remove_file(&path).ok();
        fs::remove_file(wal_path_for(&path)).ok();
        fs::remove_file(path.with_extension("lock")).ok();
        fs::remove_file(path.with_extension("json")).ok();
    }

    #[test]
    fn wal_replay_recovers_staged_operations_after_crash() {
        let path =
            std::env::temp_dir().join(format!("oc-wal-{}.json", uuid::Uuid::new_v4().simple()));
        let tx_id = {
            let mgr = TransactionManager::new(Some(path.clone()));
            let id = mgr.begin(true).unwrap();
            for i in 0..3 {
                mgr.stage(
                    &id,
                    OperationResult::success(format!("op-{i}"), uuid::Uuid::new_v4()),
                )
                .unwrap();
            }
            assert!(wal_path_for(&path).is_file());
            id
        };

        let reopened = TransactionManager::new(Some(path.clone()));
        assert_eq!(reopened.state(&tx_id), Some(TransactionState::Pending));
        assert_eq!(reopened.history(&tx_id).len(), 3);
        reopened.commit(&tx_id, false).unwrap();
        assert_eq!(reopened.state(&tx_id), Some(TransactionState::Committed));
        assert!(!wal_path_for(&path).exists());

        fs::remove_file(&path).ok();
        fs::remove_file(wal_path_for(&path)).ok();
        fs::remove_file(path.with_extension("lock")).ok();
    }

    #[test]
    fn staging_many_operations_is_fast() {
        let path = std::env::temp_dir().join(format!(
            "oc-wal-perf-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        let mgr = TransactionManager::new(Some(path.clone()));
        let id = mgr.begin(true).unwrap();
        let start = std::time::Instant::now();
        for i in 0..500 {
            mgr.stage(
                &id,
                OperationResult::success(format!("item-{i}"), uuid::Uuid::new_v4()),
            )
            .unwrap();
        }
        mgr.commit(&id, false).unwrap();
        assert!(
            start.elapsed() < std::time::Duration::from_secs(2),
            "staging 500 ops took {:?}",
            start.elapsed()
        );
        assert_eq!(mgr.history(&id).len(), 500);
        fs::remove_file(&path).ok();
        fs::remove_file(wal_path_for(&path)).ok();
        fs::remove_file(path.with_extension("lock")).ok();
    }
}

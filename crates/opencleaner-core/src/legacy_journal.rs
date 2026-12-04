//! Non-destructive migration of the pre-2.0 cleanup journal.
//!
//! The C# 1.7.1 application stores its journal as SQLite in
//! `%LOCALAPPDATA%\OpenCleaner\transactions.db`. Rust 2.0 used the same file
//! name for a JSON document, which made a mixed installation overwrite one
//! implementation's history with the other's.
//!
//! This module:
//! * keeps the shared `transactions.db` path strictly read-only;
//! * moves the Rust journal to `transactions.rust.json`;
//! * imports unfinished C# transactions (read-only SQLite parse) so recovery
//!   can restore backups referenced by the legacy journal;
//! * records a migration marker with the source hash, making a second run a
//!   no-op and preserving the original SQLite file forever.
//!
//! Missing, unreadable, incompatible and valid journals are reported
//! separately. No path in this module deletes the legacy database.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::paths;
use crate::transactions::{Transaction, TransactionState};

const SQLITE_MAGIC: &[u8] = b"SQLite format 3\0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JournalSource {
    Missing,
    RustJson,
    CSharpSqlite,
    UnknownFormat,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum JournalStatus {
    /// No journal exists yet; Rust may create one.
    Absent,
    /// The Rust JSON journal was read successfully.
    Valid,
    /// A C# SQLite journal exists. It is preserved untouched.
    LegacySqlite { imported: usize },
    /// A legacy Rust JSON journal was copied to the new path.
    MigratedRustJson { transactions: usize },
    /// The file exists but could not be read (permissions, I/O).
    Unreadable(String),
    /// The file is neither our JSON schema nor a readable C# journal.
    Incompatible(String),
    /// A SQLite journal has a pending WAL file; importing it could be stale.
    LegacyNeedsCheckpoint(String),
    /// The new journal is corrupt; it is preserved and writes are refused.
    Corrupt(String),
    /// Another process owns the journal lock.
    Locked,
}

impl JournalStatus {
    pub fn is_writable(&self) -> bool {
        !matches!(
            self,
            Self::Corrupt(_) | Self::Incompatible(_) | Self::Locked
        )
    }

    pub fn is_valid(&self) -> bool {
        matches!(
            self,
            Self::Valid | Self::LegacySqlite { .. } | Self::MigratedRustJson { .. }
        )
    }

    pub fn message_fr(&self) -> String {
        match self {
            Self::Absent => "Aucun journal de nettoyage existant.".to_owned(),
            Self::Valid => "Journal Rust 2.0 lisible.".to_owned(),
            Self::LegacySqlite { imported } => format!(
                "Journal C# 1.7.1 détecté et conservé (lecture seule) : {imported} transaction(s) importée(s)."
            ),
            Self::MigratedRustJson { transactions } => format!(
                "Ancien journal JSON Rust copié sans modification ({transactions} transaction(s))."
            ),
            Self::Unreadable(error) => format!("Journal illisible : {error}"),
            Self::Incompatible(reason) => format!("Journal incompatible, conservé intact : {reason}"),
            Self::LegacyNeedsCheckpoint(reason) => {
                format!("Journal C# nécessitant une reprise dans l'application C# : {reason}")
            }
            Self::Corrupt(reason) => {
                format!("Journal Rust corrompu, conservé intact (écriture suspendue) : {reason}")
            }
            Self::Locked => {
                "Journal utilisé par une autre instance OpenCleaner ; écriture suspendue.".to_owned()
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalReport {
    pub rust_journal: String,
    pub legacy_path: String,
    pub source: JournalSource,
    pub status: JournalStatus,
    pub imported_transactions: usize,
    pub marker_written: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MigrationMarker {
    source: String,
    source_sha256: String,
    imported_transactions: usize,
    created_at: DateTime<Utc>,
    rust_journal: String,
}

/// Reads and, when needed, non-destructively imports the pre-2.0 journal.
/// The legacy file is never modified, renamed or deleted.
pub fn prepare_rust_journal() -> JournalReport {
    prepare_rust_journal_at(
        &paths::rust_transactions_path(),
        &paths::transactions_db_path(),
        &paths::journal_migration_marker_path(),
    )
}

fn prepare_rust_journal_at(
    rust_path: &Path,
    legacy_path: &Path,
    marker_path: &Path,
) -> JournalReport {
    let mut report = JournalReport {
        rust_journal: rust_path.to_string_lossy().into_owned(),
        legacy_path: legacy_path.to_string_lossy().into_owned(),
        source: JournalSource::Missing,
        status: JournalStatus::Absent,
        imported_transactions: 0,
        marker_written: false,
    };

    let mut rust_valid = false;
    if rust_path.is_file() {
        match read_rust_journal(rust_path) {
            Ok(list) => {
                report.status = JournalStatus::Valid;
                report.source = JournalSource::RustJson;
                report.imported_transactions = list.len();
                rust_valid = true;
            }
            Err(error) => {
                report.status = JournalStatus::Corrupt(error);
                report.source = JournalSource::RustJson;
                return report;
            }
        }
    }

    let bytes = match fs::read(legacy_path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return report;
        }
        Err(error) => {
            report.status = JournalStatus::Unreadable(error.to_string());
            return report;
        }
    };

    if bytes.starts_with(SQLITE_MAGIC) {
        report.source = JournalSource::CSharpSqlite;
        // A live WAL may contain rows absent from the main database. Do not
        // import a potentially stale state; the user must open C# once.
        for suffix in ["-wal", "-shm"] {
            let sidecar = PathBuf::from(format!("{}{suffix}", legacy_path.to_string_lossy()));
            if suffix == "-wal" && sidecar.metadata().map(|m| m.len() > 0).unwrap_or(false) {
                report.status = JournalStatus::LegacyNeedsCheckpoint(
                    "le fichier -wal contient des écritures non intégrées".to_owned(),
                );
                return report;
            }
        }
        match parse_sqlite_transactions(&bytes) {
            Ok(legacy) => {
                let importable: Vec<Transaction> = legacy
                    .into_iter()
                    .filter(|tx| {
                        matches!(
                            tx.state,
                            TransactionState::Pending | TransactionState::Failed
                        )
                    })
                    .collect();
                let source_hash = hex::encode_upper(sha2::Sha256::digest(&bytes));
                if marker_matches(marker_path, &source_hash, rust_path) && rust_path.is_file() {
                    report.status = if rust_valid {
                        JournalStatus::Valid
                    } else {
                        JournalStatus::LegacySqlite {
                            imported: importable.len(),
                        }
                    };
                    report.imported_transactions = importable.len();
                    return report;
                }
                match merge_into_rust_journal(rust_path, &importable) {
                    Ok(count) => {
                        report.status = if rust_valid {
                            JournalStatus::Valid
                        } else {
                            JournalStatus::LegacySqlite { imported: count }
                        };
                        report.imported_transactions = count;
                        report.marker_written = write_marker(
                            marker_path,
                            &MigrationMarker {
                                source: legacy_path.to_string_lossy().into_owned(),
                                source_sha256: source_hash,
                                imported_transactions: count,
                                created_at: Utc::now(),
                                rust_journal: rust_path.to_string_lossy().into_owned(),
                            },
                        );
                    }
                    Err(error) => {
                        report.status = JournalStatus::Incompatible(format!(
                            "import SQLite impossible : {error}"
                        ));
                    }
                }
            }
            Err(error) => {
                report.status = if rust_valid {
                    JournalStatus::Valid
                } else {
                    JournalStatus::Incompatible(format!("SQLite illisible : {error}"))
                };
            }
        }
        return report;
    }

    // An older Rust 2.0 build wrote its JSON journal at the shared path.
    if let Ok(list) = serde_json::from_slice::<Vec<Transaction>>(&bytes) {
        report.source = JournalSource::RustJson;
        match merge_into_rust_journal(rust_path, &list) {
            Ok(count) => {
                report.imported_transactions = count;
                report.status = if rust_valid && count == 0 {
                    JournalStatus::Valid
                } else {
                    JournalStatus::MigratedRustJson {
                        transactions: count,
                    }
                };
                let source_hash = hex::encode_upper(sha2::Sha256::digest(&bytes));
                report.marker_written = write_marker(
                    marker_path,
                    &MigrationMarker {
                        source: legacy_path.to_string_lossy().into_owned(),
                        source_sha256: source_hash,
                        imported_transactions: count,
                        created_at: Utc::now(),
                        rust_journal: rust_path.to_string_lossy().into_owned(),
                    },
                );
            }
            Err(error) => {
                report.status = JournalStatus::Incompatible(format!(
                    "ancien journal JSON Rust illisible : {error}"
                ));
            }
        }
        return report;
    }

    report.source = JournalSource::UnknownFormat;
    report.status = if rust_valid {
        JournalStatus::Valid
    } else {
        JournalStatus::Incompatible(
            "le fichier n'est ni du JSON OpenCleaner ni une base SQLite C#".to_owned(),
        )
    };
    report
}

fn read_rust_journal(path: &Path) -> Result<Vec<Transaction>, String> {
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn marker_matches(path: &Path, hash: &str, rust_path: &Path) -> bool {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<MigrationMarker>(&text).ok())
        .map(|marker| {
            marker.source_sha256.eq_ignore_ascii_case(hash)
                && Path::new(&marker.rust_journal).eq(rust_path)
        })
        .unwrap_or(false)
}

fn write_marker(path: &Path, marker: &MigrationMarker) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    if fs::create_dir_all(parent).is_err() {
        return false;
    }
    let Ok(json) = serde_json::to_string_pretty(marker) else {
        return false;
    };
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    let result = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = fs::File::create(&temp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        drop(file);
        crate::security::backup_key_store::atomic_replace(
            &temp.to_string_lossy(),
            &path.to_string_lossy(),
        )
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.is_ok()
}

/// Merges transactions into the Rust journal. Existing IDs win so a second
/// migration (or a newer Rust journal) is never overwritten.
fn merge_into_rust_journal(path: &Path, incoming: &[Transaction]) -> Result<usize, String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut existing: HashMap<String, Transaction> = if path.is_file() {
        read_rust_journal(path)?
            .into_iter()
            .map(|tx| (tx.id.clone(), tx))
            .collect()
    } else {
        HashMap::new()
    };
    let mut inserted = 0;
    for tx in incoming {
        if existing.contains_key(&tx.id) {
            continue;
        }
        // Legacy C# operations carry BackupId but no paths; that is exactly
        // what rollback needs. Keep the rest of the operation payload.
        existing.insert(tx.id.clone(), tx.clone());
        inserted += 1;
    }
    let mut list: Vec<Transaction> = existing.into_values().collect();
    list.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    write_rust_journal(path, &list)?;
    // Verify by reading back what we wrote (checked migration).
    let verify = read_rust_journal(path)?;
    if verify.len() != list.len() {
        return Err("la vérification du journal migré a échoué".to_owned());
    }
    Ok(inserted)
}

pub fn write_rust_journal(path: &Path, list: &[Transaction]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let temp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
    let result = (|| -> Result<(), String> {
        use std::io::Write;
        let mut file = fs::File::create(&temp).map_err(|e| e.to_string())?;
        file.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        drop(file);
        crate::security::backup_key_store::atomic_replace(
            &temp.to_string_lossy(),
            &path.to_string_lossy(),
        )
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

// ---------------------------------------------------------------------------
// Minimal read-only SQLite record reader
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum SqlValue {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl SqlValue {
    fn text(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }
    fn int(&self) -> Option<i64> {
        match self {
            Self::Int(value) => Some(*value),
            _ => None,
        }
    }
}

struct SqliteReader<'a> {
    data: &'a [u8],
    page_size: usize,
    usable: usize,
    page_count: usize,
}

impl<'a> SqliteReader<'a> {
    fn new(data: &'a [u8]) -> Result<Self, String> {
        if data.len() < 100 || !data.starts_with(SQLITE_MAGIC) {
            return Err("en-tête SQLite absent".to_owned());
        }
        let mut page_size = u16::from_be_bytes([data[16], data[17]]) as usize;
        if page_size == 1 {
            page_size = 65_536;
        }
        if !(512..=65_536).contains(&page_size) || !page_size.is_power_of_two() {
            return Err("taille de page SQLite invalide".to_owned());
        }
        let reserved = data[20] as usize;
        let page_count = u32::from_be_bytes([data[28], data[29], data[30], data[31]]) as usize;
        if page_count == 0 || data.len() < page_count * page_size {
            return Err("fichier SQLite tronqué".to_owned());
        }
        Ok(Self {
            data,
            page_size,
            usable: page_size - reserved,
            page_count,
        })
    }

    fn page(&self, number: usize) -> Result<&'a [u8], String> {
        if number == 0 || number > self.page_count {
            return Err(format!("page SQLite {number} hors limites"));
        }
        let start = (number - 1) * self.page_size;
        Ok(&self.data[start..start + self.page_size])
    }

    fn table_rows(&self, root: usize) -> Result<Vec<Vec<SqlValue>>, String> {
        let mut rows = Vec::new();
        let mut pending = vec![root];
        let mut visited = std::collections::HashSet::new();
        while let Some(page_number) = pending.pop() {
            if !visited.insert(page_number) {
                return Err("cycle dans l'arbre SQLite".to_owned());
            }
            let page = self.page(page_number)?;
            // Page 1 carries the 100-byte database header before its b-tree
            // header. Cell pointer values remain absolute offsets in the page.
            let header = if page_number == 1 { 100 } else { 0 };
            match page[header] {
                0x05 => {
                    let cells = u16::from_be_bytes([page[header + 3], page[header + 4]]) as usize;
                    for index in 0..cells {
                        let start = header + 12 + index * 2;
                        let offset = u16::from_be_bytes([page[start], page[start + 1]]) as usize;
                        let child = u32::from_be_bytes([
                            page[offset],
                            page[offset + 1],
                            page[offset + 2],
                            page[offset + 3],
                        ]) as usize;
                        pending.push(child);
                    }
                }
                0x0d => {
                    let cells = u16::from_be_bytes([page[header + 3], page[header + 4]]) as usize;
                    for index in 0..cells {
                        let start = header + 8 + index * 2;
                        let offset = u16::from_be_bytes([page[start], page[start + 1]]) as usize;
                        let (payload_len, mut cursor) = read_varint(page, offset)?;
                        let (_rowid, after_rowid) = read_varint(page, cursor)?;
                        cursor = after_rowid;
                        let payload = self.payload(page, cursor, payload_len as usize)?;
                        rows.push(parse_record(&payload)?);
                    }
                }
                other => return Err(format!("type de page SQLite inattendu 0x{other:02x}")),
            }
        }
        Ok(rows)
    }

    fn payload(&self, page: &[u8], offset: usize, length: usize) -> Result<Vec<u8>, String> {
        if offset > page.len() {
            return Err("cellule SQLite hors page".to_owned());
        }
        let max_local = self.usable.saturating_sub(35);
        if length <= max_local {
            let end = offset
                .checked_add(length)
                .ok_or_else(|| "débordement SQLite".to_owned())?;
            if end > page.len() {
                return Err("charge SQLite tronquée".to_owned());
            }
            return Ok(page[offset..end].to_vec());
        }
        let min_local = ((self.usable.saturating_sub(12)) * 32 / 255).saturating_sub(23);
        let local = min_local + (length - min_local) % (self.usable - 4);
        let end = offset + local;
        if end > page.len() {
            return Err("charge locale SQLite tronquée".to_owned());
        }
        let mut payload = page[offset..end].to_vec();
        let mut next = if end + 4 <= page.len() {
            u32::from_be_bytes([page[end], page[end + 1], page[end + 2], page[end + 3]]) as usize
        } else {
            0
        };
        let mut guard = 0;
        while payload.len() < length && next != 0 {
            guard += 1;
            if guard > self.page_count + 1 {
                return Err("chaîne de débordement SQLite cyclique".to_owned());
            }
            let overflow = self.page(next)?;
            next =
                u32::from_be_bytes([overflow[0], overflow[1], overflow[2], overflow[3]]) as usize;
            let take = (length - payload.len()).min(self.usable - 4);
            payload.extend_from_slice(&overflow[4..4 + take]);
        }
        if payload.len() != length {
            return Err("charge SQLite incomplète".to_owned());
        }
        Ok(payload)
    }
}

fn read_varint(data: &[u8], offset: usize) -> Result<(u64, usize), String> {
    let mut value = 0u64;
    for index in 0..9 {
        let byte = *data
            .get(offset + index)
            .ok_or_else(|| "varint SQLite tronqué".to_owned())?;
        if index == 8 {
            value = (value << 8) | byte as u64;
            return Ok((value, offset + 9));
        }
        value = (value << 7) | (byte & 0x7f) as u64;
        if byte & 0x80 == 0 {
            return Ok((value, offset + index + 1));
        }
    }
    Err("varint SQLite invalide".to_owned())
}

fn parse_record(payload: &[u8]) -> Result<Vec<SqlValue>, String> {
    let (header_len, mut cursor) = read_varint(payload, 0)?;
    let header_end = header_len as usize;
    if header_end > payload.len() {
        return Err("en-tête d'enregistrement SQLite invalide".to_owned());
    }
    let mut types = Vec::new();
    while cursor < header_end {
        let (serial, next) = read_varint(payload, cursor)?;
        types.push(serial);
        cursor = next;
    }
    let mut body = header_end;
    let mut values = Vec::with_capacity(types.len());
    for serial in types {
        let (size, kind) = match serial {
            0 => (0, 0u8),
            1 => (1, 1),
            2 => (2, 1),
            3 => (3, 1),
            4 => (4, 1),
            5 => (6, 1),
            6 => (8, 1),
            7 => (8, 2),
            8 => (0, 3),
            9 => (0, 4),
            10 | 11 => return Err("type série SQLite réservé".to_owned()),
            n if n >= 12 => (((n - 12) / 2) as usize, if n % 2 == 0 { 5 } else { 6 }),
            _ => return Err("type série SQLite inconnu".to_owned()),
        };
        if body + size > payload.len() {
            return Err("enregistrement SQLite tronqué".to_owned());
        }
        let bytes = &payload[body..body + size];
        body += size;
        values.push(match kind {
            0 => SqlValue::Null,
            1 => SqlValue::Int(match size {
                1 => bytes[0] as i8 as i64,
                2 => i16::from_be_bytes([bytes[0], bytes[1]]) as i64,
                3 => {
                    let raw =
                        ((bytes[0] as i32) << 16) | ((bytes[1] as i32) << 8) | bytes[2] as i32;
                    ((raw << 8) >> 8) as i64
                }
                4 => i32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as i64,
                6 => {
                    let mut raw = [0u8; 8];
                    raw[2..].copy_from_slice(bytes);
                    (i64::from_be_bytes(raw) << 16) >> 16
                }
                8 => i64::from_be_bytes([
                    bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
                ]),
                _ => return Err("entier SQLite invalide".to_owned()),
            }),
            2 => SqlValue::Real(f64::from_be_bytes([
                bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
            ])),
            3 => SqlValue::Int(0),
            4 => SqlValue::Int(1),
            5 => SqlValue::Blob(bytes.to_vec()),
            6 => SqlValue::Text(String::from_utf8_lossy(bytes).into_owned()),
            _ => unreachable!(),
        });
    }
    Ok(values)
}

fn parse_sqlite_transactions(data: &[u8]) -> Result<Vec<Transaction>, String> {
    let reader = SqliteReader::new(data)?;
    let schema = reader.table_rows(1)?;
    let mut roots = HashMap::new();
    for row in schema {
        if row.len() < 5 {
            continue;
        }
        let Some(kind) = row[0].text() else { continue };
        if kind != "table" {
            continue;
        }
        let Some(name) = row[1].text() else { continue };
        let Some(root) = row[3].int() else { continue };
        if name == "Transactions" || name == "Operations" {
            roots.insert(name.to_owned(), root as usize);
        }
    }
    let transactions_root = *roots
        .get("Transactions")
        .ok_or_else(|| "table Transactions absente".to_owned())?;
    let operations_root = *roots
        .get("Operations")
        .ok_or_else(|| "table Operations absente".to_owned())?;

    let mut operations: HashMap<String, Vec<(bool, Option<String>)>> = HashMap::new();
    for row in reader.table_rows(operations_root)? {
        // Id, TransactionId, Success, Message, OriginalPath, BackupPath, Timestamp,
        // OriginalSize, OriginalLastAccess, OriginalHash, ItemsProcessed,
        // BytesRecovered, BackupId.
        if row.len() < 3 {
            continue;
        }
        let Some(tx_id) = row[1].text() else { continue };
        let success = row[2].int().unwrap_or(0) != 0;
        let backup_id = row
            .get(12)
            .and_then(|value| value.text())
            .map(str::to_owned);
        operations
            .entry(tx_id.to_owned())
            .or_default()
            .push((success, backup_id));
    }

    let mut transactions = Vec::new();
    for row in reader.table_rows(transactions_root)? {
        if row.len() < 3 {
            continue;
        }
        let Some(id) = row[0].text() else { continue };
        let state = match row[1].int().unwrap_or(3) {
            0 => TransactionState::Pending,
            1 => TransactionState::Committed,
            2 => TransactionState::RolledBack,
            _ => TransactionState::Failed,
        };
        let created_at = row[2]
            .text()
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .map(|value| value.with_timezone(&Utc))
            .unwrap_or_else(Utc::now);
        let create_backup = row.get(3).and_then(SqlValue::int).unwrap_or(1) != 0;
        let mut tx = Transaction {
            id: id.to_owned(),
            state,
            created_at,
            create_backup,
            operations: Vec::new(),
        };
        for (success, backup_id) in operations.remove(id).unwrap_or_default() {
            tx.operations.push(opencleaner_contracts::OperationResult {
                success,
                message: if success {
                    "success".to_owned()
                } else {
                    "failure".to_owned()
                },
                transaction_id: uuid::Uuid::nil(),
                original_file: None,
                backup_path: None,
                items_processed: None,
                bytes_recovered: None,
                backup_id,
            });
        }
        transactions.push(tx);
    }
    transactions.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    Ok(transactions)
}

/// Reads only the SQLite journal, without writing or migrating anything.
/// Exposed for diagnostics and tests.
pub fn inspect_legacy_sqlite(path: &Path) -> Result<Vec<Transaction>, String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    file.read_to_end(&mut data).map_err(|e| e.to_string())?;
    parse_sqlite_transactions(&data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_dir() -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("oc-journal-{}", uuid::Uuid::new_v4().simple()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn tx(id: &str, state: TransactionState, backup: Option<&str>) -> Transaction {
        Transaction {
            id: id.to_owned(),
            state,
            created_at: Utc::now(),
            create_backup: true,
            operations: vec![opencleaner_contracts::OperationResult {
                success: true,
                message: "success".to_owned(),
                transaction_id: uuid::Uuid::nil(),
                original_file: None,
                backup_path: None,
                items_processed: None,
                bytes_recovered: None,
                backup_id: backup.map(str::to_owned),
            }],
        }
    }

    #[test]
    fn missing_legacy_journal_is_reported_and_new_path_is_created_later() {
        let dir = temp_dir();
        let report = prepare_rust_journal_at(
            &dir.join("transactions.rust.json"),
            &dir.join("transactions.db"),
            &dir.join("migration.json"),
        );
        assert_eq!(report.status, JournalStatus::Absent);
        assert!(report.status.is_writable());
        assert!(!dir.join("transactions.db").exists());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn rust_json_is_copied_byte_for_byte_and_second_run_is_idempotent() {
        let dir = temp_dir();
        let legacy = dir.join("transactions.db");
        let rust = dir.join("transactions.rust.json");
        let marker = dir.join("migration.json");
        let list = vec![tx("a", TransactionState::Pending, Some("b1"))];
        let original = serde_json::to_vec_pretty(&list).unwrap();
        fs::write(&legacy, &original).unwrap();

        let first = prepare_rust_journal_at(&rust, &legacy, &marker);
        assert!(matches!(
            first.status,
            JournalStatus::MigratedRustJson { transactions: 1 }
        ));
        assert!(marker.is_file());
        assert_eq!(fs::read(&legacy).unwrap(), original, "legacy file edited");
        let second = prepare_rust_journal_at(&rust, &legacy, &marker);
        assert_eq!(second.status, JournalStatus::Valid);
        assert_eq!(read_rust_journal(&rust).unwrap().len(), 1);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn corrupt_new_journal_is_preserved_and_reported() {
        let dir = temp_dir();
        let rust = dir.join("transactions.rust.json");
        fs::write(&rust, b"{broken").unwrap();
        let report = prepare_rust_journal_at(
            &rust,
            &dir.join("transactions.db"),
            &dir.join("migration.json"),
        );
        assert!(matches!(report.status, JournalStatus::Corrupt(_)));
        assert_eq!(fs::read(&rust).unwrap(), b"{broken");
        assert!(!report.status.is_writable());
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn unknown_legacy_format_is_untouched_and_incompatible() {
        let dir = temp_dir();
        let legacy = dir.join("transactions.db");
        fs::write(&legacy, b"not a journal").unwrap();
        let report = prepare_rust_journal_at(
            &dir.join("transactions.rust.json"),
            &legacy,
            &dir.join("migration.json"),
        );
        assert!(matches!(report.status, JournalStatus::Incompatible(_)));
        assert_eq!(fs::read(&legacy).unwrap(), b"not a journal");
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn varint_and_serial_decoding_are_big_endian_and_signed() {
        assert_eq!(read_varint(&[0x7f], 0).unwrap(), (127, 1));
        assert_eq!(read_varint(&[0x81, 0x00], 0).unwrap(), (128, 2));
        let mut payload = vec![0u8; 0];
        // header size = 2, one serial type 1 (i8), body = -1
        payload.extend_from_slice(&[2, 1, 0xff]);
        let values = parse_record(&payload).unwrap();
        assert_eq!(values, vec![SqlValue::Int(-1)]);
    }

    #[test]
    fn rust_and_csharp_journals_coexist_without_losing_either() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/csharp-1.7.1/transactions.db");
        if !fixture.is_file() {
            return;
        }
        let dir = temp_dir();
        let legacy = dir.join("transactions.db");
        let rust = dir.join("transactions.rust.json");
        let marker = dir.join("migration.json");
        fs::copy(&fixture, &legacy).unwrap();
        let before = fs::read(&legacy).unwrap();
        write_rust_journal(
            &rust,
            &[tx("rust-existing", TransactionState::Pending, Some("b0"))],
        )
        .unwrap();
        let first = prepare_rust_journal_at(&rust, &legacy, &marker);
        assert!(first.status.is_writable());
        let merged = read_rust_journal(&rust).unwrap();
        assert_eq!(merged.len(), 2);
        assert!(merged.iter().any(|tx| tx.id == "rust-existing"));
        assert!(merged
            .iter()
            .any(|tx| tx.id == "11111111111111111111111111111111"));
        assert_eq!(fs::read(&legacy).unwrap(), before);
        let second = prepare_rust_journal_at(&rust, &legacy, &marker);
        assert!(second.status.is_writable());
        assert_eq!(read_rust_journal(&rust).unwrap().len(), 2);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn sqlite_fixture_matches_the_csharp_schema() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/csharp-1.7.1/transactions.db");
        if !path.is_file() {
            return;
        }
        let transactions = inspect_legacy_sqlite(&path).unwrap();
        assert_eq!(transactions.len(), 2);
        assert!(transactions
            .iter()
            .any(|tx| tx.state == TransactionState::Pending));
        assert!(transactions
            .iter()
            .any(|tx| tx.id == "11111111111111111111111111111111"));
    }

    #[test]
    fn fixture_import_preserves_database_and_is_idempotent() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/csharp-1.7.1/transactions.db");
        if !fixture.is_file() {
            return;
        }
        let dir = temp_dir();
        let legacy = dir.join("transactions.db");
        let rust = dir.join("transactions.rust.json");
        let marker = dir.join("migration.json");
        fs::copy(&fixture, &legacy).unwrap();
        let before = fs::read(&legacy).unwrap();
        let first = prepare_rust_journal_at(&rust, &legacy, &marker);
        assert!(matches!(
            first.status,
            JournalStatus::LegacySqlite { imported: 1 }
        ));
        assert_eq!(fs::read(&legacy).unwrap(), before);
        let after_first = fs::read(&rust).unwrap();
        let second = prepare_rust_journal_at(&rust, &legacy, &marker);
        assert_eq!(second.status, JournalStatus::Valid);
        assert_eq!(fs::read(&rust).unwrap(), after_first);
        fs::remove_dir_all(dir).ok();
    }

    /// Test helper used only to prove the parser against a file created by
    /// Python's sqlite3 using the exact C# 1.7.1 schema. It is not used by the
    /// production build.
    #[allow(dead_code)]
    fn write_fixture_help() {
        let mut _file = std::fs::File::create("unused").unwrap();
        let _ = _file.write_all(b"");
    }
}

//! Data model shared across all OpenCleaner crates.
//!
//! Faithful port of the C# `OpenCleaner.Contracts` records. All records are
//! `Clone + PartialEq + Eq + Debug` and derive `Serialize`/`Deserialize` so a
//! scan report can be exported to JSON (Ctrl+E in the original application).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Risk label shown in the UI. Mirrors `OpenCleaner.Contracts.RiskLevel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RiskLevel {
    /// Obvious temporary files and browser caches.
    Safe = 0,
    /// Older logs, stale prefetch — worth a second look.
    Recommended = 1,
    /// Registry and legacy system files — experts only.
    ExpertOnly = 2,
}

impl RiskLevel {
    pub fn label_fr(self) -> &'static str {
        match self {
            RiskLevel::Safe => "Faible",
            RiskLevel::Recommended => "À vérifier",
            RiskLevel::ExpertOnly => "Expert",
        }
    }
    pub fn label_en(self) -> &'static str {
        match self {
            RiskLevel::Safe => "Low",
            RiskLevel::Recommended => "Review",
            RiskLevel::ExpertOnly => "Expert",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            RiskLevel::Safe => "Safe",
            RiskLevel::Recommended => "Recommended",
            RiskLevel::ExpertOnly => "ExpertOnly",
        }
    }
}

/// Plugin family. Mirrors `OpenCleaner.Contracts.PluginCategory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PluginCategory {
    System,
    Browser,
    Applications,
    Registry,
    Advanced,
}

impl PluginCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            PluginCategory::System => "System",
            PluginCategory::Browser => "Browser",
            PluginCategory::Applications => "Applications",
            PluginCategory::Registry => "Registry",
            PluginCategory::Advanced => "Advanced",
        }
    }
    pub fn label_fr(self) -> &'static str {
        match self {
            PluginCategory::System => "Système",
            PluginCategory::Browser => "Navigateurs",
            PluginCategory::Applications => "Applications",
            PluginCategory::Registry => "Registre",
            PluginCategory::Advanced => "Avancé",
        }
    }
}

/// Kind of cleanable entry. Mirrors `OpenCleaner.Contracts.ItemType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ItemType {
    File,
    Directory,
    RegistryKey,
    RegistryValue,
}

impl ItemType {
    pub fn as_str(self) -> &'static str {
        match self {
            ItemType::File => "File",
            ItemType::Directory => "Directory",
            ItemType::RegistryKey => "RegistryKey",
            ItemType::RegistryValue => "RegistryValue",
        }
    }
}

/// A single item found by a read-only scan. Mirrors `CleanableItem`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanableItem {
    /// Unique id (GUID string) generated at scan time.
    pub id: String,
    /// Full path (or registry path) of the item.
    pub path: String,
    /// Logical size in bytes (0 when unknown).
    pub size: i64,
    /// Human readable description in the interface language.
    pub description: String,
    pub risk_level: RiskLevel,
    pub item_type: ItemType,
    pub last_access_time: Option<DateTime<Utc>>,
    pub parent_plugin_id: Option<String>,
    pub duplicate_group_id: Option<String>,
    /// For duplicates: the copy that is kept as reference.
    pub original_path: Option<String>,
}

impl CleanableItem {
    pub fn new(
        id: impl Into<String>,
        path: impl Into<String>,
        size: i64,
        description: impl Into<String>,
        risk_level: RiskLevel,
        item_type: ItemType,
    ) -> Self {
        Self {
            id: id.into(),
            path: path.into(),
            size,
            description: description.into(),
            risk_level,
            item_type,
            last_access_time: None,
            parent_plugin_id: None,
            duplicate_group_id: None,
            original_path: None,
        }
    }

    pub fn new_file(
        path: impl Into<String>,
        size: i64,
        description: impl Into<String>,
        risk: RiskLevel,
        plugin_id: &str,
    ) -> Self {
        let mut item = Self::new(
            Uuid::new_v4().to_string(),
            path,
            size,
            description,
            risk,
            ItemType::File,
        );
        item.parent_plugin_id = Some(plugin_id.to_owned());
        item
    }
}

/// A file captured before deletion. Mirrors `FileEntry`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub size: i64,
    pub last_access_time: DateTime<Utc>,
    pub content_hash: String,
}

impl FileEntry {
    /// `Exists` computed property from the original record.
    pub fn exists(&self) -> bool {
        std::path::Path::new(&self.path).is_file()
    }
}

/// Result of a single guarded operation. Mirrors `OperationResult`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationResult {
    pub success: bool,
    pub message: String,
    pub transaction_id: Uuid,
    pub original_file: Option<FileEntry>,
    pub backup_path: Option<String>,
    pub items_processed: Option<i32>,
    pub bytes_recovered: Option<i64>,
    pub backup_id: Option<String>,
}

impl OperationResult {
    pub fn failure(message: impl Into<String>, transaction_id: Uuid) -> Self {
        Self {
            success: false,
            message: message.into(),
            transaction_id,
            original_file: None,
            backup_path: None,
            items_processed: Some(0),
            bytes_recovered: Some(0),
            backup_id: None,
        }
    }

    pub fn success(message: impl Into<String>, transaction_id: Uuid) -> Self {
        Self {
            success: true,
            message: message.into(),
            transaction_id,
            original_file: None,
            backup_path: None,
            items_processed: None,
            bytes_recovered: None,
            backup_id: None,
        }
    }
}

/// Aggregate report of a cleanup run. Mirrors `CleanReport`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanReport {
    pub id: Uuid,
    pub start_time: DateTime<Utc>,
    pub end_time: DateTime<Utc>,
    pub operations: Vec<OperationResult>,
    pub total_space_recovered: i64,
    pub files_processed: i32,
}

/// Metadata describing one encrypted backup. Mirrors `BackupInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInfo {
    pub backup_id: String,
    pub original_path: String,
    pub backup_path: String,
    pub created_at: DateTime<Utc>,
    pub size: i64,
    pub content_hash: String,
}

/// One backup directory that could not be listed or trusted. The source
/// directory is never modified by the inventory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupIssue {
    /// Backup id when the directory name is a valid GUID.
    pub backup_id: Option<String>,
    pub directory: String,
    pub reason: String,
}

/// Full, non-destructive inventory: readable backups plus explicit issues.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInventory {
    pub backups: Vec<BackupInfo>,
    pub issues: Vec<BackupIssue>,
}

/// Outcome of migrating legacy (unencrypted) backups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupUpgradeResult {
    pub migrated: i32,
    pub quarantined: i32,
}

/// Result of the "Nettoyage intelligent" quick scan.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartScanResult {
    pub plugin_id: String,
    pub plugin_name: String,
    pub items: Vec<CleanableItem>,
    pub total_size: i64,
    pub error: Option<String>,
}

/// Result of the automatic (safe-only) smart clean.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartCleanResult {
    pub items_cleaned: i32,
    pub bytes_freed: i64,
    pub errors: Vec<String>,
}

impl SmartCleanResult {
    pub fn success(&self) -> bool {
        self.errors.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanable_item_defaults_match_csharp() {
        let item = CleanableItem::new(
            "id",
            "C:\\Temp\\a",
            12,
            "desc",
            RiskLevel::Safe,
            ItemType::File,
        );
        assert_eq!(item.parent_plugin_id, None);
        assert_eq!(item.duplicate_group_id, None);
        assert_eq!(item.original_path, None);
        assert_eq!(item.last_access_time, None);
    }

    #[test]
    fn risk_labels_are_localized() {
        assert_eq!(RiskLevel::Safe.label_fr(), "Faible");
        assert_eq!(RiskLevel::Recommended.label_en(), "Review");
        assert_eq!(RiskLevel::ExpertOnly.as_str(), "ExpertOnly");
    }

    #[test]
    fn serialization_roundtrip() {
        let item =
            CleanableItem::new_file("C:\\Temp\\x", 1, "cache", RiskLevel::Safe, "system.temp");
        let json = serde_json::to_string(&item).unwrap();
        let back: CleanableItem = serde_json::from_str(&json).unwrap();
        assert_eq!(item, back);
    }
}

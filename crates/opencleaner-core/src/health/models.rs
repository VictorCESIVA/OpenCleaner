//! Self-contained data model for the health subsystem.
//!
//! The types here intentionally depend on nothing else in the crate (no
//! `tools`, no `transactions`, no filesystem): collection fills the raw
//! metrics, scoring is a pure function over them, and export formats them.
//! The `*Like` structs are minimal input shapes that callers (UI, other
//! subsystems) can build without pulling heavier services into this module.

use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Gravité d'un constat de santé, du plus anodin au plus urgent.
///
/// Les variantes sont déclarées par ordre croissant : l'ordre dérivé permet de
/// trier les constats du plus grave au plus anodin (ordre décroissant).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum HealthSeverity {
    Ok = 0,
    Advice = 1,
    Warning = 2,
    Critical = 3,
}

impl Default for HealthSeverity {
    fn default() -> Self {
        Self::Ok
    }
}

impl HealthSeverity {
    /// Nom stable utilisé lors de l'export JSON (équivalent de `ToString()` en C#).
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "Ok",
            Self::Advice => "Advice",
            Self::Warning => "Warning",
            Self::Critical => "Critical",
        }
    }
}

/// Un volume mesuré. `total_bytes` et `free_bytes` sont des octets signés,
/// comme dans le modèle C# d'origine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthDisk {
    pub name: String,
    pub total_bytes: i64,
    pub free_bytes: i64,
}

impl HealthDisk {
    pub fn new(name: impl Into<String>, total_bytes: i64, free_bytes: i64) -> Self {
        Self {
            name: name.into(),
            total_bytes,
            free_bytes,
        }
    }
}

/// Mesures brutes collectées une fois, puis évaluées sans effet de bord.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthMetrics {
    pub disks: Vec<HealthDisk>,
    pub total_memory_bytes: u64,
    pub available_memory_bytes: u64,
    pub uptime: Duration,
    pub recycle_bin_bytes: i64,
    pub recycle_bin_items: i32,
    pub enabled_startup_items: i32,
    pub disabled_startup_items: i32,
    pub temporary_bytes: i64,
    pub temporary_items: i32,
    pub browser_cache_bytes: i64,
    pub browser_cache_items: i32,
    pub reboot_pending: bool,
}

impl Default for HealthMetrics {
    fn default() -> Self {
        Self {
            disks: Vec::new(),
            total_memory_bytes: 0,
            available_memory_bytes: 0,
            uptime: Duration::ZERO,
            recycle_bin_bytes: 0,
            recycle_bin_items: 0,
            enabled_startup_items: 0,
            disabled_startup_items: 0,
            temporary_bytes: 0,
            temporary_items: 0,
            browser_cache_bytes: 0,
            browser_cache_items: 0,
            reboot_pending: false,
        }
    }
}

/// Tailles des caches, mesurées par les plugins de nettoyage (lecture seule).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CacheSnapshot {
    pub temporary_bytes: i64,
    pub temporary_items: i32,
    pub browser_cache_bytes: i64,
    pub browser_cache_items: i32,
}

impl CacheSnapshot {
    pub const EMPTY: Self = Self {
        temporary_bytes: 0,
        temporary_items: 0,
        browser_cache_bytes: 0,
        browser_cache_items: 0,
    };

    pub fn empty() -> Self {
        Self::EMPTY
    }
}

/// Valeur d'un paramètre de clé de traduction (texte ou nombre).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HealthArg {
    Text(String),
    Number(i64),
}

impl From<String> for HealthArg {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl From<&str> for HealthArg {
    fn from(value: &str) -> Self {
        Self::Text(value.to_owned())
    }
}

impl From<i64> for HealthArg {
    fn from(value: i64) -> Self {
        Self::Number(value)
    }
}

/// Un constat lisible par l'utilisateur. `action` est une clé opaque que
/// l'interface traduit en navigation ; le moteur de diagnostic ne dépend
/// d'aucune vue. Les champs `*Key` et `args` servent à la traduction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthFinding {
    pub id: String,
    pub severity: HealthSeverity,
    pub title: String,
    pub detail: String,
    pub recommendation: String,
    pub action: Option<String>,
    pub reclaimable_bytes: Option<i64>,
    pub title_key: Option<String>,
    pub detail_key: Option<String>,
    pub recommendation_key: Option<String>,
    pub args: Option<Vec<HealthArg>>,
}

impl HealthFinding {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: impl Into<String>,
        severity: HealthSeverity,
        title: impl Into<String>,
        detail: impl Into<String>,
        recommendation: impl Into<String>,
        action: Option<&str>,
        reclaimable_bytes: Option<i64>,
    ) -> Self {
        Self {
            id: id.into(),
            severity,
            title: title.into(),
            detail: detail.into(),
            recommendation: recommendation.into(),
            action: action.map(str::to_owned),
            reclaimable_bytes,
            title_key: None,
            detail_key: None,
            recommendation_key: None,
            args: None,
        }
    }

    /// Attache les clés de traduction et leurs paramètres (style `init` C#).
    pub fn with_keys(
        mut self,
        title_key: Option<&str>,
        detail_key: Option<&str>,
        recommendation_key: Option<&str>,
        args: Option<Vec<HealthArg>>,
    ) -> Self {
        self.title_key = title_key.map(str::to_owned);
        self.detail_key = detail_key.map(str::to_owned);
        self.recommendation_key = recommendation_key.map(str::to_owned);
        self.args = args;
        self
    }
}

/// Une section du rapport (stockage, mémoire, démarrage, entretien, propreté).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthSection {
    pub id: String,
    pub title: String,
    pub score: i32,
    pub max_score: i32,
    pub measured: bool,
    pub findings: Vec<HealthFinding>,
}

/// Rapport complet produit par l'évaluation des mesures.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HealthReport {
    pub score: i32,
    pub max_score: i32,
    pub grade: String,
    pub sections: Vec<HealthSection>,
    pub findings: Vec<HealthFinding>,
    pub reclaimable_bytes: i64,
}

impl HealthReport {
    /// Ratio du score, ou 0 lorsque le score maximal est nul.
    pub fn ratio(&self) -> f64 {
        if self.max_score > 0 {
            self.score as f64 / self.max_score as f64
        } else {
            0.0
        }
    }
}

// ---------------------------------------------------------------------------
// Formes d'entrée minimales (aucune dépendance vers `tools` / `transactions`).
// ---------------------------------------------------------------------------

/// Informations système minimales nécessaires à la collecte.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SystemInfoLike {
    pub disks: Vec<HealthDisk>,
    pub total_memory_bytes: u64,
    pub available_memory_bytes: u64,
    pub uptime: Duration,
}

/// Corbeille : nombre d'éléments et taille totale en octets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecycleBinLike {
    pub item_count: i64,
    pub size_bytes: i64,
}

/// Un élément de démarrage ; seule son état (actif/inactif) compte ici.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupItemLike {
    pub is_enabled: bool,
}

/// Résumé d'historique de nettoyage pour l'export (sans chemin ni nom).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CleanupHistoryLike {
    pub cleanups: i32,
    pub files: i32,
    pub bytes: i64,
    pub last_cleanup_utc: Option<DateTime<Utc>>,
}

/// Un point de la tendance d'espace libre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceTrendPointLike {
    pub date: DateTime<Utc>,
    pub free_bytes: i64,
}

/// Tendance d'espace libre pour un volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceTrendLike {
    pub drive: String,
    pub latest_free_bytes: Option<i64>,
    pub delta_bytes: Option<i64>,
    pub points: Vec<SpaceTrendPointLike>,
}

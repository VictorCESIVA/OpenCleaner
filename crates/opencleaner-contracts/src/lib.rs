//! # OpenCleaner contracts
//!
//! Shared, dependency-free data model for the Rust rewrite of OpenCleaner.
//! This crate mirrors the original C# `OpenCleaner.Contracts` assembly:
//! enums, immutable records, the size formatter, and the plugin/backup
//! interfaces.

pub mod cancel;
pub mod model;
pub mod size;
pub mod traits;

pub use cancel::{no_progress, progress, CancellationToken, Cancelled, ProgressFn};
pub use model::*;
pub use size::{configure_language, configure_units, SizeFormatter};
pub use traits::{BackupManager, CleanerPlugin};

/// Interface language used throughout the application. French is the source
/// language; English is a complete translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Language {
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "en")]
    English,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Language::French => "fr",
            Language::English => "en",
        }
    }

    pub fn from_code(code: &str) -> Self {
        if code.eq_ignore_ascii_case("en") {
            Language::English
        } else {
            Language::French
        }
    }
}

impl Default for Language {
    fn default() -> Self {
        Language::French
    }
}

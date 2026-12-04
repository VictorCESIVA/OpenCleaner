//! # OpenCleaner core
//!
//! Business logic of the Rust rewrite: guarded deletion, encrypted backups,
//! diagnostics, tools and persistence. Windows-specific behaviour is kept
//! behind small platform abstractions so the pure logic remains testable.

pub mod browser_clean_options;
pub mod hash;
pub mod health;
pub mod legacy_journal;
pub mod localization;
pub mod paths;
pub mod platform;
pub mod scheduler;
pub mod security;
pub mod settings;
pub mod smart_clean;
pub mod theming;
pub mod tools;
pub mod transactions;

pub use browser_clean_options::BrowserCleanOptions;
pub use hash::{compute_hash, compute_partial_hash};
pub use scheduler::SchedulerService;
pub use security::{BackupManager, FileGuardian, RegistryGuardian};
pub use settings::{AppPreferences, PreferencesStore};
pub use smart_clean::SmartCleanService;
pub use theming::ThemePalette;

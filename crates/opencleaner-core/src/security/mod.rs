//! Security-sensitive subsystems: path validation, exclusions, encrypted
//! backups and guarded deletion. Every destructive operation passes through
//! these checks; failures are always fail-closed.

pub mod backup_cipher;
pub mod backup_key_store;
pub mod backup_manager;
pub mod exclusions;
pub mod file_guardian;
pub mod hard_link;
pub mod path_safety;
pub mod recovery_code;
pub mod registry_guardian;

pub use backup_manager::BackupManager;
pub use file_guardian::{FileGuardian, FileGuardianTrait};
pub use registry_guardian::RegistryGuardian;

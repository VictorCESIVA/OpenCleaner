# Architecture & C# → Rust mapping

This document maps every subsystem of the original C# solution to its Rust
counterpart. It is written from the actual source of both implementations.

## Contracts

| C# | Rust |
| --- | --- |
| `Enums.cs` (`RiskLevel`, `PluginCategory`, `ItemType`) | `opencleaner-contracts::model` |
| `CleanableItem`, `FileEntry`, `CleanReport`, `OperationResult` | `opencleaner-contracts::model` (derive `Serialize`, `Deserialize`) |
| `IBackupManager`, `BackupInfo`, `BackupUpgradeResult` | `opencleaner-contracts::traits::BackupManager` + `model` |
| `ICleanerPlugin` | `opencleaner-contracts::traits::CleanerPlugin` (`async_trait`, object-safe) |
| `SizeFormatter` (French `o/Ko/Mo/Go/To`) | `opencleaner-contracts::size` (thread-safe unit table) |
| `CancellationToken`, `IProgress<T>` (BCL) | `opencleaner-contracts::cancel` |

## Core security

| C# | Rust |
| --- | --- |
| `Security\PathSafety.cs` | `core::security::path_safety` — local drive roots, ADS / 8.3 / `..` rejection, reparse walk, critical directory list |
| `Security\CleaningExclusions.cs` | `core::security::exclusions` — JSON persisted, scoped test override |
| `Security\HashHelper.cs` | `core::hash` — full and first/last-4 KiB partial SHA-256 |
| `Security\BackupCipher.cs` | `core::security::backup_cipher` — chunked AES-256-GCM `OCBK0001` format, PBKDF2 recovery envelope, HMAC metadata signature |
| `Security\BackupKeyStore.cs` | `core::security::backup_key_store` — DPAPI key protection (manual `crypt32` FFI), atomic writes |
| `Security\BackupManager.cs` | `core::security::backup_manager` — create/verify/restore/delete/upgrade, quarantine, fail-closed directory deletion |
| `Security\FileGuardian.cs` + `FileDeletionHandle.cs` | `core::security::file_guardian` — re-hash + re-validate + `canonicalize` before delete, read-only clearing via kernel32 |
| `Security\HardLinkInspector.cs` | `core::security::hard_link` + `core::platform` — `GetFileInformationByHandle` link count |
| `Security\RegistryGuardian.cs` | `core::security::registry_guardian` — two MRU keys only, `.reg` UTF-16 export before delete |
| `Transactions\*` | `core::transactions` — state machine, ambient scope, reverse-order restore on rollback (JSON persistence) |

## Core services

| C# | Rust |
| --- | --- |
| `SmartCleanService.cs`, `BrowserCleanOptions.cs` | `core::smart_clean`, `core::browser_clean_options` |
| `Theming\*` | `core::theming` (pure colour math, 7 presets, contrast enforcement) |
| `Settings\AppPreferences.cs` | `core::settings` |
| `Health\*` | `core::health` (pure 100-point scorer, privacy-safe export) |
| `Scheduler\*` | `core::scheduler` (config/journal + `schtasks.exe` integration) |
| `Tools\DiskUsageService.cs`, `Treemap*` | `core::tools::{disk_usage,treemap}` |
| `Tools\SystemInfoService.cs`, `DiskSpaceAlertService.cs` | `core::tools::system_info` (sysinfo-based) |
| `Tools\Winget*.cs` | `core::tools::winget` (parser, validation, bounded process output) |
| `Tools\Startup*.cs`, `MachineStartupService.cs` | `core::tools::startup` (winreg) |
| `Tools\Installed*.cs`, `IconPathResolver.cs` | `core::tools::installed` |
| `Tools\RecycleBinService.cs`, `SecureDeleteService.cs`, `SpaceTrendService.cs` | `core::tools::maintenance` |
| UI `Localization\*` | `core::localization` (embedded FR/EN catalogues, placeholder substitution) |

## Plugins

Every plugin in `OpenCleaner.Plugins.System` has a Rust equivalent in
`opencleaner-plugins`, implementing the same `CleanerPlugin` interface:

`system.temp`, `system.thumbnailcache`, `system.windowsupdate` (disabled),
`registry.safe`, `privacy.scanner`, `disk.analyzer` (read-only),
`browser.chrome`, `applications.caches`, `games.steam`, `applications.office`,
`dev.cleaner`, `system.duplicates`.

The dangerous bits are shared rather than duplicated: stale-selection
validation, forced encrypted backup, reparse-point refusal, process checks that
fail closed, and duplicate keeper re-verification.

## Presentation

The desktop interface is powered by **Tauri 2** (`crates/opencleaner-ui`) and a **React + TypeScript + Tailwind CSS** frontend (`ui/src/`):

- **Views (`ui/src/views/`)**: Clean hub (Smart & Detailed cleaning), PC Health, Disk Space (interactive squarified treemap & app breakdown), Tools (Winget + self-updates, Startup, Uninstaller, Duplicates, Privacy, Secure Shredder), Encrypted Restore, and Settings.
- **Native Windows bridges (`crates/opencleaner-ui/src/`)**: Win32 icon extraction (`app_icons.rs`), GitHub SHA-256 self-updater (`app_update.rs`), Startup & Installed programs registry helpers (`system.rs`), and headless `--scheduled-run` / `--apply-update` entry points.
- **`opencleaner-cli`**: Exposes the same core and plugin operations for scripting and headless verification.

## Deliberate implementation differences

- **Async runtime:** the original uses `Task`/`await` throughout. The Rust port
  uses `async_trait` interfaces driven by small block-on executors and worker
  threads (the UI never blocks its event loop). No heavy runtime dependency is
  required for the largely synchronous filesystem work.
- **Transaction persistence:** SQLite in C# at `transactions.db`; Rust uses a
  separate atomic JSON journal at `transactions.rust.json`. At startup, Rust
  parses an existing C# database read-only and imports unfinished transactions;
  the SQLite file and legacy Rust JSON are preserved byte-for-byte, and the
  import is idempotent (source SHA-256 marker). A second writer is refused by an
  exclusive journal lock. Rollback restores only successful operations in
  reverse order and keeps a partially restored transaction in the `Failed`
  state instead of claiming success.
- **Delete-by-handle:** like C# `FileDeletionHandle`, the Rust port opens the
  verified file with `CreateFileW` and share mode 0, resolves the final path
  from the handle, re-hashes the handle, and deletes it with
  `SetFileInformationByHandle(FileDispositionInfo)`. The path is never used for
  the irreversible step, so a replacement between verification and deletion is
  rejected.
- **Windows integration:** DPAPI, registry, Task Scheduler and shell recycling
  use narrow FFI/`winreg` wrappers with graceful non-Windows fallbacks.

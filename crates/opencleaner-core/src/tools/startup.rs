//! Startup items, their impact estimate and the machine-wide (HKLM) service.
//! Ports of `StartupItemService.cs`, `MachineStartupService.cs`,
//! `StartupImpactEstimator.cs` and `IconPathResolver.cs`.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::tools::expand_env;

const RUN_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const DISABLED_ROOT: &str = r"Software\OpenCleaner\DisabledStartup";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupItemLocation {
    CurrentUserRun,
    CurrentUserRunOnce,
    LocalMachineRun,
    LocalMachineRunOnce,
    CurrentUserStartup,
    CommonStartup,
    DisabledByOpenCleaner,
    DisabledByOpenCleanerMachine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartupImpact {
    Unknown,
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StartupItem {
    pub id: String,
    pub name: String,
    pub command: String,
    pub location: StartupItemLocation,
    pub is_enabled: bool,
    pub can_toggle: bool,
    pub registry_path: Option<String>,
    pub value_name: Option<String>,
    pub file_path: Option<String>,
    pub icon_path: Option<String>,
    pub impact: StartupImpact,
}

impl StartupItem {
    pub fn status_label(&self) -> &'static str {
        if self.is_enabled {
            "Activé"
        } else {
            "Désactivé"
        }
    }

    pub fn impact_label(&self) -> String {
        format!(
            "Impact estimé : {}",
            StartupImpactEstimator::label(self.impact)
        )
    }

    pub fn is_machine(&self) -> bool {
        matches!(
            self.location,
            StartupItemLocation::LocalMachineRun
                | StartupItemLocation::LocalMachineRunOnce
                | StartupItemLocation::DisabledByOpenCleanerMachine
        )
    }

    pub fn location_label(&self) -> &'static str {
        match self.location {
            StartupItemLocation::CurrentUserRun => "HKCU · Run",
            StartupItemLocation::CurrentUserRunOnce => "HKCU · RunOnce",
            StartupItemLocation::LocalMachineRun => "HKLM · Run (admin)",
            StartupItemLocation::LocalMachineRunOnce => "HKLM · RunOnce (admin)",
            StartupItemLocation::CurrentUserStartup => "Dossier Démarrage",
            StartupItemLocation::CommonStartup => "Démarrage commun (admin)",
            StartupItemLocation::DisabledByOpenCleanerMachine => "Désactivé · HKLM (admin)",
            _ => "Désactivé par OpenCleaner",
        }
    }
}

/// Transparent heuristic: executable size and user-writable location. It does
/// not measure real startup time and never replaces a system trace analysis.
pub struct StartupImpactEstimator;

impl StartupImpactEstimator {
    const MIB: i64 = 1024 * 1024;
    const MEDIUM_THRESHOLD: i64 = 4 * Self::MIB;
    const HIGH_THRESHOLD: i64 = 20 * Self::MIB;
    const USER_WRITABLE_HIGH_THRESHOLD: i64 = 5 * Self::MIB;

    pub fn estimate(executable_path: Option<&str>) -> StartupImpact {
        let Some(path) = executable_path else {
            return StartupImpact::Unknown;
        };
        let path = path.trim();
        if path.is_empty() {
            return StartupImpact::Unknown;
        }
        let expanded = expand_env(path);
        let candidate = Path::new(&expanded);
        if !candidate.is_absolute() || !candidate.is_file() {
            return StartupImpact::Unknown;
        }
        match std::fs::metadata(candidate) {
            Ok(meta) => Self::classify(meta.len() as i64, &expanded),
            Err(_) => StartupImpact::Unknown,
        }
    }

    pub fn classify(size_bytes: i64, full_path: &str) -> StartupImpact {
        if size_bytes < 0 || full_path.trim().is_empty() {
            return StartupImpact::Unknown;
        }
        // Normalize separators so the same heuristics work in tests on any OS.
        let path = full_path.replace('/', "\\").to_lowercase();
        let in_temp =
            path.contains("\\temp\\") || path.ends_with("\\temp") || path.contains("\\downloads\\");
        let user_writable = path.contains("\\appdata\\") || path.contains("\\programdata\\");
        if in_temp {
            return StartupImpact::High;
        }
        if user_writable {
            return if size_bytes >= Self::USER_WRITABLE_HIGH_THRESHOLD {
                StartupImpact::High
            } else {
                StartupImpact::Medium
            };
        }
        if size_bytes >= Self::HIGH_THRESHOLD {
            StartupImpact::High
        } else if size_bytes >= Self::MEDIUM_THRESHOLD {
            StartupImpact::Medium
        } else {
            StartupImpact::Low
        }
    }

    pub fn label(impact: StartupImpact) -> &'static str {
        match impact {
            StartupImpact::High => "élevé",
            StartupImpact::Medium => "moyen",
            StartupImpact::Low => "faible",
            StartupImpact::Unknown => "inconnu",
        }
    }
}

/// Minimal `.lnk` / Start-menu path heuristics used for startup and installed
/// program icons.
pub struct IconPathResolver;

impl IconPathResolver {
    const HOST_EXECUTABLES: &[&str] = &[
        "cmd.exe",
        "conhost.exe",
        "cscript.exe",
        "explorer.exe",
        "msiexec.exe",
        "powershell.exe",
        "pwsh.exe",
        "rundll32.exe",
        "wscript.exe",
    ];

    pub fn from_display_icon(
        display_icon: Option<&str>,
        uninstall_command: Option<&str>,
    ) -> Option<String> {
        if let Some(icon) = Self::normalize_display_icon(display_icon) {
            return Some(icon);
        }
        let executable = Self::extract_executable(uninstall_command)?;
        if Path::new(&executable).is_file() {
            Some(executable)
        } else {
            None
        }
    }

    pub fn from_start_menu_shortcut(display_name: Option<&str>) -> Option<String> {
        let display_name = display_name?.trim();
        if display_name.is_empty() {
            return None;
        }
        let shortcuts = start_menu_shortcuts();
        let path = shortcuts.get(&display_name.to_lowercase())?;
        if Path::new(path).is_file() {
            Some(path.clone())
        } else {
            None
        }
    }

    pub fn from_file_path(path: Option<&str>) -> Option<String> {
        let value = path?.trim();
        if value.is_empty() {
            return None;
        }
        if value.to_lowercase().ends_with(".disabled") {
            let original = &value[..value.len() - ".disabled".len()];
            return Path::new(original).is_file().then(|| original.to_owned());
        }
        Path::new(value).is_file().then(|| value.to_owned())
    }

    pub fn normalize_display_icon(location: Option<&str>) -> Option<String> {
        let location = location?.trim();
        if location.is_empty() {
            return None;
        }
        let mut value = expand_env(location);
        if value.starts_with('"') {
            if let Some(end) = value[1..].find('"') {
                value = value[1..1 + end].to_owned();
            }
        } else if let Some(comma) = value.rfind(',') {
            if value[comma + 1..].trim().parse::<i32>().is_ok() {
                value.truncate(comma);
            }
            let lower = value.to_lowercase();
            if let Some(exe_end) = lower.find(".exe") {
                let end = exe_end + ".exe".len();
                if end < value.len() {
                    value.truncate(end);
                }
            }
        }
        let value = value.trim().trim_matches('"').to_owned();
        if !value.is_empty() && Path::new(&value).is_file() {
            Some(value)
        } else {
            None
        }
    }

    pub fn extract_executable(command: Option<&str>) -> Option<String> {
        let command = command?.trim();
        if command.is_empty() {
            return None;
        }
        let value = expand_env(command);
        let candidate = if value.starts_with('"') {
            value[1..].find('"').map(|end| value[1..1 + end].to_owned())
        } else {
            let lower = value.to_lowercase();
            if let Some(exe_end) = lower.find(".exe") {
                Some(value[..exe_end + ".exe".len()].to_owned())
            } else {
                value
                    .find(' ')
                    .map(|space| value[..space].to_owned())
                    .or(Some(value.clone()))
            }
        }?;
        let candidate = candidate.trim().trim_matches('"').to_owned();
        if candidate.is_empty() || !Path::new(&candidate).is_file() {
            return None;
        }
        let file_name = Path::new(&candidate)
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if Self::HOST_EXECUTABLES.contains(&file_name.as_str()) {
            return None;
        }
        Some(candidate)
    }
}

fn start_menu_folders() -> Vec<PathBuf> {
    let mut folders = Vec::new();
    if let Some(programs) = std::env::var_os("APPDATA") {
        folders.push(PathBuf::from(programs).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Some(program_data) = std::env::var_os("ProgramData") {
        folders.push(PathBuf::from(program_data).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    folders
}

fn start_menu_shortcuts() -> std::collections::HashMap<String, String> {
    let mut result = std::collections::HashMap::new();
    for folder in start_menu_folders() {
        let entries: Vec<_> = walkdir::WalkDir::new(folder)
            .max_depth(4)
            .follow_links(false)
            .into_iter()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
            .collect();
        for entry in entries {
            let path = entry.path();
            if !path
                .extension()
                .map(|e| e.eq_ignore_ascii_case("lnk"))
                .unwrap_or(false)
            {
                continue;
            }
            if let Some(stem) = path.file_stem() {
                result
                    .entry(stem.to_string_lossy().to_lowercase())
                    .or_insert_with(|| path.to_string_lossy().into_owned());
            }
        }
    }
    result
}

pub struct StartupItemService;

impl StartupItemService {
    pub fn get_items() -> Vec<StartupItem> {
        #[cfg(not(windows))]
        {
            Vec::new()
        }
        #[cfg(windows)]
        {
            let mut items = Vec::new();
            add_run_items(
                &mut items,
                winreg::enums::HKEY_CURRENT_USER,
                RUN_PATH,
                StartupItemLocation::CurrentUserRun,
                true,
            );
            add_run_items(
                &mut items,
                winreg::enums::HKEY_CURRENT_USER,
                RUN_ONCE_PATH,
                StartupItemLocation::CurrentUserRunOnce,
                true,
            );
            add_run_items(
                &mut items,
                winreg::enums::HKEY_LOCAL_MACHINE,
                RUN_PATH,
                StartupItemLocation::LocalMachineRun,
                true,
            );
            add_run_items(
                &mut items,
                winreg::enums::HKEY_LOCAL_MACHINE,
                RUN_ONCE_PATH,
                StartupItemLocation::LocalMachineRunOnce,
                true,
            );
            if let Some(folder) = startup_folder() {
                add_startup_files(
                    &mut items,
                    &folder,
                    StartupItemLocation::CurrentUserStartup,
                    true,
                );
            }
            if let Some(folder) = common_startup_folder() {
                add_startup_files(
                    &mut items,
                    &folder,
                    StartupItemLocation::CommonStartup,
                    false,
                );
            }
            add_disabled_items(&mut items);
            add_machine_disabled_items(&mut items);
            items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            items
        }
    }

    pub fn disable(item: &StartupItem) -> bool {
        #[cfg(not(windows))]
        {
            let _ = item;
            false
        }
        #[cfg(windows)]
        {
            if !item.is_enabled || !item.can_toggle {
                return false;
            }
            match item.location {
                StartupItemLocation::CurrentUserRun | StartupItemLocation::CurrentUserRunOnce => {
                    disable_run_value(item)
                }
                StartupItemLocation::CurrentUserStartup => item
                    .file_path
                    .as_deref()
                    .map(disable_startup_file)
                    .unwrap_or(false),
                StartupItemLocation::LocalMachineRun | StartupItemLocation::LocalMachineRunOnce => {
                    let Some(value_name) = item.value_name.as_deref() else {
                        return false;
                    };
                    let key = if item.location == StartupItemLocation::LocalMachineRunOnce {
                        MachineStartupKey::RunOnce
                    } else {
                        MachineStartupKey::Run
                    };
                    let request = MachineStartupRequest {
                        action: MachineStartupAction::Disable,
                        key,
                        value_name: value_name.to_owned(),
                        expected_value: Some(item.command.clone()),
                    };
                    MachineStartupService::new().apply(request).success
                }
                _ => false,
            }
        }
    }

    pub fn enable(item: &StartupItem) -> bool {
        #[cfg(not(windows))]
        {
            let _ = item;
            false
        }
        #[cfg(windows)]
        {
            if item.is_enabled || !item.can_toggle {
                return false;
            }
            match item.location {
                StartupItemLocation::DisabledByOpenCleaner => {
                    if let Some(file_path) = item.file_path.as_deref() {
                        return enable_startup_file(file_path);
                    }
                    match (item.registry_path.as_deref(), item.value_name.as_deref()) {
                        (Some(_), Some(_)) => enable_run_value(item),
                        _ => false,
                    }
                }
                StartupItemLocation::DisabledByOpenCleanerMachine => {
                    let Some(value_name) = item.value_name.as_deref() else {
                        return false;
                    };
                    let key = if item.registry_path.as_deref() == Some(RUN_ONCE_PATH) {
                        MachineStartupKey::RunOnce
                    } else {
                        MachineStartupKey::Run
                    };
                    let request = MachineStartupRequest {
                        action: MachineStartupAction::Enable,
                        key,
                        value_name: value_name.to_owned(),
                        expected_value: None,
                    };
                    MachineStartupService::new().apply(request).success
                }
                _ => false,
            }
        }
    }
}

#[cfg(windows)]
fn startup_folder() -> Option<PathBuf> {
    let root = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(crate::paths::appdata_dir);
    Some(root.join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
}

#[cfg(windows)]
fn common_startup_folder() -> Option<PathBuf> {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .map(|p| p.join(r"Microsoft\Windows\Start Menu\Programs\Startup"))
}

#[cfg(windows)]
fn is_executable(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".exe") || lower.ends_with(".com")
}

#[cfg(windows)]
fn add_run_items(
    items: &mut Vec<StartupItem>,
    hive: winreg::HKEY,
    path: &str,
    location: StartupItemLocation,
    can_toggle: bool,
) {
    use winreg::RegKey;
    let Ok(key) = RegKey::predef(hive).open_subkey(path) else {
        return;
    };
    let Ok(values) = key.enum_values().collect::<Result<Vec<_>, _>>() else {
        return;
    };
    for (name, value) in values {
        let command = expand_env(&value.to_string());
        if command.trim().is_empty() {
            continue;
        }
        let executable = IconPathResolver::extract_executable(Some(&command))
            .or_else(|| IconPathResolver::from_start_menu_shortcut(Some(&name)));
        items.push(StartupItem {
            id: format!("{location:?}|{name}"),
            name: name.clone(),
            command,
            location,
            is_enabled: true,
            can_toggle,
            registry_path: Some(path.to_owned()),
            value_name: Some(name),
            file_path: None,
            icon_path: executable.clone(),
            impact: StartupImpactEstimator::estimate(executable.as_deref()),
        });
    }
}

#[cfg(windows)]
fn add_startup_files(
    items: &mut Vec<StartupItem>,
    folder: &Path,
    location: StartupItemLocation,
    can_toggle: bool,
) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.to_lowercase().ends_with(".disabled") || name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let path = entry.path();
        let file_path = path.to_string_lossy().into_owned();
        let icon = IconPathResolver::from_file_path(Some(&file_path));
        let impact = if is_executable(&file_path) {
            StartupImpactEstimator::estimate(Some(&file_path))
        } else {
            StartupImpact::Unknown
        };
        items.push(StartupItem {
            id: format!("{location:?}|{file_path}"),
            name,
            command: file_path.clone(),
            location,
            is_enabled: true,
            can_toggle,
            registry_path: None,
            value_name: None,
            file_path: Some(file_path),
            icon_path: icon,
            impact,
        });
    }
}

#[cfg(windows)]
fn add_disabled_items(items: &mut Vec<StartupItem>) {
    use winreg::RegKey;
    let hkcu = RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    if let Ok(disabled) = hkcu.open_subkey(DISABLED_ROOT) {
        for (subkey, original_path, location) in [
            ("Run", RUN_PATH, StartupItemLocation::CurrentUserRun),
            (
                "RunOnce",
                RUN_ONCE_PATH,
                StartupItemLocation::CurrentUserRunOnce,
            ),
        ] {
            let Ok(key) = disabled.open_subkey(subkey) else {
                continue;
            };
            let Ok(values) = key.enum_values().collect::<Result<Vec<_>, _>>() else {
                continue;
            };
            for (name, value) in values {
                let command = expand_env(&value.to_string());
                if command.trim().is_empty() {
                    continue;
                }
                let executable = IconPathResolver::extract_executable(Some(&command))
                    .or_else(|| IconPathResolver::from_start_menu_shortcut(Some(&name)));
                items.push(StartupItem {
                    id: format!("disabled|{subkey}|{name}"),
                    name: name.clone(),
                    command,
                    location: StartupItemLocation::DisabledByOpenCleaner,
                    is_enabled: false,
                    can_toggle: true,
                    registry_path: Some(original_path.to_owned()),
                    value_name: Some(name),
                    file_path: None,
                    icon_path: executable.clone(),
                    impact: StartupImpactEstimator::estimate(executable.as_deref()),
                });
            }
            let _ = location;
        }
    }

    for (folder, can_toggle) in [(startup_folder(), true), (common_startup_folder(), false)] {
        let Some(folder) = folder else { continue };
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.to_string_lossy().to_lowercase().ends_with(".disabled") {
                continue;
            }
            let file_name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let mut name = file_name[..file_name.len() - ".disabled".len()].to_owned();
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            if let Some(dot) = name.rfind('.') {
                if name[dot..].eq_ignore_ascii_case(".lnk") {
                    name.truncate(dot);
                }
            }
            let file_path = path.to_string_lossy().into_owned();
            let icon = IconPathResolver::from_file_path(Some(&file_path))
                .or_else(|| IconPathResolver::from_start_menu_shortcut(Some(&name)));
            let impact = if is_executable(&file_path) {
                StartupImpactEstimator::estimate(Some(&file_path))
            } else {
                StartupImpact::Unknown
            };
            items.push(StartupItem {
                id: format!("disabled|{file_path}"),
                name,
                command: file_path.clone(),
                location: StartupItemLocation::DisabledByOpenCleaner,
                is_enabled: false,
                can_toggle,
                registry_path: None,
                value_name: None,
                file_path: Some(file_path),
                icon_path: icon,
                impact,
            });
        }
    }
}

#[cfg(windows)]
fn add_machine_disabled_items(items: &mut Vec<StartupItem>) {
    use winreg::RegKey;
    let Ok(disabled) = RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(MachineStartupService::MACHINE_BACKUP_ROOT)
    else {
        return;
    };
    for (subkey, original_path, key_kind) in [
        (
            "Run",
            MachineStartupService::MACHINE_RUN_PATH,
            MachineStartupKey::Run,
        ),
        (
            "RunOnce",
            MachineStartupService::MACHINE_RUN_ONCE_PATH,
            MachineStartupKey::RunOnce,
        ),
    ] {
        let Ok(key) = disabled.open_subkey(subkey) else {
            continue;
        };
        let Ok(values) = key.enum_values().collect::<Result<Vec<_>, _>>() else {
            continue;
        };
        let _ = key_kind;
        for (name, value) in values {
            let command = expand_env(&value.to_string());
            if command.trim().is_empty() {
                continue;
            }
            let executable = IconPathResolver::extract_executable(Some(&command))
                .or_else(|| IconPathResolver::from_start_menu_shortcut(Some(&name)));
            items.push(StartupItem {
                id: format!("disabled-machine|{subkey}|{name}"),
                name: name.clone(),
                command,
                location: StartupItemLocation::DisabledByOpenCleanerMachine,
                is_enabled: false,
                can_toggle: true,
                registry_path: Some(original_path.to_owned()),
                value_name: Some(name),
                file_path: None,
                icon_path: executable.clone(),
                impact: StartupImpactEstimator::estimate(executable.as_deref()),
            });
        }
    }
}

#[cfg(windows)]
fn disable_run_value(item: &StartupItem) -> bool {
    use winreg::RegKey;
    let (Some(path), Some(name)) = (item.registry_path.as_deref(), item.value_name.as_deref())
    else {
        return false;
    };
    let Ok(run) = RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey_with_flags(path, winreg::enums::KEY_WRITE)
    else {
        return false;
    };
    let Ok(raw) = run.get_raw_value(name) else {
        return false;
    };
    let subkey = if path == RUN_PATH { "Run" } else { "RunOnce" };
    let Ok((backup, _)) = RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .create_subkey(&format!(r"{DISABLED_ROOT}\{subkey}"))
    else {
        return false;
    };
    if backup.set_raw_value(name, &raw).is_err() || run.delete_value(name).is_err() {
        return false;
    }
    true
}

#[cfg(windows)]
fn enable_run_value(item: &StartupItem) -> bool {
    use winreg::RegKey;
    let (Some(path), Some(name)) = (item.registry_path.as_deref(), item.value_name.as_deref())
    else {
        return false;
    };
    let subkey = if path == RUN_PATH { "Run" } else { "RunOnce" };
    let Ok(backup) = RegKey::predef(winreg::enums::HKEY_CURRENT_USER).open_subkey_with_flags(
        &format!(r"{DISABLED_ROOT}\{subkey}"),
        winreg::enums::KEY_READ,
    ) else {
        return false;
    };
    let Ok(raw) = backup.get_raw_value(name) else {
        return false;
    };
    let Ok(run) = RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .create_subkey(path)
        .map(|p| p.0)
    else {
        return false;
    };
    if run.set_raw_value(name, &raw).is_err() || backup.delete_value(name).is_err() {
        return false;
    }
    true
}

#[cfg(windows)]
fn disable_startup_file(path: &str) -> bool {
    let source = Path::new(path);
    if !source.is_file() {
        return false;
    }
    let disabled = format!("{path}.disabled");
    if Path::new(&disabled).exists() {
        return false;
    }
    std::fs::rename(source, &disabled).is_ok()
}

#[cfg(windows)]
fn enable_startup_file(path: &str) -> bool {
    if !path.to_lowercase().ends_with(".disabled") || !Path::new(path).is_file() {
        return false;
    }
    let target = &path[..path.len() - ".disabled".len()];
    if Path::new(target).exists() {
        return false;
    }
    std::fs::rename(path, target).is_ok()
}

// ---------------------------------------------------------------------------
// Machine-wide startup service (HKLM)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachineStartupAction {
    Disable = 0,
    Enable = 1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MachineStartupKey {
    Run = 0,
    RunOnce = 1,
}

/// A validated request before any HKLM write, even from an elevated process.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineStartupRequest {
    pub action: MachineStartupAction,
    pub key: MachineStartupKey,
    pub value_name: String,
    pub expected_value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MachineStartupResult {
    pub success: bool,
    pub message: String,
}

pub struct MachineStartupService;

impl MachineStartupService {
    pub const MACHINE_RUN_PATH: &'static str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
    pub const MACHINE_RUN_ONCE_PATH: &'static str =
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\RunOnce";
    pub const MACHINE_BACKUP_ROOT: &'static str = r"SOFTWARE\OpenCleaner\DisabledStartup";
    const MAX_VALUE_NAME_LENGTH: usize = 512;
    const MAX_VALUE_LENGTH: usize = 32_767;

    pub fn new() -> Self {
        Self
    }

    pub fn validate(request: &MachineStartupRequest) -> Result<(), String> {
        let name = &request.value_name;
        if name.trim().is_empty() || name.len() > Self::MAX_VALUE_NAME_LENGTH || name.contains('\0')
        {
            return Err("Nom d'élément invalide.".to_owned());
        }
        if request.action == MachineStartupAction::Disable
            && request
                .expected_value
                .as_ref()
                .map(|v| v.len() > Self::MAX_VALUE_LENGTH)
                .unwrap_or(true)
        {
            return Err("Valeur attendue absente ou trop longue.".to_owned());
        }
        Ok(())
    }

    pub fn apply(&self, request: MachineStartupRequest) -> MachineStartupResult {
        if let Err(message) = Self::validate(&request) {
            return MachineStartupResult {
                success: false,
                message,
            };
        }
        #[cfg(not(windows))]
        {
            MachineStartupResult {
                success: false,
                message: "Droits administrateur requis.".to_owned(),
            }
        }
        #[cfg(windows)]
        {
            let outcome = if request.action == MachineStartupAction::Disable {
                self.disable(&request)
            } else {
                self.enable(&request)
            };
            match outcome {
                Ok(result) => result,
                Err(message) => MachineStartupResult {
                    success: false,
                    message: format!("Droits administrateur requis : {message}"),
                },
            }
        }
    }

    #[cfg(windows)]
    fn target_path(key: MachineStartupKey) -> &'static str {
        if key == MachineStartupKey::RunOnce {
            Self::MACHINE_RUN_ONCE_PATH
        } else {
            Self::MACHINE_RUN_PATH
        }
    }

    #[cfg(windows)]
    fn backup_path(key: MachineStartupKey) -> String {
        let sub = if key == MachineStartupKey::RunOnce {
            "RunOnce"
        } else {
            "Run"
        };
        format!(r"{}\{}", Self::MACHINE_BACKUP_ROOT, sub)
    }

    #[cfg(windows)]
    fn disable(&self, request: &MachineStartupRequest) -> std::io::Result<MachineStartupResult> {
        use winreg::enums::{RegType, REG_EXPAND_SZ, REG_SZ};
        use winreg::RegKey;
        let target_path = Self::target_path(request.key);
        let backup_path = Self::backup_path(request.key);
        let hklm = RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE);
        let Some(target) = hklm
            .open_subkey_with_flags(
                target_path,
                winreg::enums::KEY_READ | winreg::enums::KEY_WRITE,
            )
            .ok()
        else {
            return Ok(MachineStartupResult {
                success: false,
                message: "Clé de démarrage introuvable.".to_owned(),
            });
        };
        let Ok(raw) = target.get_raw_value(&request.value_name) else {
            return Ok(MachineStartupResult {
                success: false,
                message: "Cet élément n'existe plus.".to_owned(),
            });
        };
        if raw.vtype != REG_SZ && raw.vtype != REG_EXPAND_SZ {
            return Ok(MachineStartupResult {
                success: false,
                message: "Type de valeur non pris en charge.".to_owned(),
            });
        }
        let expanded = expand_env(&raw.to_string());
        if Some(expanded.as_str()) != request.expected_value.as_deref() {
            return Ok(MachineStartupResult {
                success: false,
                message: "La commande a changé depuis l'analyse. Actualisez la liste.".to_owned(),
            });
        }
        let (backup, _) = hklm.create_subkey(&backup_path)?;
        if backup.get_raw_value(&request.value_name).is_ok() {
            return Ok(MachineStartupResult {
                success: false,
                message: "Une sauvegarde existe déjà pour cet élément. Réactivez-le d'abord."
                    .to_owned(),
            });
        }
        backup.set_raw_value(&request.value_name, &raw)?;
        let stored = backup.get_raw_value(&request.value_name)?;
        if stored.to_string() != raw.to_string() {
            return Ok(MachineStartupResult {
                success: false,
                message: "La sauvegarde n'a pas pu être vérifiée.".to_owned(),
            });
        }
        if let Err(error) = target.delete_value(&request.value_name) {
            let _ = backup.delete_value(&request.value_name);
            return Err(error);
        }
        if target.get_raw_value(&request.value_name).is_ok() {
            return Ok(MachineStartupResult {
                success: false,
                message: "La valeur n'a pas pu être supprimée.".to_owned(),
            });
        }
        let _ = RegType::REG_NONE;
        Ok(MachineStartupResult {
            success: true,
            message: "Élément désactivé. Sauvegarde conservée dans le registre.".to_owned(),
        })
    }

    #[cfg(windows)]
    fn enable(&self, request: &MachineStartupRequest) -> std::io::Result<MachineStartupResult> {
        use winreg::enums::{REG_EXPAND_SZ, REG_SZ};
        use winreg::RegKey;
        let target_path = Self::target_path(request.key);
        let backup_path = Self::backup_path(request.key);
        let hklm = RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE);
        let Ok(backup) = hklm.open_subkey_with_flags(
            &backup_path,
            winreg::enums::KEY_READ | winreg::enums::KEY_WRITE,
        ) else {
            return Ok(MachineStartupResult {
                success: false,
                message: "Aucune sauvegarde pour cet élément.".to_owned(),
            });
        };
        let Ok(raw) = backup.get_raw_value(&request.value_name) else {
            return Ok(MachineStartupResult {
                success: false,
                message: "Aucune sauvegarde pour cet élément.".to_owned(),
            });
        };
        if raw.vtype != REG_SZ && raw.vtype != REG_EXPAND_SZ {
            return Ok(MachineStartupResult {
                success: false,
                message: "Type de sauvegarde non pris en charge.".to_owned(),
            });
        }
        let (target, _) = hklm.create_subkey(target_path)?;
        if target.get_raw_value(&request.value_name).is_ok() {
            return Ok(MachineStartupResult {
                success: false,
                message: "Un élément du même nom existe déjà au démarrage. Supprimez-le ou renommez-le d'abord.".to_owned(),
            });
        }
        target.set_raw_value(&request.value_name, &raw)?;
        let restored = target.get_raw_value(&request.value_name)?;
        if restored.to_string() != raw.to_string() {
            return Ok(MachineStartupResult {
                success: false,
                message: "La réactivation n'a pas pu être vérifiée.".to_owned(),
            });
        }
        backup.delete_value(&request.value_name)?;
        Ok(MachineStartupResult {
            success: true,
            message: "Élément réactivé au démarrage.".to_owned(),
        })
    }
}

impl Default for MachineStartupService {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classify_temporary_and_download_paths_are_high() {
        assert_eq!(
            StartupImpactEstimator::classify(1, r"C:\Users\me\AppData\Local\Temp\tool.exe"),
            StartupImpact::High
        );
        assert_eq!(
            StartupImpactEstimator::classify(1, r"C:\Users\me\Downloads\tool.exe"),
            StartupImpact::High
        );
    }

    #[test]
    fn classify_user_writable_threshold() {
        let appdata = r"C:\Users\me\AppData\Local\Apps\tool.exe";
        assert_eq!(
            StartupImpactEstimator::classify(4 * 1024 * 1024, appdata),
            StartupImpact::Medium
        );
        assert_eq!(
            StartupImpactEstimator::classify(5 * 1024 * 1024, appdata),
            StartupImpact::High
        );
    }

    #[test]
    fn classify_generic_thresholds() {
        let system = r"C:\Program Files\Vendor\tool.exe";
        assert_eq!(
            StartupImpactEstimator::classify(1024, system),
            StartupImpact::Low
        );
        assert_eq!(
            StartupImpactEstimator::classify(4 * 1024 * 1024, system),
            StartupImpact::Medium
        );
        assert_eq!(
            StartupImpactEstimator::classify(20 * 1024 * 1024, system),
            StartupImpact::High
        );
        assert_eq!(
            StartupImpactEstimator::classify(-1, system),
            StartupImpact::Unknown
        );
    }

    #[test]
    fn labels_and_status_are_french() {
        assert_eq!(StartupImpactEstimator::label(StartupImpact::High), "élevé");
        assert_eq!(
            StartupImpactEstimator::label(StartupImpact::Unknown),
            "inconnu"
        );
        let item = StartupItem {
            id: "x".into(),
            name: "x".into(),
            command: "x".into(),
            location: StartupItemLocation::CurrentUserRun,
            is_enabled: true,
            can_toggle: true,
            registry_path: None,
            value_name: None,
            file_path: None,
            icon_path: None,
            impact: StartupImpact::Low,
        };
        assert_eq!(item.status_label(), "Activé");
        assert_eq!(item.impact_label(), "Impact estimé : faible");
        assert_eq!(item.location_label(), "HKCU · Run");
        assert!(!item.is_machine());
    }

    #[test]
    fn machine_request_validation() {
        let mut request = MachineStartupRequest {
            action: MachineStartupAction::Disable,
            key: MachineStartupKey::Run,
            value_name: "Tool".into(),
            expected_value: Some("C:\\tool.exe".into()),
        };
        assert!(MachineStartupService::validate(&request).is_ok());
        request.value_name = String::new();
        assert!(MachineStartupService::validate(&request).is_err());
        request.value_name = "Tool".into();
        request.expected_value = None;
        assert!(MachineStartupService::validate(&request).is_err());
    }
}

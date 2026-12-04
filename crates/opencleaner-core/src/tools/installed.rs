//! Installed-program registry enumeration and disk-space attribution.
//! Ports of `InstalledProgramService.cs` and `InstalledSpaceMapper.cs`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use opencleaner_contracts::SizeFormatter;
use serde::{Deserialize, Serialize};

use crate::tools::startup::IconPathResolver;
use crate::tools::{expand_env, DiskUsageNode};

const UNINSTALL_PATH: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstalledProgram {
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    pub install_location: Option<String>,
    pub uninstall_string: Option<String>,
    pub estimated_size_bytes: Option<i64>,
    pub machine_wide: bool,
    pub is_64_bit: bool,
    pub icon_path: Option<String>,
}

impl InstalledProgram {
    pub fn can_uninstall(&self) -> bool {
        self.uninstall_string
            .as_ref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    }

    pub fn size_label(&self) -> String {
        match self.estimated_size_bytes {
            Some(size) if size > 0 => SizeFormatter::format(size),
            _ => String::new(),
        }
    }

    pub fn source_label(&self) -> &'static str {
        if self.machine_wide {
            "Ordinateur"
        } else {
            "Utilisateur"
        }
    }
}

pub struct InstalledProgramService;

impl InstalledProgramService {
    pub fn get_installed_programs() -> Vec<InstalledProgram> {
        #[cfg(not(windows))]
        {
            Vec::new()
        }
        #[cfg(windows)]
        {
            use winreg::enums::{
                HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
            };
            let mut programs: Vec<InstalledProgram> = Vec::new();
            let mut seen = HashSet::new();
            for (hive, view, machine_wide, is_64_bit) in [
                (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY, true, true),
                (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY, true, false),
                (HKEY_CURRENT_USER, KEY_READ | KEY_WOW64_64KEY, false, true),
                (HKEY_CURRENT_USER, KEY_READ | KEY_WOW64_32KEY, false, false),
            ] {
                add_hive(
                    &mut programs,
                    &mut seen,
                    hive,
                    view,
                    machine_wide,
                    is_64_bit,
                );
            }
            programs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            programs
        }
    }

    /// Launches the official uninstall command from the selected registry
    /// entry. The executable token is started directly (no `cmd.exe /c`), and
    /// spawn errors are returned to the caller.
    pub fn launch_uninstall(program: &InstalledProgram) -> Result<(), String> {
        if !program.can_uninstall() {
            return Err("Aucune commande de désinstallation officielle.".to_owned());
        }
        let command = program
            .uninstall_string
            .as_deref()
            .ok_or_else(|| "Aucune commande de désinstallation officielle.".to_owned())?
            .trim();
        if command.is_empty() {
            return Err("Aucune commande de désinstallation officielle.".to_owned());
        }
        let (executable, arguments) = split_uninstall_command(command)?;
        let executable = crate::tools::expand_env(&executable);
        let path = PathBuf::from(&executable);
        if executable.contains(['\\', '/']) && !path.is_file() {
            return Err(format!(
                "Le désinstalleur officiel est introuvable : {}",
                path.display()
            ));
        }
        let mut process = std::process::Command::new(&executable);
        if !arguments.is_empty() {
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                process.raw_arg(arguments);
            }
            #[cfg(not(windows))]
            {
                process.arg(arguments);
            }
        }
        if let Some(dir) = program
            .install_location
            .as_deref()
            .filter(|p| !p.is_empty() && Path::new(p).is_dir())
        {
            process.current_dir(dir);
        }
        process.spawn().map(|_| ()).map_err(|error| {
            format!(
                "Lancement du désinstalleur officiel impossible ({}): {error}",
                executable
            )
        })
    }
}

/// Splits `"C:\Program Files\App\uninstall.exe" /S` without invoking a shell.
pub fn split_uninstall_command(command: &str) -> Result<(String, String), String> {
    let trimmed = command.trim();
    if trimmed.is_empty() {
        return Err("Commande de désinstallation vide.".to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix('"') {
        let end = rest
            .find('"')
            .ok_or_else(|| "Guillemet non fermé dans la commande de désinstallation.".to_owned())?;
        let executable = rest[..end].to_owned();
        let arguments = rest[end + 1..].trim().to_owned();
        if executable.is_empty() {
            return Err("Commande de désinstallation invalide.".to_owned());
        }
        return Ok((executable, arguments));
    }
    let split = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let executable = trimmed[..split].to_owned();
    let arguments = trimmed[split..].trim().to_owned();
    if executable.is_empty() {
        return Err("Commande de désinstallation invalide.".to_owned());
    }
    Ok((executable, arguments))
}

#[cfg(windows)]
fn add_hive(
    programs: &mut Vec<InstalledProgram>,
    seen: &mut HashSet<String>,
    hive: winreg::HKEY,
    view: u32,
    machine_wide: bool,
    is_64_bit: bool,
) {
    use winreg::RegKey;
    let Ok(base) = RegKey::predef(hive).open_subkey_with_flags(UNINSTALL_PATH, view) else {
        return;
    };
    for subkey in base.enum_keys().filter_map(|k| k.ok()) {
        let Ok(key) = base.open_subkey_with_flags(&subkey, view) else {
            continue;
        };
        let Some(program) = read_program(&key, machine_wide, is_64_bit) else {
            continue;
        };
        let id = format!(
            "{}|{}|{}",
            program.name,
            program.version.as_deref().unwrap_or(""),
            program.publisher.as_deref().unwrap_or("")
        );
        if seen.insert(id.to_lowercase()) {
            programs.push(program);
        }
    }
}

#[cfg(windows)]
fn read_program(
    key: &winreg::RegKey,
    machine_wide: bool,
    is_64_bit: bool,
) -> Option<InstalledProgram> {
    let name = key.get_value::<String, _>("DisplayName").ok()?;
    let name = name.trim().to_owned();
    if name.is_empty() {
        return None;
    }
    if read_int(key, "SystemComponent") == Some(1) {
        return None;
    }
    if key.get_raw_value("ParentKeyName").is_ok() {
        return None;
    }
    if let Ok(release_type) = key.get_value::<String, _>("ReleaseType") {
        let release_type = release_type.to_lowercase();
        if matches!(
            release_type.as_str(),
            "update" | "hotfix" | "security update"
        ) {
            return None;
        }
    }

    let size = read_int(key, "EstimatedSize")
        .filter(|v| *v > 0)
        .map(|v| v as i64 * 1024);
    let uninstall_string = key
        .get_value::<String, _>("UninstallString")
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty());
    let display_icon = key.get_value::<String, _>("DisplayIcon").ok();
    let mut icon_path =
        IconPathResolver::from_display_icon(display_icon.as_deref(), uninstall_string.as_deref());
    if icon_path.is_none() {
        icon_path = IconPathResolver::from_start_menu_shortcut(Some(&name));
    }
    Some(InstalledProgram {
        name,
        version: key
            .get_value::<String, _>("DisplayVersion")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty()),
        publisher: key
            .get_value::<String, _>("Publisher")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty()),
        install_location: key
            .get_value::<String, _>("InstallLocation")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty()),
        uninstall_string,
        estimated_size_bytes: size,
        machine_wide,
        is_64_bit,
        icon_path,
    })
}

#[cfg(windows)]
fn read_int(key: &winreg::RegKey, name: &str) -> Option<i32> {
    if let Ok(value) = key.get_value::<u32, _>(name) {
        return Some(value as i32);
    }
    if let Ok(value) = key.get_value::<u64, _>(name) {
        return Some(value as i32);
    }
    key.get_value::<String, _>(name).ok()?.trim().parse().ok()
}

#[cfg(all(test, windows))]
#[test]
fn uninstall_command_is_split_without_a_shell() {
    let (exe, args) =
        split_uninstall_command(r#""C:\Program Files\App\uninstall.exe" /S /norestart"#).unwrap();
    assert_eq!(exe, r"C:\Program Files\App\uninstall.exe");
    assert_eq!(args, "/S /norestart");

    let (exe, args) = split_uninstall_command("MsiExec.exe /X{1234}").unwrap();
    assert_eq!(exe, "MsiExec.exe");
    assert_eq!(args, "/X{1234}");

    assert!(split_uninstall_command("").is_err());
    assert!(split_uninstall_command("\"unterminated").is_err());
}

#[cfg(windows)]
#[test]
fn official_uninstaller_process_is_launched_directly() {
    let comspec = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".to_owned());
    let program = InstalledProgram {
        name: "Fixture".to_owned(),
        version: None,
        publisher: None,
        install_location: None,
        uninstall_string: Some(format!("\"{comspec}\" /c exit 0")),
        estimated_size_bytes: None,
        machine_wide: false,
        is_64_bit: true,
        icon_path: None,
    };
    InstalledProgramService::launch_uninstall(&program).unwrap();
}

#[cfg(windows)]
#[test]
fn missing_uninstaller_is_reported_before_spawn() {
    let program = InstalledProgram {
        name: "Fixture".to_owned(),
        version: None,
        publisher: None,
        install_location: None,
        uninstall_string: Some(r#""C:\__does_not_exist__\uninstall.exe" /S"#.to_owned()),
        estimated_size_bytes: None,
        machine_wide: false,
        is_64_bit: true,
        icon_path: None,
    };
    let error = InstalledProgramService::launch_uninstall(&program).unwrap_err();
    assert!(error.contains("introuvable"), "{error}");
}

/// Space attributed to an installed application, measured in the scanned tree
/// or estimated from the registry (clearly marked as such).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InstalledSpaceEntry {
    pub name: String,
    pub publisher: Option<String>,
    pub location: String,
    pub size: i64,
    pub measured: bool,
}

impl InstalledSpaceEntry {
    pub fn estimated(&self) -> bool {
        !self.measured
    }
}

pub struct InstalledSpaceMapper;

impl InstalledSpaceMapper {
    /// Correlates install locations with the already scanned tree. No extra
    /// disk access: a directory absent from the scan falls back to the size
    /// declared in the registry, marked as estimated.
    pub fn map(
        root: &DiskUsageNode,
        programs: &[InstalledProgram],
        max_entries: usize,
    ) -> Vec<InstalledSpaceEntry> {
        if max_entries == 0 {
            return Vec::new();
        }
        let Some(root_path) = normalize_path(&root.full_path) else {
            return Vec::new();
        };
        let mut entries = Vec::new();
        for program in programs {
            if program.name.trim().is_empty() {
                continue;
            }
            let Some(raw_location) = program.install_location.as_deref() else {
                continue;
            };
            let Some(location) = normalize_path(raw_location) else {
                continue;
            };
            if !is_under_root(&root_path, &location) || location.eq_ignore_ascii_case(&root_path) {
                continue;
            }
            let node = find_node(root, &root_path, &location);
            let size = node
                .map(|n| n.size)
                .or(program.estimated_size_bytes)
                .unwrap_or(0);
            if size <= 0 {
                continue;
            }
            entries.push(InstalledSpaceEntry {
                name: program.name.trim().to_owned(),
                publisher: program.publisher.clone(),
                location,
                size,
                measured: node.is_some(),
            });
        }
        entries.sort_by(|a, b| {
            b.size
                .cmp(&a.size)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        entries.truncate(max_entries);
        entries
    }
}

fn normalize_path(input: &str) -> Option<String> {
    let expanded = expand_env(input.trim().trim_matches('"'));
    if expanded.is_empty() {
        return None;
    }
    let mut value = expanded.replace('/', "\\");
    let bytes = value.as_bytes();
    let absolute = (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\')
        || value.starts_with("\\\\");
    if !absolute {
        let path = std::path::absolute(&value).ok()?;
        value = path.to_string_lossy().replace('/', "\\");
    }
    if value.len() >= 2 && value.as_bytes()[1] == b':' {
        value = format!("{}{}", value[..1].to_uppercase(), &value[1..]);
    }
    while value.len() > 3 && value.ends_with('\\') {
        value.pop();
    }
    (!value.is_empty()).then_some(value)
}

fn is_under_root(root: &str, candidate: &str) -> bool {
    if candidate.eq_ignore_ascii_case(root) {
        return true;
    }
    let prefix = if root.ends_with('\\') {
        root.to_owned()
    } else {
        format!("{root}\\")
    };
    candidate.len() > prefix.len() && candidate[..prefix.len()].eq_ignore_ascii_case(&prefix)
}

fn find_node<'a>(
    root: &'a DiskUsageNode,
    root_path: &str,
    location: &str,
) -> Option<&'a DiskUsageNode> {
    let relative = if location.eq_ignore_ascii_case(root_path) {
        ""
    } else {
        let prefix_len = root_path.len() + if root_path.ends_with('\\') { 0 } else { 1 };
        location.get(prefix_len..)?
    };
    let mut node = root;
    for segment in relative.split('\\').filter(|s| !s.is_empty()) {
        node = node
            .children
            .iter()
            .find(|child| !child.is_file && child.name.eq_ignore_ascii_case(segment))?;
    }
    Some(node)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, full_path: &str, size: i64, children: Vec<DiskUsageNode>) -> DiskUsageNode {
        let mut n = DiskUsageNode::aggregate(name, full_path, false, size, false);
        n.children = children;
        n
    }

    fn program(name: &str, location: &str, estimated: i64) -> InstalledProgram {
        InstalledProgram {
            name: name.to_owned(),
            version: Some("1.0".to_owned()),
            publisher: Some("Éditeur".to_owned()),
            install_location: Some(location.to_owned()),
            uninstall_string: None,
            estimated_size_bytes: Some(estimated),
            machine_wide: true,
            is_64_bit: true,
            icon_path: None,
        }
    }

    fn tree() -> DiskUsageNode {
        node(
            "C:",
            r"C:\",
            0,
            vec![
                node(
                    "Program Files",
                    r"C:\Program Files",
                    0,
                    vec![
                        node("Chrome", r"C:\Program Files\Chrome", 500, vec![]),
                        node("Missing", r"C:\Program Files\Missing", 999, vec![]),
                    ],
                ),
                node("Users", r"C:\Users", 100, vec![]),
            ],
        )
    }

    #[test]
    fn maps_measured_directories() {
        let root = tree();
        let programs = vec![program("Chrome", r"C:\Program Files\Chrome", 123)];
        let entries = InstalledSpaceMapper::map(&root, &programs, 200);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].size, 500);
        assert!(entries[0].measured);
        assert!(!entries[0].estimated());
    }

    #[test]
    fn falls_back_to_estimated_size_when_not_scanned() {
        let root = tree();
        let programs = vec![
            program("Chrome", r"C:\Program Files\Chrome", 123),
            program("Ghost", r"C:\Program Files\Absent", 700),
        ];
        let entries = InstalledSpaceMapper::map(&root, &programs, 200);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].name, "Ghost");
        assert_eq!(entries[0].size, 700);
        assert!(entries[0].estimated());
    }

    #[test]
    fn ignores_root_and_locations_outside_scan() {
        let root = tree();
        let programs = vec![
            program("Whole", r"C:\", 9999),
            program("OtherDrive", r"D:\Apps\Other", 42),
            program("NoLocation", "", 42),
        ];
        assert!(InstalledSpaceMapper::map(&root, &programs, 200).is_empty());
        assert!(InstalledSpaceMapper::map(&root, &programs, 0).is_empty());
    }

    #[test]
    fn path_normalization_expands_and_compares_case_insensitively() {
        let root = node(
            "root",
            r"c:\program files",
            0,
            vec![node("App", r"c:\program files\App", 321, vec![])],
        );
        let programs = vec![program("App", r"C:/Program Files/App/", 1)];
        let entries = InstalledSpaceMapper::map(&root, &programs, 10);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].size, 321);
    }
}

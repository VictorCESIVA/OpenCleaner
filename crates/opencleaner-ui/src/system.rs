//! Thin, dependency-free system helpers: disk space, registry readers and the
//! winget command. All are best-effort and degrade gracefully off Windows.

use std::{path::Path, process::Command};

#[derive(Debug, Clone, serde::Serialize)]
pub struct StartupEntry {
    pub name: String,
    pub command: String,
    pub location: String,
    pub hive: String,
    pub impact: &'static str,
    pub value_type: String,
    /// Registry path where the value currently lives.
    pub registry_key: String,
    /// Registry path used when re-enabling a disabled value.
    pub restore_key: String,
}

/// (free bytes, total bytes) for a drive root such as `C:\`.
pub fn disk_space(drive: &str) -> Option<(i64, i64)> {
    #[cfg(windows)]
    {
        #[link(name = "kernel32")]
        extern "system" {
            fn GetDiskFreeSpaceExW(
                directory: *const u16,
                free_available: *mut u64,
                total_bytes: *mut u64,
                total_free: *mut u64,
            ) -> i32;
        }
        let root = format!("{}\\", drive.trim_end_matches('\\'));
        let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
        let mut free = 0u64;
        let mut total = 0u64;
        let mut total_free = 0u64;
        let ok =
            unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, &mut total_free) };
        if ok == 0 {
            None
        } else {
            Some((
                free.min(i64::MAX as u64) as i64,
                total.min(i64::MAX as u64) as i64,
            ))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = drive;
        None
    }
}

pub fn list_drives() -> Vec<String> {
    let mut drives = Vec::new();
    for byte in b'A'..=b'Z' {
        let root = format!("{}:\\", byte as char);
        if Path::new(&root).is_dir() {
            drives.push(root);
        }
    }
    if drives.is_empty() {
        drives.push("/".to_owned());
    }
    drives
}

pub fn system_drive() -> String {
    std::env::var("SystemDrive")
        .map(|drive| format!("{drive}\\"))
        .unwrap_or_else(|_| "C:\\".to_owned())
}

fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let output = command.args(args).output().ok()?;
    if !output.status.success() && output.stdout.is_empty() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

const RUN_HKCU: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUNONCE_HKCU: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce";
const RUN_HKLM: &str = r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_DISABLED: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run-";
const DISABLED_BACKUP: &str = r"HKCU\Software\OpenCleaner\DisabledStartup\Run";

fn impact_of(command: &str) -> &'static str {
    let lower = command.to_lowercase();
    if ["onedrive", "dropbox", "adobe", "steam", "discord", "skype"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "high"
    } else if ["ctfmon", "security", "defender", "audio", "synaptics"]
        .iter()
        .any(|k| lower.contains(k))
    {
        "low"
    } else {
        "medium"
    }
}

fn parse_reg_query_line(line: &str) -> Option<(String, String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() || trimmed.starts_with("HKEY") {
        return None;
    }
    if let Some((name, rest)) = trimmed.split_once("    ") {
        let rest = rest.trim_start();
        if let Some((kind, command)) = rest.split_once("    ") {
            let name = name.trim();
            let kind = kind.trim();
            let command = command.trim();
            if !name.is_empty() && !kind.is_empty() && !command.is_empty() {
                return Some((name.to_owned(), kind.to_owned(), command.to_owned()));
            }
        }
        let mut parts = rest.splitn(2, char::is_whitespace);
        let kind = parts.next().unwrap_or("").trim();
        let command = parts.next().unwrap_or("").trim();
        let name = name.trim();
        if !name.is_empty() && kind.starts_with("REG_") && !command.is_empty() {
            return Some((name.to_owned(), kind.to_owned(), command.to_owned()));
        }
    }
    let mut parts = trimmed.splitn(3, char::is_whitespace);
    let name = parts.next().unwrap_or("").trim();
    let kind = parts.next().unwrap_or("").trim();
    let command = parts.next().unwrap_or("").trim();
    if name.is_empty() || command.is_empty() {
        return None;
    }
    Some((name.to_owned(), kind.to_owned(), command.to_owned()))
}

pub fn startup_entries() -> Vec<StartupEntry> {
    let mut entries = Vec::new();
    for (hive, key, restore) in [
        ("HKCU", RUN_HKCU, RUN_HKCU),
        ("HKCU", RUNONCE_HKCU, RUNONCE_HKCU),
        ("HKLM", RUN_HKLM, RUN_HKLM),
    ] {
        if let Some(output) = command_output("reg", &["query", key]) {
            for line in output.lines() {
                let Some((name, kind, command)) = parse_reg_query_line(line) else {
                    continue;
                };
                entries.push(StartupEntry {
                    name: name.clone(),
                    command: command.clone(),
                    location: key.to_owned(),
                    hive: hive.to_owned(),
                    impact: impact_of(&command),
                    value_type: kind,
                    registry_key: key.to_owned(),
                    restore_key: restore.to_owned(),
                });
            }
        }
    }
    entries
}

/// Entries disabled by OpenCleaner, including the legacy `Run-` location.
pub fn startup_entries_disabled() -> Vec<StartupEntry> {
    let mut entries = Vec::new();
    for (key, restore) in [
        (DISABLED_BACKUP, RUN_HKCU),
        (RUN_DISABLED, RUN_HKCU),
        (
            r"HKCU\Software\OpenCleaner\DisabledStartup\RunOnce",
            RUNONCE_HKCU,
        ),
    ] {
        if let Some(output) = command_output("reg", &["query", key]) {
            for line in output.lines() {
                let Some((name, kind, command)) = parse_reg_query_line(line) else {
                    continue;
                };
                entries.push(StartupEntry {
                    name: name.clone(),
                    command: command.clone(),
                    location: key.to_owned(),
                    hive: "HKCU".to_owned(),
                    impact: impact_of(&command),
                    value_type: kind,
                    registry_key: key.to_owned(),
                    restore_key: restore.to_owned(),
                });
            }
        }
    }
    entries
}

#[cfg(windows)]
fn raw_to_display(value: &winreg::RegValue) -> String {
    use winreg::enums::RegType;
    match value.vtype {
        RegType::REG_SZ | RegType::REG_EXPAND_SZ => {
            let mut wide: Vec<u16> = value
                .bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            while wide.last() == Some(&0) {
                wide.pop();
            }
            String::from_utf16_lossy(&wide)
        }
        RegType::REG_MULTI_SZ => {
            let mut wide: Vec<u16> = value
                .bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            while wide.last() == Some(&0) {
                wide.pop();
            }
            String::from_utf16_lossy(&wide)
        }
        _ => String::from_utf8_lossy(&value.bytes).into_owned(),
    }
}

#[cfg(windows)]
fn registry_root(hive: &str) -> Result<winreg::RegKey, String> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;
    match hive {
        "HKCU" => Ok(RegKey::predef(winreg::enums::HKEY_CURRENT_USER)),
        "HKLM" => Ok(RegKey::predef(HKEY_LOCAL_MACHINE)),
        _ => Err(format!("Ruche inconnue : {hive}")),
    }
}

#[cfg(windows)]
fn split_registry_path(path: &str) -> Result<(&str, String), String> {
    let mut parts = path.splitn(2, '\\');
    let hive = parts.next().unwrap_or("");
    let subkey = parts
        .next()
        .ok_or_else(|| format!("Chemin de registre invalide : {path}"))?;
    if hive != "HKCU" && hive != "HKLM" {
        return Err(format!("Chemin de registre invalide : {path}"));
    }
    Ok((hive, subkey.to_owned()))
}

#[cfg(windows)]
fn read_raw(path: &str, name: &str) -> Result<winreg::RegValue, String> {
    use winreg::enums::KEY_READ;
    let (hive, subkey) = split_registry_path(path)?;
    let key = registry_root(hive)?
        .open_subkey_with_flags(&subkey, KEY_READ)
        .map_err(|e| format!("Lecture du démarrage impossible : {e}"))?;
    key.get_raw_value(name)
        .map_err(|e| format!("Valeur de démarrage introuvable : {e}"))
}

#[cfg(windows)]
fn write_raw(path: &str, name: &str, value: &winreg::RegValue) -> Result<(), String> {
    use winreg::enums::{KEY_READ, KEY_WRITE};
    let (hive, subkey) = split_registry_path(path)?;
    let mut parent = registry_root(hive)?;
    for segment in subkey.split('\\').filter(|segment| !segment.is_empty()) {
        parent = parent
            .create_subkey(segment)
            .map_err(|e| format!("Écriture du démarrage impossible : {e}"))?
            .0;
    }
    parent
        .set_raw_value(name, value)
        .map_err(|e| format!("Écriture du démarrage impossible : {e}"))?;
    // Verify the exact raw value before the caller removes the original.
    let check = registry_root(hive)?
        .open_subkey_with_flags(&subkey, KEY_READ | KEY_WRITE)
        .map_err(|e| format!("Vérification du démarrage impossible : {e}"))?;
    let written = check
        .get_raw_value(name)
        .map_err(|e| format!("Vérification du démarrage impossible : {e}"))?;
    if written.bytes != value.bytes || written.vtype != value.vtype {
        return Err("La valeur de démarrage écrite ne correspond pas à l'original.".to_owned());
    }
    Ok(())
}

#[cfg(windows)]
fn delete_value(path: &str, name: &str) -> Result<(), String> {
    use winreg::enums::{KEY_READ, KEY_WRITE};
    let (hive, subkey) = split_registry_path(path)?;
    let key = registry_root(hive)?
        .open_subkey_with_flags(&subkey, KEY_READ | KEY_WRITE)
        .map_err(|e| format!("Suppression du démarrage impossible : {e}"))?;
    key.delete_value(name)
        .map_err(|e| format!("Suppression du démarrage impossible : {e}"))
}

#[cfg(windows)]
fn move_startup_value(
    entry: &StartupEntry,
    destination: &str,
    remove_from: &str,
) -> Result<(), String> {
    let value = read_raw(remove_from, &entry.name)?;
    let display = raw_to_display(&value);
    if !display.trim().is_empty() && !display.eq_ignore_ascii_case(&entry.command) {
        return Err(
            "La valeur de démarrage a changé depuis l'inventaire ; aucune modification.".to_owned(),
        );
    }
    write_raw(destination, &entry.name, &value)?;
    if let Err(error) = delete_value(remove_from, &entry.name) {
        // Roll back the copy so the user keeps exactly one entry.
        let _ = delete_value(destination, &entry.name);
        return Err(error);
    }
    Ok(())
}

/// Enable or disable a HKCU startup entry. The raw registry value (bytes and
/// type) is copied to a verified destination before the source is deleted.
pub fn set_startup(entry: &StartupEntry, enable: bool) -> Result<(), String> {
    if entry.hive != "HKCU" {
        return Err(
            "La modification du démarrage HKLM nécessite les droits administrateur.".to_owned(),
        );
    }
    #[cfg(not(windows))]
    {
        let _ = enable;
        return Err("Le registre Windows n'est pas disponible.".to_owned());
    }
    #[cfg(windows)]
    {
        let (destination, remove_from) = if enable {
            (entry.restore_key.as_str(), entry.registry_key.as_str())
        } else {
            let subkey = if entry.registry_key.eq_ignore_ascii_case(RUNONCE_HKCU) {
                r"HKCU\Software\OpenCleaner\DisabledStartup\RunOnce"
            } else {
                DISABLED_BACKUP
            };
            (subkey, entry.registry_key.as_str())
        };
        move_startup_value(entry, destination, remove_from)
    }
}

#[cfg(all(windows, test))]
mod tests {
    use super::*;

    #[test]
    fn fake_startup_entry_roundtrip_preserves_value_and_type() {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::{RegKey, RegValue};
        let run_path = r"HKCU\Software\OpenCleaner\Tests\Startup\Run";
        let disabled_path = r"HKCU\Software\OpenCleaner\Tests\Startup\Disabled\Run";
        let name = "OpenCleanerStartupFixture";
        let command = r"%SystemRoot%\fixture.exe --startup";
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let _ = delete_value(run_path, name);
        let _ = delete_value(disabled_path, name);
        let (run, _) = root
            .create_subkey(r"Software\OpenCleaner\Tests\Startup\Run")
            .unwrap();
        let bytes: Vec<u8> = command
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        let value = RegValue {
            bytes,
            vtype: winreg::enums::RegType::REG_EXPAND_SZ,
        };
        run.set_raw_value(name, &value).unwrap();

        let entry = StartupEntry {
            name: name.to_owned(),
            command: command.to_owned(),
            location: run_path.to_owned(),
            hive: "HKCU".to_owned(),
            impact: "low",
            value_type: "REG_EXPAND_SZ".to_owned(),
            registry_key: run_path.to_owned(),
            restore_key: run_path.to_owned(),
        };
        assert!(move_startup_value(&entry, disabled_path, run_path).is_ok());
        assert!(read_raw(run_path, name).is_err());
        let disabled = read_raw(disabled_path, name).unwrap();
        assert_eq!(disabled.vtype, value.vtype);
        assert_eq!(disabled.bytes, value.bytes);

        let enabled = move_startup_value(&entry, run_path, disabled_path);
        assert!(enabled.is_ok(), "{enabled:?}");
        let restored = read_raw(run_path, name).unwrap();
        assert_eq!(restored.vtype, value.vtype);
        assert_eq!(restored.bytes, value.bytes);
        assert!(read_raw(disabled_path, name).is_err());

        delete_value(run_path, name).unwrap();
        let _ = root.delete_subkey_all(r"Software\OpenCleaner\Tests\Startup\Disabled\Run");
        let _ = root.delete_subkey_all(r"Software\OpenCleaner\Tests\Startup\Disabled");
        let _ = root.delete_subkey_all(r"Software\OpenCleaner\Tests\Startup\Run");
        let _ = root.delete_subkey_all(r"Software\OpenCleaner\Tests\Startup");
    }

    #[test]
    fn raw_registry_copy_preserves_type_and_value() {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::{RegKey, RegValue};
        let source_path = r"HKCU\Software\OpenCleaner\Tests\Raw\Run";
        let destination_path = r"HKCU\Software\OpenCleaner\Tests\Raw\Disabled\Run";
        let name = "OpenCleanerFixture";
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let (source, _) = root
            .create_subkey(r"Software\OpenCleaner\Tests\Raw\Run")
            .unwrap();
        let bytes: Vec<u8> = "%SystemRoot%\\fixture.exe --arg"
            .encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        let value = RegValue {
            bytes,
            vtype: winreg::enums::RegType::REG_EXPAND_SZ,
        };
        source.set_raw_value(name, &value).unwrap();

        let copied = read_raw(source_path, name).unwrap();
        write_raw(destination_path, name, &copied).unwrap();
        let destination = read_raw(destination_path, name).unwrap();
        assert_eq!(destination.vtype, value.vtype);
        assert_eq!(destination.bytes, value.bytes);
        assert_eq!(
            raw_to_display(&destination),
            r"%SystemRoot%\fixture.exe --arg"
        );

        delete_value(source_path, name).unwrap();
        delete_value(destination_path, name).unwrap();
        let _ = root.delete_subkey_all(r"Software\OpenCleaner\Tests\Raw\Run");
        let _ = root.delete_subkey_all(r"Software\OpenCleaner\Tests\Raw\Disabled\Run");
        let _ = root.delete_subkey_all(r"Software\OpenCleaner\Tests\Raw\Disabled");
        let _ = root.delete_subkey_all(r"Software\OpenCleaner\Tests\Raw");
    }

    #[test]
    fn parse_reg_query_line_preserves_command_without_reg_type_prefix() {
        let line = r#"    Discord    REG_SZ    "C:\Users\noela\AppData\Local\Discord\Update.exe" --processStart Discord.exe"#;
        let parsed = parse_reg_query_line(line).expect("should parse reg query line");
        assert_eq!(
            parsed,
            (
                "Discord".to_owned(),
                "REG_SZ".to_owned(),
                r#""C:\Users\noela\AppData\Local\Discord\Update.exe" --processStart Discord.exe"#
                    .to_owned()
            )
        );
    }
}

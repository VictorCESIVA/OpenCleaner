//! Windows Registry guardian. Port of `RegistryGuardian`.
//!
//! Only two user-level MRU keys may be deleted; every deletion is exported to
//! a `.reg` backup first and re-validated immediately before the delete.

use opencleaner_contracts::{CancellationToken, OperationResult};
use std::path::Path;
use uuid::Uuid;

const ALLOWED_MRU: &[&str] = &[
    "software\\microsoft\\windows\\currentversion\\explorer\\streammru",
    "software\\microsoft\\windows\\currentversion\\explorer\\comdlg32\\opensavepidlmru",
];

const FORBIDDEN: &[&str] = &[
    "run",
    "runonce",
    "policies",
    "sam",
    "security",
    "software\\microsoft\\windows nt",
    "software\\microsoft\\windows\\currentversion\\run",
    "software\\microsoft\\windows\\currentversion\\runonce",
    "system\\currentcontrolset",
    "clsid",
    "interface",
    "software\\classes",
];

fn normalize_key_path(path: &str) -> String {
    let mut p = path.trim().trim_start_matches('\\').to_lowercase();
    for (prefix, repl) in [
        ("hkey_current_user\\", "hkcu\\"),
        ("hkey_local_machine\\", "hklm\\"),
        ("hkey_classes_root\\", "hkcr\\"),
        ("hkey_users\\", "hku\\"),
        ("hkey_current_config\\", "hkcc\\"),
    ] {
        if p.starts_with(prefix) {
            p = format!("{repl}{}", &p[prefix.len()..]);
            break;
        }
    }
    p
}

pub fn is_system_critical_key(key_path: &str) -> bool {
    let normalized = normalize_key_path(key_path);
    if !normalized.starts_with("hkcu\\") {
        return true;
    }
    let without_hive = normalized.trim_start_matches("hkcu\\");
    if ALLOWED_MRU
        .iter()
        .any(|allowed| without_hive.starts_with(allowed))
    {
        return false;
    }
    // Only the two MRU keys above are deletable; every other key is critical,
    // including anything containing an explicitly forbidden segment.
    normalized
        .split('\\')
        .any(|seg| FORBIDDEN.iter().any(|f| seg == *f))
        || true
}

#[cfg(windows)]
fn reg_key(path: &str) -> Option<winreg::RegKey> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let relative = path
        .trim_start_matches("HKEY_CURRENT_USER\\")
        .trim_start_matches("hkcu\\");
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(relative).ok()
}

/// Exports a key and its values recursively to a UTF-16 `.reg` file.
#[cfg(windows)]
pub fn export_key(key_path: &str, backup_directory: &Path) -> Result<String, String> {
    use winreg::enums::RegType;
    use winreg::RegKey;
    std::fs::create_dir_all(backup_directory).map_err(|e| e.to_string())?;
    let root = reg_key(key_path).ok_or_else(|| "Registry key not found".to_owned())?;
    let file = backup_directory.join(format!("registry-{}.reg", Uuid::new_v4().simple()));
    let mut lines = vec![
        "Windows Registry Editor Version 5.00".to_owned(),
        String::new(),
    ];
    fn write_key(key: &RegKey, reg_path: &str, lines: &mut Vec<String>) {
        lines.push(format!("[{reg_path}]"));
        for value in key.enum_values().flatten() {
            let name = if value.0.is_empty() {
                "@".to_owned()
            } else {
                format!("\"{}\"", value.0)
            };
            let bytes = &value.1.bytes;
            let data = if value.1.vtype == RegType::REG_DWORD && bytes.len() >= 4 {
                format!(
                    "dword:{:08x}",
                    u32::from_le_bytes(bytes[..4].try_into().unwrap())
                )
            } else if value.1.vtype == RegType::REG_QWORD && bytes.len() >= 8 {
                format!(
                    "qword:{:016x}",
                    u64::from_le_bytes(bytes[..8].try_into().unwrap())
                )
            } else if value.1.vtype == RegType::REG_MULTI_SZ {
                let units: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                format!(
                    "hex(7):{}",
                    units
                        .iter()
                        .map(|u| format!("{u:04x}"))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            } else if value.1.vtype == RegType::REG_BINARY {
                format!(
                    "hex:{}",
                    bytes
                        .iter()
                        .map(|x| format!("{x:02x}"))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            } else {
                let units: Vec<u16> = bytes
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let s = String::from_utf16_lossy(&units);
                format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
            };
            lines.push(format!("{name}={data}"));
        }
        lines.push(String::new());
        for sub in key.enum_keys().flatten() {
            if let Ok(child) = key.open_subkey(&sub) {
                write_key(&child, &format!("{reg_path}\\{sub}"), lines);
            }
        }
    }
    write_key(&root, key_path, &mut lines);
    let content = lines.join("\r\n");
    let utf16: Vec<u16> = content.encode_utf16().collect();
    std::fs::write(&file, utf16_le_bytes(&utf16)).map_err(|e| e.to_string())?;
    Ok(file.to_string_lossy().into_owned())
}

#[cfg(windows)]
fn utf16_le_bytes(units: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(units.len() * 2);
    for u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

#[cfg(not(windows))]
pub fn export_key(_key_path: &str, _backup_directory: &Path) -> Result<String, String> {
    Err("Registry operations require Windows".to_owned())
}

pub struct RegistryGuardian {
    backup_root: std::path::PathBuf,
}

impl RegistryGuardian {
    pub fn new(backup_root: std::path::PathBuf) -> Self {
        Self { backup_root }
    }

    pub fn is_system_critical_key(&self, key_path: &str) -> bool {
        is_system_critical_key(key_path)
    }

    pub async fn safe_delete_key(
        &self,
        key_path: &str,
        backup_first: bool,
        _ct: CancellationToken,
    ) -> OperationResult {
        let tx = Uuid::new_v4();
        if !backup_first {
            return OperationResult::failure("Registry backup is mandatory", tx);
        }
        if self.is_system_critical_key(key_path) {
            return OperationResult::failure("System critical registry key blocked", tx);
        }
        let export = match export_key(key_path, &self.backup_root) {
            Ok(p) => p,
            Err(e) => return OperationResult::failure(&format!("Registry export failed: {e}"), tx),
        };
        if self.is_system_critical_key(key_path) {
            return OperationResult::failure("Registry key became unsafe before delete", tx);
        }
        #[cfg(windows)]
        {
            if reg_key(key_path).is_some() {
                let leaf = key_path.rsplit('\\').next().unwrap_or("");
                let parent_path = key_path.rsplit_once('\\').map(|x| x.0).unwrap_or("");
                if let Some(parent) = reg_key(parent_path) {
                    if parent.delete_subkey(leaf).is_err() {
                        return OperationResult::failure("Registry key deletion failed", tx);
                    }
                } else {
                    return OperationResult::failure("Registry parent key not found", tx);
                }
            } else {
                return OperationResult::failure("Registry key not found", tx);
            }
        }
        #[cfg(not(windows))]
        let _ = key_path;
        OperationResult {
            success: true,
            message: format!("Registry key deleted (backup: {export})"),
            transaction_id: tx,
            original_file: None,
            backup_path: Some(export),
            items_processed: Some(1),
            bytes_recovered: Some(0),
            backup_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_two_mru_keys_are_allowed() {
        assert!(!is_system_critical_key("HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StreamMRU\\child"));
        assert!(is_system_critical_key(
            "HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\\evil"
        ));
        assert!(is_system_critical_key(
            "HKEY_LOCAL_MACHINE\\Software\\Anything"
        ));
    }

    #[test]
    fn normalizes_hive_aliases() {
        assert_eq!(normalize_key_path("HKEY_CURRENT_USER\\Foo"), "hkcu\\foo");
    }
}

//! Fail-closed path validation shared by deletion and restore.
//! Port of `OpenCleaner.Core.Security.PathSafety`.
//!
//! The original refuses network/device paths, alternate data streams, 8.3
//! aliases, trailing spaces/dots, reparse points and a list of critical
//! system locations. Any validation error means "unsafe" (fail closed).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn critical_file_names() -> &'static [&'static str] {
    &[
        "pagefile.sys",
        "hiberfil.sys",
        "swapfile.sys",
        "ntuser.dat",
        "ntuser.dat.log1",
        "ntuser.dat.log2",
        "usrclass.dat",
        "usrclass.dat.log1",
        "usrclass.dat.log2",
        "bootmgr",
        "bootnxt",
        "ntldr",
        "ntdetect.com",
    ]
}

fn root_critical_folder_names() -> &'static [&'static str] {
    &[
        "Boot",
        "Recovery",
        "$Recycle.Bin",
        "System Volume Information",
    ]
}

fn env_path(name: &str) -> String {
    std::env::var(name)
        .unwrap_or_default()
        .trim_end_matches(['\\', '/'])
        .to_owned()
}

fn windows_directory() -> String {
    let w = env_path("WINDIR");
    if w.is_empty() {
        env_path("SystemRoot")
    } else {
        w
    }
}

fn system_drive() -> String {
    // "C:" from "C:\Windows"
    let w = windows_directory();
    if w.len() >= 2 && w.as_bytes()[1] == b':' {
        w[..2].to_owned()
    } else {
        "C:".to_owned()
    }
}

fn base_critical_directories() -> Vec<String> {
    let mut dirs: HashSet<String> = HashSet::new();
    let drive = system_drive();
    for p in [
        format!("{drive}\\Windows\\System32"),
        format!("{drive}\\Windows\\SysWOW64"),
        format!("{drive}\\Program Files"),
        format!("{drive}\\Program Files (x86)"),
        format!("{drive}\\ProgramData\\Microsoft"),
        format!("{drive}\\Boot"),
        format!("{drive}\\Recovery"),
        format!("{drive}\\$Recycle.Bin"),
        format!("{drive}\\System Volume Information"),
    ] {
        dirs.insert(p.to_lowercase());
    }
    let win = windows_directory();
    if !win.is_empty() {
        for sub in ["System32", "SysWOW64", "WinSxS", "servicing"] {
            dirs.insert(format!("{win}\\{sub}").to_lowercase());
        }
    }
    for name in [
        "ProgramFiles",
        "ProgramFiles(x86)",
        "SystemRoot",
        "SystemDirectory",
    ] {
        let p = env_path(name);
        if !p.is_empty() {
            dirs.insert(p.to_lowercase());
        }
    }
    let common = env_path("ProgramData");
    if !common.is_empty() {
        dirs.insert(common.to_lowercase());
    }
    let drive_root = format!("{drive}\\");
    let users_root = format!("{drive}\\Users");
    let current_profile = env_path("USERPROFILE");
    if let Ok(entries) = std::fs::read_dir(&users_root) {
        for entry in entries.flatten() {
            let profile = entry
                .path()
                .to_string_lossy()
                .trim_end_matches(['\\', '/'])
                .to_owned();
            if profile.to_lowercase() != current_profile.to_lowercase() {
                dirs.insert(profile.to_lowercase());
            }
        }
    }
    for name in ["LOCALAPPDATA", "APPDATA"] {
        let p = env_path(name);
        if !p.is_empty() {
            dirs.insert(format!("{p}\\OpenCleaner").to_lowercase());
        }
    }
    let _ = drive_root;
    dirs.into_iter().collect()
}

/// Requires a fully qualified, local, Windows-style absolute path.
pub fn normalize(path: &str) -> Result<String, String> {
    if path.trim().is_empty()
        || path.chars().any(|c| matches!(c, '\0' | '\r' | '\n'))
        || !Path::new(path).is_absolute()
    {
        return Err("An absolute local path is required".to_owned());
    }

    if cfg!(windows) {
        let root_len = local_drive_root(path)
            .ok_or_else(|| "Network, device and volume paths are not supported".to_owned())?;
        // Alternate data streams: any ':' after the drive letter.
        if path[root_len..].contains(':') {
            return Err("Alternate data streams are not supported".to_owned());
        }
        validate_local_components(&path[root_len..])?;
    }

    let full = if cfg!(windows) {
        std::path::absolute(Path::new(path)).map_err(|e| format!("Invalid path: {e}"))?
    } else {
        PathBuf::from(path)
    };
    let full_str = full
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_owned();

    if cfg!(windows) {
        let root_len = local_drive_root(&full_str)
            .ok_or_else(|| "Network, device and volume paths are not supported".to_owned())?;
        validate_local_components(&full_str[root_len..])?;
    }
    Ok(full_str)
}

fn local_drive_root(path: &str) -> Option<usize> {
    let b = path.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
    {
        Some(3)
    } else {
        None
    }
}

fn validate_local_components(relative: &str) -> Result<(), String> {
    for seg in relative.split(['\\', '/']).filter(|s| !s.is_empty()) {
        if seg == "." || seg == ".." {
            return Err("Relative path components are not supported".to_owned());
        }
        if seg.ends_with(' ') || seg.ends_with('.') {
            return Err("Trailing spaces and dots are not supported".to_owned());
        }
        let stem = seg.split('.').next().unwrap_or(seg);
        if let Some(tilde) = stem.rfind('~') {
            if tilde < stem.len() - 1 && stem[tilde + 1..].bytes().all(|c| c.is_ascii_digit()) {
                return Err("Short (8.3) path aliases are not supported".to_owned());
            }
        }
    }
    Ok(())
}

/// `std::fs::canonicalize` returns Win32 verbatim paths (`\\?\C:\...`) on
/// Windows; strip that prefix before comparing with a normalised scan path.
pub fn strip_verbatim(path: &str) -> &str {
    path.strip_prefix("\\\\?\\").unwrap_or(path)
}

pub fn is_same_path(left: &str, right: &str) -> bool {
    match (normalize(left), normalize(right)) {
        (Ok(a), Ok(b)) => a.eq_ignore_ascii_case(&b),
        _ => false,
    }
}

/// True when `path` equals `directory` or is contained in it (case-insensitive).
pub fn is_within(path: &str, directory: &str) -> bool {
    let dir = directory.trim_end_matches(['\\', '/']);
    if dir.is_empty() {
        return false;
    }
    if path.eq_ignore_ascii_case(dir) {
        return true;
    }
    path.len() > dir.len()
        && path[..dir.len()].eq_ignore_ascii_case(dir)
        && matches!(path.as_bytes()[dir.len()], b'\\' | b'/')
}

/// Walks every ancestor of `path`; any reparse point, or an inaccessible
/// ancestor, is treated as unsafe.
pub fn has_reparse_point(path: &str) -> bool {
    let mut current = Some(PathBuf::from(path));
    while let Some(component) = current {
        match std::fs::symlink_metadata(&component) {
            Ok(meta) => {
                let is_link = meta.file_type().is_symlink();
                if is_link || crate::platform::has_reparse_attribute(&component.to_string_lossy()) {
                    return true;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return true, // inaccessible == unsafe
        }
        current = component.parent().map(Path::to_path_buf);
    }
    false
}

pub fn is_critical(path: &str) -> bool {
    is_critical_ex(path, true)
}

pub fn is_critical_ex(path: &str, check_reparse: bool) -> bool {
    let normalized = match normalize(path) {
        Ok(p) => p,
        Err(_) => return true,
    };
    let root_len = local_drive_root(&normalized).unwrap_or(0);
    if root_len == 0 || normalized.len() <= root_len {
        return true; // drive root itself
    }
    if normalized[root_len..].is_empty() {
        return true;
    }
    let file_name = Path::new(&normalized)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if critical_file_names().contains(&file_name.as_str()) {
        return true;
    }
    if check_reparse && has_reparse_point(&normalized) {
        return true;
    }

    let win = windows_directory().to_lowercase();
    if !win.is_empty()
        && is_within(&normalized.to_lowercase(), &win)
        && !is_within(&normalized.to_lowercase(), &format!("{win}\\temp"))
        && !is_within(&normalized.to_lowercase(), &format!("{win}\\prefetch"))
    {
        return true;
    }

    // First path segment after the drive root.
    let relative = &normalized[root_len..];
    let first = relative
        .split(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    if root_critical_folder_names()
        .iter()
        .any(|x| x.eq_ignore_ascii_case(&first))
    {
        return true;
    }

    let lower = normalized.to_lowercase();
    if base_critical_directories()
        .iter()
        .any(|d| is_within(&lower, d))
    {
        return true;
    }

    match std::fs::symlink_metadata(&normalized) {
        Ok(_) => {
            let system = crate::platform::has_system_attribute(&normalized);
            let reparse = crate::platform::has_reparse_attribute(&normalized);
            system || (check_reparse && reparse)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_absolute_windows_path() {
        let p = normalize(r"C:\Users\test\AppData\Local\Temp").unwrap();
        assert_eq!(p, r"C:\Users\test\AppData\Local\Temp");
    }

    #[test]
    fn rejects_relative_and_ads_paths() {
        assert!(normalize("relative\\path").is_err());
        if cfg!(windows) {
            assert!(normalize(r"C:\Temp\file.txt:stream").is_err());
        }
    }

    #[test]
    fn is_within_respects_boundaries() {
        assert!(is_within(r"C:\Temp\a\b.txt", r"C:\Temp"));
        assert!(!is_within(r"C:\TempOther\x", r"C:\Temp"));
        assert!(is_within(r"c:\temp", r"C:\Temp"));
    }

    #[test]
    fn critical_paths_are_blocked() {
        assert!(is_critical(r"C:\Windows\System32\drivers\etc\hosts"));
        assert!(is_critical(r"C:\pagefile.sys"));
        assert!(is_critical(r"C:\"));
        assert!(is_critical(r"C:\Boot\BCD"));
    }

    #[test]
    fn revalidate_components() {
        assert!(validate_local_components(r"folder\..\evil").is_err());
        assert!(validate_local_components(r"folder~1").is_err());
        assert!(validate_local_components(r"folder ").is_err());
    }
}

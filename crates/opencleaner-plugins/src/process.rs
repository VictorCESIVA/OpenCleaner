//! Process-presence checks used to block cleaning while an application is
//! running. Fail-closed: any error is reported as "running".

/// Returns `true` when a process named `<name>.exe` is running.
///
/// On Windows we ask `tasklist` (always available). If the command cannot be
/// started, or its output cannot be read, we assume the process *is* running
/// so a clean is never attempted against an unknown state. On non-Windows
/// platforms the check is a no-op (`false`) — the plugins themselves are not
/// available there anyway.
pub fn is_running(name: &str) -> bool {
    #[cfg(windows)]
    {
        let filter = format!("IMAGENAME eq {name}.exe");
        let output = std::process::Command::new("tasklist")
            .args(["/NH", "/FI", &filter])
            .output();
        match output {
            Ok(output) => {
                let stdout = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
                let needle = format!("{}.exe", name.to_ascii_lowercase());
                stdout.contains(&needle)
            }
            Err(_) => true,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = name;
        false
    }
}

/// True when at least one of the given process names is running.
pub fn any_running(names: &[&str]) -> bool {
    names.iter().copied().any(is_running)
}

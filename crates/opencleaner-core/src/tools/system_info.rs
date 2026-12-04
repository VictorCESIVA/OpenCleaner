//! System health snapshot and low-disk-space detection.
//! Ports of `SystemInfoService.cs` and `DiskSpaceAlertService.cs`.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use sysinfo::{Disks, System};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemDiskInfo {
    pub name: String,
    pub file_system: String,
    pub total_bytes: i64,
    pub free_bytes: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemHealthInfo {
    pub os_name: String,
    pub os_version: String,
    pub build: String,
    pub cpu_name: String,
    pub logical_processors: usize,
    pub total_memory_bytes: u64,
    pub available_memory_bytes: u64,
    pub uptime: Duration,
    pub runtime_version: String,
    pub disks: Vec<SystemDiskInfo>,
}

pub struct SystemInfoService;

impl SystemInfoService {
    pub fn get() -> SystemHealthInfo {
        let sys = System::new_all();
        let mut os_name = System::long_os_version().unwrap_or_else(|| "Windows".to_owned());
        let mut os_version = System::os_version().unwrap_or_default();
        let mut build = System::kernel_version().unwrap_or_default();
        let mut cpu_name = sys
            .cpus()
            .first()
            .map(|cpu| cpu.brand().trim().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Processeur inconnu".to_owned());

        #[cfg(windows)]
        {
            use winreg::enums::HKEY_LOCAL_MACHINE;
            use winreg::RegKey;
            let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
            if let Ok(key) = hklm.open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") {
                if let Ok(value) = key.get_value::<String, _>("ProductName") {
                    if !value.trim().is_empty() {
                        os_name = value;
                    }
                }
                os_version = key
                    .get_value::<String, _>("DisplayVersion")
                    .unwrap_or(os_version);
                build = key
                    .get_value::<String, _>("CurrentBuildNumber")
                    .unwrap_or(build);
            }
            if let Ok(key) = hklm.open_subkey(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0") {
                if let Ok(value) = key.get_value::<String, _>("ProcessorNameString") {
                    let value = value.trim().to_owned();
                    if !value.is_empty() {
                        cpu_name = value;
                    }
                }
            }
        }

        if let Ok(build_number) = build.trim().parse::<i32>() {
            if build_number >= 22000 {
                os_name = "Windows 11".to_owned();
            }
        }

        let disks = read_disks();
        SystemHealthInfo {
            os_name,
            os_version,
            build,
            cpu_name,
            logical_processors: sys.cpus().len().max(1),
            total_memory_bytes: sys.total_memory(),
            available_memory_bytes: sys.available_memory(),
            uptime: Duration::from_secs(System::uptime()),
            runtime_version: format!("Rust ({})", std::env::consts::ARCH),
            disks,
        }
    }
}

fn read_disks() -> Vec<SystemDiskInfo> {
    let disks = Disks::new_with_refreshed_list();
    let mut result = Vec::new();
    for disk in disks.list() {
        let total = disk.total_space() as i128;
        if total <= 0 {
            continue;
        }
        result.push(SystemDiskInfo {
            name: disk.name().to_string_lossy().into_owned(),
            file_system: disk.file_system().to_string_lossy().into_owned(),
            total_bytes: total.min(i64::MAX as i128) as i64,
            free_bytes: (disk.available_space() as i128).min(i64::MAX as i128) as i64,
        });
    }
    result
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiskSpaceAlert {
    pub drive: String,
    pub free_bytes: i64,
    pub total_bytes: i64,
    pub free_ratio: f64,
}

impl DiskSpaceAlert {
    pub fn free_percent(&self) -> f64 {
        self.free_ratio * 100.0
    }
}

/// Signals the known volume closest to saturation, below 10% free space.
pub struct DiskSpaceAlertService;

impl DiskSpaceAlertService {
    pub const THRESHOLD: f64 = 0.10;

    pub fn find_low_space(disks: &[SystemDiskInfo], threshold: f64) -> Option<DiskSpaceAlert> {
        if !threshold.is_finite() || threshold <= 0.0 || threshold >= 1.0 {
            return None;
        }
        let mut worst: Option<DiskSpaceAlert> = None;
        for disk in disks {
            if disk.total_bytes <= 0 {
                continue;
            }
            let free = disk.free_bytes.clamp(0, disk.total_bytes);
            let ratio = free as f64 / disk.total_bytes as f64;
            if ratio >= threshold {
                continue;
            }
            if worst.as_ref().map(|w| ratio < w.free_ratio).unwrap_or(true) {
                worst = Some(DiskSpaceAlert {
                    drive: disk.name.clone(),
                    free_bytes: free,
                    total_bytes: disk.total_bytes,
                    free_ratio: ratio,
                });
            }
        }
        worst
    }

    pub fn find_low_space_default(disks: &[SystemDiskInfo]) -> Option<DiskSpaceAlert> {
        Self::find_low_space(disks, Self::THRESHOLD)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn disk(name: &str, total: i64, free: i64) -> SystemDiskInfo {
        SystemDiskInfo {
            name: name.to_owned(),
            file_system: "NTFS".to_owned(),
            total_bytes: total,
            free_bytes: free,
        }
    }

    #[test]
    fn threshold_selects_worst_below_ten_percent() {
        let disks = [
            disk("C:", 1000, 50),
            disk("D:", 1000, 99),
            disk("E:", 1000, 100),
            disk("F:", 1000, 5),
            disk("G:", 0, 0),
        ];
        let alert = DiskSpaceAlertService::find_low_space(&disks, DiskSpaceAlertService::THRESHOLD)
            .unwrap();
        assert_eq!(alert.drive, "F:");
        assert_eq!(alert.free_bytes, 5);
        assert_eq!(alert.free_percent(), 0.5);
    }

    #[test]
    fn clamps_negative_and_over_total_free_bytes() {
        let disks = [disk("C:", 1000, -50), disk("D:", 1000, 2000)];
        let alert = DiskSpaceAlertService::find_low_space(&disks, 0.10).unwrap();
        assert_eq!(alert.drive, "C:");
        assert_eq!(alert.free_bytes, 0);
    }

    #[test]
    fn no_alert_when_all_volumes_are_healthy_or_threshold_invalid() {
        let disks = [disk("C:", 1000, 200)];
        assert!(DiskSpaceAlertService::find_low_space(&disks, 0.10).is_none());
        assert!(DiskSpaceAlertService::find_low_space(&disks, 0.0).is_none());
        assert!(DiskSpaceAlertService::find_low_space(&disks, 1.0).is_none());
    }
}

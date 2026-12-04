//! Collecte locale des mesures de santé (lecture seule, sans élévation).
//!
//! La collecte réelle lit la mémoire, les volumes et — sous Windows — le
//! registre pour détecter un redémarrage en attente. Tout échec est absorbé :
//! les valeurs manquantes sont remplacées par des zéros et l'évaluation se
//! poursuit. `collect_with` permet d'injecter toutes les données (utile pour
//! les tests et pour l'interface qui les a déjà collectées).

use std::time::Duration;

use sysinfo::{Disks, System};

use super::models::{
    CacheSnapshot, HealthDisk, HealthMetrics, RecycleBinLike, StartupItemLike, SystemInfoLike,
};

pub struct HealthCheckService;

impl HealthCheckService {
    /// Collecte autonome : mesures système + registre, caches fournis par
    /// l'appelant. N'effectue aucune écriture.
    pub fn collect(cache: &CacheSnapshot) -> HealthMetrics {
        Self::collect_with(cache, None, None, None, None)
    }

    /// Collecte avec cache vide.
    pub fn collect_default() -> HealthMetrics {
        Self::collect(&CacheSnapshot::EMPTY)
    }

    /// Collecte avec injection facultative de chaque source de données.
    pub fn collect_with(
        cache: &CacheSnapshot,
        system: Option<SystemInfoLike>,
        recycle: Option<RecycleBinLike>,
        startup: Option<&[StartupItemLike]>,
        reboot_pending: Option<bool>,
    ) -> HealthMetrics {
        let system = system.unwrap_or_else(read_system);
        let recycle = recycle.unwrap_or_default();

        let (enabled, disabled) = match startup {
            Some(items) => (
                items.iter().filter(|item| item.is_enabled).count() as i32,
                items.iter().filter(|item| !item.is_enabled).count() as i32,
            ),
            None => (0, 0),
        };

        HealthMetrics {
            disks: system.disks,
            total_memory_bytes: system.total_memory_bytes,
            available_memory_bytes: system.available_memory_bytes,
            uptime: system.uptime,
            recycle_bin_bytes: recycle.size_bytes.max(0),
            recycle_bin_items: recycle.item_count.clamp(0, i32::MAX as i64) as i32,
            enabled_startup_items: enabled,
            disabled_startup_items: disabled,
            temporary_bytes: cache.temporary_bytes.max(0),
            temporary_items: cache.temporary_items.max(0),
            browser_cache_bytes: cache.browser_cache_bytes.max(0),
            browser_cache_items: cache.browser_cache_items.max(0),
            reboot_pending: reboot_pending.unwrap_or_else(is_reboot_pending),
        }
    }

    /// Détecte un redémarrage requis par Windows Update, CBS ou un renommage
    /// de fichier en attente. Retourne `false` en cas d'erreur ou hors Windows.
    pub fn is_reboot_pending() -> bool {
        is_reboot_pending()
    }
}

/// Détecte un redémarrage en attente via le registre (Windows uniquement).
pub fn is_reboot_pending() -> bool {
    #[cfg(windows)]
    {
        reboot_pending_registry().unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
fn reboot_pending_registry() -> std::io::Result<bool> {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    use winreg::RegKey;

    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let cbs = hklm
        .open_subkey(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending",
        )
        .is_ok();
    let update = hklm
        .open_subkey(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired",
        )
        .is_ok();
    if cbs || update {
        return Ok(true);
    }

    let session = hklm.open_subkey(r"SYSTEM\CurrentControlSet\Control\Session Manager")?;
    let pending: Vec<String> = session.get_value("PendingFileRenameOperations")?;
    Ok(!pending.is_empty())
}

/// Lit les compteurs système via `sysinfo` (meilleur effort, sans erreur).
fn read_system() -> SystemInfoLike {
    let mut system = System::new();
    system.refresh_memory();

    let disks = Disks::new_with_refreshed_list();
    let disks = disks
        .list()
        .iter()
        .map(|disk| {
            HealthDisk::new(
                disk.name().to_string_lossy().into_owned(),
                disk.total_space() as i64,
                disk.available_space() as i64,
            )
        })
        .collect();

    SystemInfoLike {
        disks,
        total_memory_bytes: system.total_memory(),
        available_memory_bytes: system.available_memory(),
        uptime: Duration::from_secs(System::uptime()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system() -> SystemInfoLike {
        SystemInfoLike {
            disks: vec![HealthDisk::new("C:", 1_000, 250)],
            total_memory_bytes: 8_000,
            available_memory_bytes: 2_000,
            uptime: Duration::from_secs(7 * 86_400),
        }
    }

    #[test]
    fn collect_with_injected_sources_is_pure() {
        let cache = CacheSnapshot {
            temporary_bytes: -5,
            temporary_items: -2,
            browser_cache_bytes: 30,
            browser_cache_items: 3,
        };
        let startup = [
            StartupItemLike { is_enabled: true },
            StartupItemLike { is_enabled: false },
            StartupItemLike { is_enabled: true },
        ];
        let metrics = HealthCheckService::collect_with(
            &cache,
            Some(system()),
            Some(RecycleBinLike {
                item_count: 9,
                size_bytes: -50,
            }),
            Some(&startup),
            Some(false),
        );

        assert_eq!(metrics.disks.len(), 1);
        assert_eq!(metrics.total_memory_bytes, 8_000);
        assert_eq!(metrics.uptime, Duration::from_secs(7 * 86_400));
        assert_eq!(metrics.recycle_bin_bytes, 0);
        assert_eq!(metrics.recycle_bin_items, 9);
        assert_eq!(metrics.enabled_startup_items, 2);
        assert_eq!(metrics.disabled_startup_items, 1);
        assert_eq!(metrics.temporary_bytes, 0);
        assert_eq!(metrics.temporary_items, 0);
        assert_eq!(metrics.browser_cache_bytes, 30);
        assert!(!metrics.reboot_pending);
    }

    #[test]
    fn missing_sources_default_to_zero() {
        let metrics = HealthCheckService::collect_with(
            &CacheSnapshot::empty(),
            Some(SystemInfoLike::default()),
            None,
            None,
            Some(false),
        );
        assert!(metrics.disks.is_empty());
        assert_eq!(metrics.enabled_startup_items, 0);
        assert_eq!(metrics.disabled_startup_items, 0);
        assert_eq!(metrics.recycle_bin_bytes, 0);
    }
}

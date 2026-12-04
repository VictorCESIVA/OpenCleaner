//! `browser.chrome` — Chrome, Edge, Brave, Firefox, Opera and Vivaldi,
//! including beta/dev/canary/nightly channels.

use super::super::base::{days, enumerate_directories, hours};
use super::super::browser_options;
use super::super::process;
use super::super::win_paths;
use opencleaner_contracts::{PluginCategory, RiskLevel};
use opencleaner_core::security::FileGuardianTrait;
use std::path::Path;
use std::sync::Arc;

use super::super::base::{SafeFileCleaner, ScanTarget};

const BROWSER_PROCESSES: &[&str] = &["chrome", "msedge", "brave", "firefox", "vivaldi", "opera"];

/// `browser.chrome`
pub struct ChromeCleanerPlugin(SafeFileCleaner);

impl ChromeCleanerPlugin {
    pub fn new(guardian: Arc<dyn FileGuardianTrait>) -> Self {
        Self(
            SafeFileCleaner::new(
                "browser.chrome",
                "Navigateurs (Chrome, Edge, Brave, Firefox, Opera, Vivaldi)",
                "Caches des profils ; historique et cookies seulement sur demande, navigateur fermé",
                PluginCategory::Browser,
                RiskLevel::Recommended,
                guardian,
                browser_targets,
            )
            .with_can_clean(|| !process::any_running(BROWSER_PROCESSES)),
        )
    }
}

/// Fail-closed process check used by the UI as well as the plugin.
pub fn is_any_browser_running() -> bool {
    process::any_running(BROWSER_PROCESSES)
}

struct ChromiumRoot {
    name: &'static str,
    path: String,
    process: &'static str,
}

fn chromium_roots(local: &str) -> Vec<ChromiumRoot> {
    let entries: &[(&str, &[&str], &str)] = &[
        ("Chrome", &["Google", "Chrome", "User Data"], "chrome"),
        (
            "Chrome Beta",
            &["Google", "Chrome Beta", "User Data"],
            "chrome",
        ),
        (
            "Chrome Dev",
            &["Google", "Chrome Dev", "User Data"],
            "chrome",
        ),
        (
            "Chrome Canary",
            &["Google", "Chrome SxS", "User Data"],
            "chrome",
        ),
        ("Edge", &["Microsoft", "Edge", "User Data"], "msedge"),
        (
            "Edge Beta",
            &["Microsoft", "Edge Beta", "User Data"],
            "msedge",
        ),
        (
            "Edge Dev",
            &["Microsoft", "Edge Dev", "User Data"],
            "msedge",
        ),
        (
            "Edge Canary",
            &["Microsoft", "Edge SxS", "User Data"],
            "msedge",
        ),
        (
            "Brave",
            &["BraveSoftware", "Brave-Browser", "User Data"],
            "brave",
        ),
        (
            "Brave Beta",
            &["BraveSoftware", "Brave-Browser-Beta", "User Data"],
            "brave",
        ),
        (
            "Brave Nightly",
            &["BraveSoftware", "Brave-Browser-Nightly", "User Data"],
            "brave",
        ),
        ("Vivaldi", &["Vivaldi", "User Data"], "vivaldi"),
        (
            "Vivaldi Snapshot",
            &["Vivaldi Snapshot", "User Data"],
            "vivaldi",
        ),
    ];
    entries
        .iter()
        .map(|(name, segments, process_name)| ChromiumRoot {
            name,
            path: win_paths::join(local, segments),
            process: process_name,
        })
        .collect()
}

struct OperaRoot {
    name: &'static str,
    local_path: String,
    roaming_path: String,
}

fn opera_roots(local: &str, roaming: &str) -> Vec<OperaRoot> {
    let entries: &[(&str, &str, &str)] = &[
        ("Opera", "Opera Stable", "Opera Stable"),
        ("Opera GX", "Opera GX Stable", "Opera GX Stable"),
        ("Opera Beta", "Opera Beta", "Opera Beta"),
        ("Opera Developer", "Opera Developer", "Opera Developer"),
    ];
    entries
        .iter()
        .map(|(name, local_dir, roaming_dir)| OperaRoot {
            name,
            local_path: win_paths::join(local, &["Opera Software", local_dir]),
            roaming_path: win_paths::join(roaming, &["Opera Software", roaming_dir]),
        })
        .collect()
}

fn browser_targets() -> Vec<ScanTarget> {
    let mut targets = Vec::new();
    let (Some(local), Some(roaming)) = (win_paths::local_appdata(), win_paths::appdata()) else {
        return targets;
    };

    for browser in chromium_roots(&local) {
        if process::is_running(browser.process) {
            continue;
        }
        for profile in enumerate_directories(&browser.path, "*") {
            let profile_name = file_name(&profile);
            let is_profile = profile_name.eq_ignore_ascii_case("Default")
                || profile_name.to_ascii_lowercase().starts_with("profile ");
            if !is_profile {
                continue;
            }
            let desc = format!("{} ({})", browser.name, profile_name);
            chromium_profile_targets(&profile, &desc, &mut targets);
        }
    }

    if !process::is_running("opera") {
        for opera in opera_roots(&local, &roaming) {
            chromium_profile_targets(&opera.local_path, opera.name, &mut targets);
            chromium_profile_targets(&opera.roaming_path, opera.name, &mut targets);
        }
    }

    if !process::is_running("firefox") {
        let local_profiles = win_paths::join(&local, &["Mozilla", "Firefox", "Profiles"]);
        for profile in enumerate_directories(&local_profiles, "*") {
            let desc = format!("Firefox ({})", file_name(&profile));
            if browser_options::include_cache() {
                targets.push(
                    ScanTarget::new(
                        win_paths::join(&profile, &["cache2", "entries"]),
                        format!("{desc} — cache"),
                    )
                    .with_min_age(hours(1)),
                );
                targets.push(
                    ScanTarget::new(
                        win_paths::join(&profile, &["startupCache"]),
                        format!("{desc} — cache démarrage"),
                    )
                    .with_min_age(hours(1)),
                );
                targets.push(
                    ScanTarget::new(
                        win_paths::join(&profile, &["thumbnails"]),
                        format!("{desc} — miniatures"),
                    )
                    .with_min_age(hours(1)),
                );
            }
            if browser_options::include_gpu_cache() {
                targets.push(
                    ScanTarget::new(
                        win_paths::join(&profile, &["shader-cache"]),
                        format!("{desc} — cache GPU"),
                    )
                    .with_min_age(hours(1)),
                );
            }
        }

        let roaming_profiles = win_paths::join(&roaming, &["Mozilla", "Firefox", "Profiles"]);
        for profile in enumerate_directories(&roaming_profiles, "*") {
            let desc = format!("Firefox ({})", file_name(&profile));
            if browser_options::include_cookies() {
                targets.push(
                    ScanTarget::new(&profile, format!("{desc} — cookies"))
                        .with_risk(RiskLevel::Recommended)
                        .with_pattern("cookies.sqlite")
                        .non_recursive(),
                );
            }
            if browser_options::include_favicons() {
                targets.push(
                    ScanTarget::new(&profile, format!("{desc} — icônes des sites"))
                        .with_pattern("favicons.sqlite")
                        .non_recursive(),
                );
            }
        }
    }

    targets
}

fn chromium_profile_targets(profile: &str, desc: &str, targets: &mut Vec<ScanTarget>) {
    if !Path::new(profile).is_dir() {
        return;
    }
    if browser_options::include_cache() {
        targets.push(
            ScanTarget::new(
                win_paths::join(profile, &["Cache"]),
                format!("{desc} — cache"),
            )
            .with_min_age(hours(1)),
        );
    }
    if browser_options::include_code_cache() {
        targets.push(
            ScanTarget::new(
                win_paths::join(profile, &["Code Cache"]),
                format!("{desc} — cache JS"),
            )
            .with_min_age(hours(1)),
        );
    }
    if browser_options::include_gpu_cache() {
        targets.push(
            ScanTarget::new(
                win_paths::join(profile, &["GPUCache"]),
                format!("{desc} — cache GPU"),
            )
            .with_min_age(hours(1)),
        );
    }
    if browser_options::include_service_workers() {
        targets.push(
            ScanTarget::new(
                win_paths::join(profile, &["Service Worker", "CacheStorage"]),
                format!("{desc} — cache hors connexion"),
            )
            .with_risk(RiskLevel::Recommended)
            .with_min_age(days(7)),
        );
    }
    if browser_options::include_cookies() {
        targets.push(
            ScanTarget::new(profile, format!("{desc} — cookies"))
                .with_risk(RiskLevel::Recommended)
                .with_pattern("Cookies")
                .non_recursive(),
        );
        targets.push(
            ScanTarget::new(
                win_paths::join(profile, &["Network"]),
                format!("{desc} — cookies"),
            )
            .with_risk(RiskLevel::Recommended)
            .with_pattern("Cookies")
            .non_recursive(),
        );
    }
    if browser_options::include_history() {
        targets.push(
            ScanTarget::new(profile, format!("{desc} — historique"))
                .with_risk(RiskLevel::Recommended)
                .with_pattern("History")
                .non_recursive(),
        );
    }
    if browser_options::include_favicons() {
        targets.push(
            ScanTarget::new(profile, format!("{desc} — icônes des sites"))
                .with_pattern("Favicons")
                .non_recursive(),
        );
    }
}

/// Splits on both separators so the helper also works on non-Windows hosts.
fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

delegate_cleaner_plugin!(ChromeCleanerPlugin);

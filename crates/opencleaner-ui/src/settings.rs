//! Local, JSON-backed user preferences.
//!
//! The C# 1.7.1 application writes `%APPDATA%\OpenCleaner\preferences.json`
//! with PascalCase keys. Rust 2.0 uses its own snake_case schema in the same
//! file. `load_with_report` applies explicit priority rules:
//!
//! 1. a Rust key already present in the file always wins;
//! 2. missing Rust keys are filled from the C# 1.x document;
//! 3. the original C# document is copied to `preferences.csharp-1.7.1.json`
//!    before the merged Rust document is written;
//! 4. the schedule is imported as configuration only. No Task Scheduler entry
//!    is created or enabled during the import.

use std::{fs, path::PathBuf};

use chrono::Weekday;
use opencleaner_contracts::Language;
use serde::{Deserialize, Serialize};

use opencleaner_core::scheduler::ScheduleConfig as CoreSchedule;

pub const DEFAULT_ACCENT: usize = 6;
pub const ACCENT_COUNT: usize = 7;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduleConfig {
    pub enabled: bool,
    /// "HH:MM" (24h).
    pub time: String,
    /// Monday .. Sunday.
    pub days: [bool; 7],
    pub low_risk_only: bool,
    pub backup: bool,
    /// Preserved plugin selection from C# 1.7.1. Importing never registers a
    /// task, so this is configuration data only.
    #[serde(default = "default_plugin_ids")]
    pub plugin_ids: Vec<String>,
}

fn default_plugin_ids() -> Vec<String> {
    vec!["system.temp".to_owned()]
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            time: "03:00".to_owned(),
            days: [true, true, true, true, true, false, false],
            low_risk_only: true,
            backup: true,
            plugin_ids: default_plugin_ids(),
        }
    }
}

impl ScheduleConfig {
    pub fn from_core(core: &CoreSchedule) -> Self {
        let mut days = [false; 7];
        for day in &core.days {
            let index = match day {
                Weekday::Mon => 0,
                Weekday::Tue => 1,
                Weekday::Wed => 2,
                Weekday::Thu => 3,
                Weekday::Fri => 4,
                Weekday::Sat => 5,
                Weekday::Sun => 6,
            };
            days[index] = true;
        }
        Self {
            enabled: core.is_enabled,
            time: CoreSchedule::parse_time_of_day(&core.time_of_day)
                .map(|time| time.format("%H:%M").to_string())
                .unwrap_or_else(|| "03:00".to_owned()),
            days,
            low_risk_only: core
                .plugin_ids
                .iter()
                .all(|id| CoreSchedule::is_automatic_plugin(id)),
            backup: core.create_backup,
            plugin_ids: core.plugin_ids.clone(),
        }
    }

    pub fn to_core(&self) -> CoreSchedule {
        let mut days = Vec::new();
        for (index, weekday) in [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
            Weekday::Sun,
        ]
        .into_iter()
        .enumerate()
        {
            if self.days[index] {
                days.push(weekday);
            }
        }
        CoreSchedule {
            is_enabled: self.enabled,
            create_backup: self.backup,
            time_of_day: self.time.clone(),
            days,
            plugin_ids: if self.plugin_ids.is_empty() {
                default_plugin_ids()
            } else {
                self.plugin_ids.clone()
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppPreferences {
    pub language: Language,
    pub dark_mode: bool,
    pub accent: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent_hex: Option<String>,
    /// Percentage of free space below which a warning banner is shown (5..=25).
    pub low_space_threshold: u32,
    pub background_updates: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exclusions: Vec<String>,
    pub schedule: ScheduleConfig,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            language: Language::French,
            dark_mode: true,
            accent: DEFAULT_ACCENT,
            accent_hex: None,
            low_space_threshold: 10,
            background_updates: false,
            exclusions: Vec::new(),
            schedule: ScheduleConfig::default(),
        }
    }
}

impl AppPreferences {
    /// Defensive normalisation for hand-edited preference files.
    pub fn sanitize(&mut self) {
        if self.accent >= ACCENT_COUNT {
            self.accent = DEFAULT_ACCENT;
        }
        self.accent_hex = self.accent_hex.as_deref().and_then(normalize_hex_color);
        self.low_space_threshold = self.low_space_threshold.clamp(5, 25);
        if self.schedule.time.len() != 5 {
            self.schedule.time = "03:00".to_owned();
        }
    }
}

fn normalize_hex_color(raw: &str) -> Option<String> {
    let clean = raw.trim().trim_start_matches('#');
    if clean.len() == 6 && clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(format!("#{}", clean.to_ascii_lowercase()))
    } else {
        None
    }
}

pub struct PreferencesStore {
    path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct LoadResult {
    pub preferences: AppPreferences,
    pub import_message: Option<String>,
}

impl PreferencesStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn default_path() -> Self {
        Self::new(opencleaner_core::paths::preferences_path())
    }

    #[allow(dead_code)]
    pub fn load(&self) -> AppPreferences {
        self.load_with_report().preferences
    }

    pub fn load_with_report(&self) -> LoadResult {
        let text = fs::read_to_string(&self.path).ok();
        let mut preferences = text
            .as_deref()
            .and_then(|text| serde_json::from_str::<AppPreferences>(text).ok())
            .unwrap_or_default();
        let mut imported = false;
        let default_path = opencleaner_core::paths::preferences_path();
        let mut legacy_schedule = text.is_none() && self.path == default_path;

        if let Some(text) = &text {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(text) {
                legacy_schedule = value.get("schedule").is_none();
                if is_csharp_document(&value) {
                    apply_legacy_preferences(&mut preferences, &value);
                    imported = true;
                }
            }
        }
        legacy_schedule =
            legacy_schedule && opencleaner_core::scheduler::ScheduleConfig::config_path().is_file();

        // C# 1.x schedule.json is a separate document. It is read only when
        // the Rust preferences do not already carry a schedule object, so a
        // user who configured Rust after migration keeps their choice.
        if legacy_schedule {
            let core = opencleaner_core::scheduler::SchedulerService::load_config(None);
            if core.is_enabled || !core.plugin_ids.is_empty() {
                preferences.schedule = ScheduleConfig::from_core(&core);
                imported = true;
            }
        }

        let import_message = if imported {
            self.preserve_legacy_copy();
            // Persist the merged Rust schema; the C# original remains in the
            // companion file. No scheduled task is created here.
            self.save(&preferences);
            Some("settings.imported_legacy".to_owned())
        } else {
            None
        };
        preferences.sanitize();
        LoadResult {
            preferences,
            import_message,
        }
    }

    fn preserve_legacy_copy(&self) {
        if !self.path.is_file() {
            return;
        }
        let legacy = self.path.with_file_name("preferences.csharp-1.7.1.json");
        if !legacy.exists() {
            let _ = fs::copy(&self.path, &legacy);
        }
    }

    pub fn save(&self, prefs: &AppPreferences) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(prefs) {
            let temp = self
                .path
                .with_extension(format!("{}.tmp", std::process::id()));
            let written = fs::write(&temp, json).is_ok();
            if written
                && opencleaner_core::security::backup_key_store::atomic_replace(
                    &temp.to_string_lossy(),
                    &self.path.to_string_lossy(),
                )
                .is_ok()
            {
                return;
            }
            let _ = fs::remove_file(temp);
        }
    }
}

fn is_csharp_document(value: &serde_json::Value) -> bool {
    [
        "DarkTheme",
        "Language",
        "LowSpaceThresholdPercent",
        "BackgroundUpdateDownload",
        "Accent",
        "AccentHex",
    ]
    .iter()
    .any(|key| value.get(*key).is_some())
}

fn apply_legacy_preferences(preferences: &mut AppPreferences, value: &serde_json::Value) {
    // Explicit priority: a Rust key already present always wins.
    if value.get("dark_mode").is_none() {
        if let Some(dark) = value.get("DarkTheme").and_then(|v| v.as_bool()) {
            preferences.dark_mode = dark;
        }
    }
    if value.get("language").is_none() {
        if let Some(language) = value.get("Language").and_then(|v| v.as_str()) {
            preferences.language = Language::from_code(language);
        }
    }
    if value.get("low_space_threshold").is_none() {
        if let Some(percent) = value
            .get("LowSpaceThresholdPercent")
            .and_then(|v| v.as_i64())
        {
            preferences.low_space_threshold = percent.clamp(5, 25) as u32;
        }
    }
    if value.get("background_updates").is_none() {
        if let Some(background) = value
            .get("BackgroundUpdateDownload")
            .and_then(|v| v.as_bool())
        {
            preferences.background_updates = background;
        }
    }
    if value.get("accent").is_none() {
        if let Some(accent) = value.get("Accent").and_then(|v| v.as_str()) {
            preferences.accent = legacy_accent_index(accent);
        }
    }
    if value.get("accent_hex").is_none() {
        if let Some(hex) = value.get("AccentHex").and_then(|v| v.as_str()) {
            preferences.accent_hex = normalize_hex_color(hex);
        }
    }
}

pub fn legacy_accent_index(accent: &str) -> usize {
    match accent.trim().to_ascii_lowercase().as_str() {
        "azure" | "blue" => 0,
        "mint" | "teal" | "green" => 6,
        "violet" => 3,
        "rose" | "red" => 4,
        "graphite" | "neutral" | "gray" | "grey" => 5,
        "orange" => 2,
        // Custom or unknown C# accents fall back to the Rust default.
        _ => DEFAULT_ACCENT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oc-ui-prefs-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("preferences.json")
    }

    #[test]
    fn imports_csharp_preferences_and_preserves_the_original() {
        let path = temp_path("legacy");
        let legacy = r#"{
            "DarkTheme": false,
            "Language": "en",
            "LowSpaceThresholdPercent": 18,
            "BackgroundUpdateDownload": false,
            "Accent": "azure",
            "AccentHex": null
        }"#;
        fs::write(&path, legacy).unwrap();
        let store = PreferencesStore::new(path.clone());
        let result = store.load_with_report();
        assert!(!result.preferences.dark_mode);
        assert_eq!(result.preferences.language, Language::English);
        assert_eq!(result.preferences.low_space_threshold, 18);
        assert!(!result.preferences.background_updates);
        assert_eq!(result.preferences.accent, 0);
        assert!(result.import_message.is_some());
        let preserved = path.with_file_name("preferences.csharp-1.7.1.json");
        assert_eq!(fs::read_to_string(&preserved).unwrap(), legacy);
        let rewritten = fs::read_to_string(&path).unwrap();
        assert!(rewritten.contains("\"dark_mode\""));
        fs::remove_file(path).ok();
        fs::remove_file(preserved).ok();
    }

    #[test]
    fn rust_keys_win_over_legacy_keys() {
        let path = temp_path("priority");
        fs::write(
            &path,
            r#"{"dark_mode":true,"language":"fr","light_dark":"x","DarkTheme":false,"Language":"en"}"#,
        )
        .unwrap();
        let store = PreferencesStore::new(path.clone());
        let loaded = store.load();
        assert!(loaded.dark_mode, "Rust dark_mode must win");
        assert_eq!(loaded.language, Language::French);
        fs::remove_file(path).ok();
    }

    #[test]
    fn schedule_mapping_keeps_plugin_choices_without_enabling_anything() {
        let core = CoreSchedule {
            is_enabled: true,
            create_backup: false,
            time_of_day: "07:30".to_owned(),
            days: vec![Weekday::Mon, Weekday::Wed],
            plugin_ids: vec!["system.temp".to_owned()],
        };
        let ui = ScheduleConfig::from_core(&core);
        assert!(ui.enabled);
        assert!(!ui.backup);
        assert_eq!(ui.time, "07:30");
        assert!(ui.days[0] && ui.days[2] && !ui.days[1]);
        let back = ui.to_core();
        assert_eq!(back.days, core.days);
        assert_eq!(back.plugin_ids, core.plugin_ids);
    }
}

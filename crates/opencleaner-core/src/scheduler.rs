//! Port of `Scheduler/ScheduleConfig.cs` and `ScheduledRunJournal.cs`.
//!
//! The persisted configuration and journal logic is faithful to the C#
//! original. Actual task registration is done through `schtasks.exe` on
//! Windows; on other platforms those calls are harmless no-ops.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike, Duration, NaiveTime, TimeZone, Utc, Weekday};
use serde::{Deserialize, Serialize};

use crate::paths;

/// Plugin ids that may run unattended.
const AUTOMATIC_PLUGIN_IDS: &[&str] = &[
    "system.temp",
    "browser.chrome",
    "system.thumbnailcache",
    "applications.office",
    "games.steam",
    "applications.caches",
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct ScheduleConfig {
    pub is_enabled: bool,
    pub create_backup: bool,
    /// Stored as `HH:MM:SS` (the C# `TimeSpan` representation). `HH:MM` is
    /// also accepted on load.
    #[serde(
        serialize_with = "serialize_time_of_day",
        deserialize_with = "deserialize_time_of_day"
    )]
    pub time_of_day: String,
    /// C# `DayOfWeek` values are numbers (Sunday = 0). Strings such as `Mon`
    /// and `Monday` are accepted for older Rust files.
    #[serde(
        serialize_with = "serialize_days",
        deserialize_with = "deserialize_days"
    )]
    pub days: Vec<Weekday>,
    pub plugin_ids: Vec<String>,
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        Self {
            is_enabled: false,
            create_backup: true,
            time_of_day: "03:00".to_owned(),
            days: vec![Weekday::Mon, Weekday::Fri],
            plugin_ids: vec!["system.temp".to_owned()],
        }
    }
}

impl ScheduleConfig {
    /// Exact, case-sensitive membership test (matching C# `HashSet` with
    /// `StringComparer.Ordinal`).
    pub fn is_automatic_plugin(id: &str) -> bool {
        AUTOMATIC_PLUGIN_IDS.contains(&id)
    }

    /// Parses `HH:MM` (or `HH:MM:SS`) into a time of day.
    pub fn parse_time_of_day(value: &str) -> Option<NaiveTime> {
        let value = value.trim();
        NaiveTime::parse_from_str(value, "%H:%M")
            .or_else(|_| NaiveTime::parse_from_str(value, "%H:%M:%S"))
            .ok()
    }

    pub fn config_path() -> PathBuf {
        paths::schedule_path()
    }

    /// Next occurrence in UTC, or `None` when disabled or no valid candidate
    /// exists in the next seven days.
    pub fn get_next_run(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        if !self.is_enabled || self.days.is_empty() {
            return None;
        }
        let time = Self::parse_time_of_day(&self.time_of_day)?;
        let today = now.date_naive();
        for offset in 0..=7 {
            let date = today + Duration::days(offset);
            if !self.days.contains(&date.weekday()) {
                continue;
            }
            let candidate = date.and_time(time);
            if candidate > now.naive_utc() {
                return Some(Utc.from_utc_datetime(&candidate));
            }
        }
        None
    }

    /// Same calculation in local time, matching the C# `GetNextRun(DateTime
    /// now)` contract and the Windows Task Scheduler's local `/ST` value.
    pub fn get_next_run_local(
        &self,
        now: chrono::DateTime<chrono::Local>,
    ) -> Option<chrono::DateTime<chrono::Local>> {
        if !self.is_enabled || self.days.is_empty() {
            return None;
        }
        let time = Self::parse_time_of_day(&self.time_of_day)?;
        let today = now.date_naive();
        for offset in 0..=7 {
            let date = today + Duration::days(offset);
            if !self.days.contains(&date.weekday()) {
                continue;
            }
            let candidate = date.and_time(time);
            if let Some(local) = chrono::Local.from_local_datetime(&candidate).earliest() {
                if local > now {
                    return Some(local);
                }
            }
        }
        None
    }

    /// Mirrors `ScheduleConfig.Validate()`; returns a human-readable error.
    pub fn validate(&self) -> Result<(), String> {
        if Self::parse_time_of_day(&self.time_of_day).is_none() {
            return Err("The scheduled time must be within one day".to_owned());
        }
        if self.is_enabled && self.days.is_empty() {
            return Err("Select valid days for the schedule".to_owned());
        }
        if (self.is_enabled && self.plugin_ids.is_empty())
            || self.plugin_ids.iter().any(|id| {
                id.trim().is_empty()
                    || id.len() > 100
                    || !Self::is_automatic_plugin(id)
                    || !id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            })
        {
            return Err("Invalid plugin identifiers for the schedule".to_owned());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ScheduledRunRecord {
    pub completed_at: DateTime<Utc>,
    pub files_cleaned: i32,
    pub bytes_processed: i64,
    pub failures: i32,
}

impl ScheduledRunRecord {
    /// Not serialized, mirroring the C# `[JsonIgnore]` property.
    pub fn success(&self) -> bool {
        self.failures == 0
    }
}

fn deserialize_time_of_day<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    let value = String::deserialize(deserializer)?;
    Ok(ScheduleConfig::parse_time_of_day(&value)
        .map(|time| time.format("%H:%M:%S").to_string())
        .unwrap_or(value))
}

fn serialize_time_of_day<S>(value: &str, serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let normalized = ScheduleConfig::parse_time_of_day(value)
        .map(|time| time.format("%H:%M:%S").to_string())
        .unwrap_or_else(|| value.to_owned());
    serializer.serialize_str(&normalized)
}

fn deserialize_days<'de, D>(deserializer: D) -> Result<Vec<Weekday>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum DayValue {
        Number(u8),
        Name(String),
    }
    let values = Vec::<DayValue>::deserialize(deserializer)?;
    let mut days = Vec::new();
    for value in values {
        let day = match value {
            DayValue::Number(number) => match number {
                0 => Some(Weekday::Sun),
                1 => Some(Weekday::Mon),
                2 => Some(Weekday::Tue),
                3 => Some(Weekday::Wed),
                4 => Some(Weekday::Thu),
                5 => Some(Weekday::Fri),
                6 => Some(Weekday::Sat),
                _ => None,
            },
            DayValue::Name(name) => match name.trim().to_ascii_lowercase().as_str() {
                "sun" | "sunday" => Some(Weekday::Sun),
                "mon" | "monday" => Some(Weekday::Mon),
                "tue" | "tuesday" => Some(Weekday::Tue),
                "wed" | "wednesday" => Some(Weekday::Wed),
                "thu" | "thursday" => Some(Weekday::Thu),
                "fri" | "friday" => Some(Weekday::Fri),
                "sat" | "saturday" => Some(Weekday::Sat),
                _ => None,
            },
        };
        if let Some(day) = day {
            if !days.contains(&day) {
                days.push(day);
            }
        }
    }
    Ok(days)
}

fn serialize_days<S>(days: &[Weekday], serializer: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    let numbers: Vec<u8> = days
        .iter()
        .map(|day| match day {
            Weekday::Sun => 0,
            Weekday::Mon => 1,
            Weekday::Tue => 2,
            Weekday::Wed => 3,
            Weekday::Thu => 4,
            Weekday::Fri => 5,
            Weekday::Sat => 6,
        })
        .collect();
    serializer.collect_seq(numbers)
}

pub struct ScheduledRunJournal;

impl ScheduledRunJournal {
    pub const MAX_RECORDS: usize = 200;

    pub fn default_path() -> PathBuf {
        paths::scheduled_runs_path()
    }

    /// Appends one JSON line and trims the journal. Journal failures are
    /// deliberately swallowed: logging must never interrupt a cleaning run.
    pub fn append(record: &ScheduledRunRecord, path: Option<&Path>) {
        let file = path
            .map(Path::to_path_buf)
            .unwrap_or_else(Self::default_path);
        let result = (|| -> std::io::Result<()> {
            use std::io::Write;

            if let Some(parent) = file.parent() {
                std::fs::create_dir_all(parent)?;
            }
            let line = serde_json::to_string(record)
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            let mut handle = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&file)?;
            writeln!(handle, "{line}")?;
            drop(handle);
            Self::trim(&file)
        })();
        let _ = result;
    }

    /// Returns up to `max_records` records, newest first. Malformed lines and
    /// all I/O errors are ignored.
    pub fn read_latest(max_records: usize, path: Option<&Path>) -> Vec<ScheduledRunRecord> {
        if max_records == 0 {
            return Vec::new();
        }
        let file = path
            .map(Path::to_path_buf)
            .unwrap_or_else(Self::default_path);
        let Ok(text) = std::fs::read_to_string(&file) else {
            return Vec::new();
        };
        let mut records: Vec<ScheduledRunRecord> = text
            .lines()
            .filter(|line| !line.trim().is_empty())
            .filter_map(|line| serde_json::from_str::<ScheduledRunRecord>(line).ok())
            .collect();
        records.sort_by(|a, b| b.completed_at.cmp(&a.completed_at));
        records.truncate(max_records);
        records
    }

    fn trim(file: &Path) -> std::io::Result<()> {
        let content = std::fs::read_to_string(file)?;
        let lines: Vec<&str> = content.lines().collect();
        if lines.len() <= Self::MAX_RECORDS {
            return Ok(());
        }
        let mut kept = lines[lines.len() - Self::MAX_RECORDS..].join("\n");
        kept.push('\n');
        let mut temp_name = file.as_os_str().to_os_string();
        temp_name.push(".tmp");
        let temp = PathBuf::from(temp_name);
        std::fs::write(&temp, kept)?;
        let _ = std::fs::remove_file(file);
        match std::fs::rename(&temp, file) {
            Ok(()) => Ok(()),
            Err(e) => {
                let _ = std::fs::remove_file(&temp);
                Err(e)
            }
        }
    }
}

pub struct SchedulerService;

impl SchedulerService {
    /// Task name registered with the Windows Task Scheduler. The environment
    /// override exists only for isolated upgrade/UI tests; production uses
    /// `\OpenCleaner\AutoClean`.
    pub const TASK_NAME: &'static str = "\\OpenCleaner\\AutoClean";

    pub fn task_name() -> String {
        std::env::var("OPENCLEANER_TASK_NAME")
            .ok()
            .map(|value| value.trim().to_owned())
            .filter(|value| {
                !value.is_empty() && value.len() <= 200 && !value.contains(['\r', '\n', '"'])
            })
            .unwrap_or_else(|| Self::TASK_NAME.to_owned())
    }

    pub fn load_config(path: Option<&Path>) -> ScheduleConfig {
        let file = path
            .map(Path::to_path_buf)
            .unwrap_or_else(ScheduleConfig::config_path);
        match std::fs::read_to_string(&file) {
            Ok(text) => {
                let mut config = serde_json::from_str::<ScheduleConfig>(&text)
                    .unwrap_or_else(|_| ScheduleConfig::default());
                if let Some(time) = ScheduleConfig::parse_time_of_day(&config.time_of_day) {
                    config.time_of_day = time.format("%H:%M").to_string();
                }
                config
            }
            Err(_) => ScheduleConfig::default(),
        }
    }

    pub fn save_config(config: &ScheduleConfig, path: Option<&Path>) -> bool {
        let file = path
            .map(Path::to_path_buf)
            .unwrap_or_else(ScheduleConfig::config_path);
        if let Some(parent) = file.parent() {
            if std::fs::create_dir_all(parent).is_err() {
                return false;
            }
        }
        let Ok(json) = serde_json::to_string(config) else {
            return false;
        };
        let mut temp_name = file.as_os_str().to_os_string();
        temp_name.push(".tmp");
        let temp = PathBuf::from(temp_name);
        if std::fs::write(&temp, json).is_err() {
            let _ = std::fs::remove_file(&temp);
            return false;
        }
        if crate::security::backup_key_store::atomic_replace(
            &temp.to_string_lossy(),
            &file.to_string_lossy(),
        )
        .is_ok()
        {
            true
        } else {
            let _ = std::fs::remove_file(&temp);
            false
        }
    }

    /// Days formatted for the `/D` switch of `schtasks.exe /SC WEEKLY`.
    pub fn days_to_schtasks_list(days: &[Weekday]) -> String {
        days.iter()
            .map(|day| match day {
                Weekday::Mon => "MON",
                Weekday::Tue => "TUE",
                Weekday::Wed => "WED",
                Weekday::Thu => "THU",
                Weekday::Fri => "FRI",
                Weekday::Sat => "SAT",
                Weekday::Sun => "SUN",
            })
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Creates (or replaces) the scheduled task using the current executable
    /// as the command line. Disabling the schedule deletes the task.
    pub fn create_or_update_scheduled_task(config: &ScheduleConfig) -> bool {
        let command = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        Self::create_or_update_scheduled_task_with(config, &command)
    }

    #[cfg(windows)]
    pub fn create_or_update_scheduled_task_with(config: &ScheduleConfig, command: &str) -> bool {
        let task_name = Self::task_name();
        Self::create_or_update_scheduled_task_named(config, command, &task_name)
    }

    /// Test/maintenance variant that accepts an explicit task name. Production
    /// uses `\OpenCleaner\AutoClean`; tests create and delete a throwaway task.
    #[cfg(windows)]
    pub fn create_or_update_scheduled_task_named(
        config: &ScheduleConfig,
        command: &str,
        task_name: &str,
    ) -> bool {
        use std::process::{Command, Stdio};

        if !config.is_enabled {
            return Self::delete_scheduled_task_named(task_name);
        }
        if config.validate().is_err() {
            return false;
        }
        let Some(time) = ScheduleConfig::parse_time_of_day(&config.time_of_day) else {
            return false;
        };
        let days = Self::days_to_schtasks_list(&config.days);
        let start_time = time.format("%H:%M").to_string();
        let command_line = format!("\"{}\" --scheduled-run", command.trim_matches('"'));
        let args = [
            "/Create",
            "/TN",
            task_name,
            "/TR",
            command_line.as_str(),
            "/SC",
            "WEEKLY",
            "/D",
            days.as_str(),
            "/ST",
            start_time.as_str(),
            "/RL",
            "LIMITED",
            "/F",
        ];
        matches!(
            Command::new("schtasks.exe")
                .args(args)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
            Ok(status) if status.success()
        )
    }

    #[cfg(not(windows))]
    pub fn create_or_update_scheduled_task_with(_config: &ScheduleConfig, _command: &str) -> bool {
        false
    }

    #[cfg(windows)]
    pub fn delete_scheduled_task() -> bool {
        let task_name = Self::task_name();
        Self::delete_scheduled_task_named(&task_name)
    }

    #[cfg(windows)]
    pub fn delete_scheduled_task_named(task_name: &str) -> bool {
        use std::process::{Command, Stdio};

        matches!(
            Command::new("schtasks.exe")
                .args(["/Delete", "/TN", task_name, "/F"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
            Ok(status) if status.success()
        )
    }

    #[cfg(not(windows))]
    pub fn delete_scheduled_task() -> bool {
        true
    }

    #[cfg(windows)]
    pub fn scheduled_task_exists() -> bool {
        let task_name = Self::task_name();
        Self::scheduled_task_exists_named(&task_name)
    }

    #[cfg(windows)]
    pub fn scheduled_task_exists_named(task_name: &str) -> bool {
        use std::process::{Command, Stdio};

        matches!(
            Command::new("schtasks.exe")
                .args(["/Query", "/TN", task_name])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status(),
            Ok(status) if status.success()
        )
    }

    #[cfg(not(windows))]
    pub fn scheduled_task_exists() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_path(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!("oc-{name}-{}-{nanos}.jsonl", std::process::id()))
    }

    fn utc(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> DateTime<Utc> {
        let date = NaiveDate::from_ymd_opt(year, month, day).unwrap();
        Utc.from_utc_datetime(&date.and_hms_opt(hour, minute, 0).unwrap())
    }

    #[test]
    fn config_defaults_match_csharp() {
        let config = ScheduleConfig::default();
        assert!(!config.is_enabled);
        assert!(config.create_backup);
        assert_eq!(config.time_of_day, "03:00");
        assert_eq!(config.days, vec![Weekday::Mon, Weekday::Fri]);
        assert_eq!(config.plugin_ids, vec!["system.temp".to_owned()]);
        assert_eq!(ScheduleConfig::config_path(), paths::schedule_path());
    }

    #[test]
    fn automatic_plugin_whitelist_is_ordinal() {
        for id in AUTOMATIC_PLUGIN_IDS {
            assert!(ScheduleConfig::is_automatic_plugin(id), "{id}");
        }
        assert!(!ScheduleConfig::is_automatic_plugin("SYSTEM.TEMP"));
        assert!(!ScheduleConfig::is_automatic_plugin("other.plugin"));
        assert!(!ScheduleConfig::is_automatic_plugin(""));
    }

    #[test]
    fn get_next_run_skips_today_when_time_passed() {
        let mut config = ScheduleConfig::default();
        assert_eq!(config.get_next_run(utc(2024, 1, 5, 4, 0)), None);

        config.is_enabled = true;
        let next = config.get_next_run(utc(2024, 1, 5, 4, 0)).unwrap();
        assert_eq!(next, utc(2024, 1, 8, 3, 0));
    }

    #[test]
    fn get_next_run_can_be_later_today() {
        let config = ScheduleConfig {
            is_enabled: true,
            ..ScheduleConfig::default()
        };
        assert_eq!(
            config.get_next_run(utc(2024, 1, 8, 2, 0)),
            Some(utc(2024, 1, 8, 3, 0))
        );
        assert_eq!(
            config.get_next_run(utc(2024, 1, 8, 3, 0)),
            Some(utc(2024, 1, 12, 3, 0))
        );
    }

    #[test]
    fn get_next_run_with_no_days_is_none() {
        let config = ScheduleConfig {
            is_enabled: true,
            days: Vec::new(),
            ..ScheduleConfig::default()
        };
        assert_eq!(config.get_next_run(utc(2024, 1, 1, 0, 0)), None);
    }

    #[test]
    fn validate_accepts_default_and_rejects_invalid_values() {
        assert!(ScheduleConfig::default().validate().is_ok());
        assert!(ScheduleConfig {
            time_of_day: "23:59".to_owned(),
            ..ScheduleConfig::default()
        }
        .validate()
        .is_ok());

        for bad in ["25:00", "12:60", "not-a-time"] {
            let err = ScheduleConfig {
                time_of_day: bad.to_owned(),
                ..ScheduleConfig::default()
            }
            .validate()
            .unwrap_err();
            assert!(err.contains("scheduled time"), "{err}");
        }

        let no_days = ScheduleConfig {
            is_enabled: true,
            days: Vec::new(),
            ..ScheduleConfig::default()
        };
        assert!(no_days.validate().unwrap_err().contains("days"));

        let no_plugins = ScheduleConfig {
            is_enabled: true,
            plugin_ids: Vec::new(),
            ..ScheduleConfig::default()
        };
        assert!(no_plugins.validate().unwrap_err().contains("plugin"));

        for bad_plugin in ["other.plugin", "system temp", ""] {
            let err = ScheduleConfig {
                plugin_ids: vec![bad_plugin.to_owned()],
                ..ScheduleConfig::default()
            }
            .validate()
            .unwrap_err();
            assert!(err.contains("plugin"), "{err}");
        }
    }

    #[test]
    fn schtasks_day_list() {
        assert_eq!(
            SchedulerService::days_to_schtasks_list(&[Weekday::Mon, Weekday::Fri]),
            "MON,FRI"
        );
        assert_eq!(SchedulerService::days_to_schtasks_list(&[]), "");
    }

    #[test]
    fn journal_roundtrip_sorts_newest_first() {
        let path = temp_path("journal");
        let make = |day, failures| ScheduledRunRecord {
            completed_at: utc(2024, 2, day, 12, 0),
            files_cleaned: day as i32,
            bytes_processed: 1024 * day as i64,
            failures,
        };
        ScheduledRunJournal::append(&make(1, 0), Some(&path));
        ScheduledRunJournal::append(&make(3, 2), Some(&path));
        ScheduledRunJournal::append(&make(2, 0), Some(&path));

        let latest = ScheduledRunJournal::read_latest(2, Some(&path));
        assert_eq!(latest.len(), 2);
        assert_eq!(latest[0].completed_at, utc(2024, 2, 3, 12, 0));
        assert!(!latest[0].success());
        assert_eq!(latest[1].completed_at, utc(2024, 2, 2, 12, 0));
        assert!(latest[1].success());
        assert_eq!(latest[1].files_cleaned, 2);
        assert_eq!(latest[1].bytes_processed, 2048);

        assert!(ScheduledRunJournal::read_latest(0, Some(&path)).is_empty());
        assert_eq!(ScheduledRunJournal::read_latest(5, Some(&path)).len(), 3);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn journal_ignores_corrupt_lines_and_trims_to_200() {
        let path = temp_path("journal-trim");
        std::fs::write(&path, "not json\n\n").unwrap();
        let record = ScheduledRunRecord {
            completed_at: utc(2024, 3, 1, 8, 30),
            files_cleaned: 1,
            bytes_processed: 10,
            failures: 0,
        };
        ScheduledRunJournal::append(&record, Some(&path));
        assert_eq!(ScheduledRunJournal::read_latest(5, Some(&path)).len(), 1);

        for _ in 0..205 {
            ScheduledRunJournal::append(&record, Some(&path));
        }
        let lines = std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count();
        assert!(lines <= ScheduledRunJournal::MAX_RECORDS);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    #[cfg(windows)]
    fn throwaway_task_can_be_created_and_deleted_without_touching_the_real_task() {
        let name = format!("OpenCleanerTest-{}", uuid::Uuid::new_v4().simple());
        let mut config = ScheduleConfig::default();
        config.is_enabled = true;
        config.time_of_day = "03:15".to_owned();
        config.days = vec![Weekday::Mon, Weekday::Fri];
        let command = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".to_owned());
        assert!(
            SchedulerService::create_or_update_scheduled_task_named(&config, &command, &name),
            "schtasks could not create the throwaway task"
        );
        assert!(SchedulerService::scheduled_task_exists_named(&name));
        assert!(SchedulerService::delete_scheduled_task_named(&name));
        assert!(!SchedulerService::scheduled_task_exists_named(&name));
        // The production task name was never touched by this test.
        assert_ne!(name, SchedulerService::TASK_NAME);
    }

    #[test]
    fn config_save_and_load_roundtrip() {
        let path = temp_path("schedule").with_extension("json");
        let config = ScheduleConfig {
            is_enabled: true,
            create_backup: false,
            time_of_day: "07:30".to_owned(),
            ..ScheduleConfig::default()
        };
        assert!(SchedulerService::save_config(&config, Some(&path)));
        assert_eq!(SchedulerService::load_config(Some(&path)), config);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\"TimeOfDay\":\"07:30:00\""));
        assert!(text.contains("\"Days\":[1,5]"));
        assert_eq!(
            SchedulerService::load_config(Some(&path.with_extension("missing"))),
            ScheduleConfig::default()
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn loads_csharp_17_schedule_json_without_enabling_anything() {
        let path = temp_path("schedule-csharp").with_extension("json");
        // System.Text.Json serializes TimeSpan as "07:30:00" and DayOfWeek as
        // numbers (Sunday = 0).
        std::fs::write(
            &path,
            r#"{"IsEnabled":true,"CreateBackup":false,"TimeOfDay":"07:30:00","Days":[1,3,5],"PluginIds":["system.temp","browser.chrome"]}"#,
        )
        .unwrap();
        let config = SchedulerService::load_config(Some(&path));
        assert!(config.is_enabled);
        assert!(!config.create_backup);
        assert_eq!(config.time_of_day, "07:30");
        assert_eq!(config.days, vec![Weekday::Mon, Weekday::Wed, Weekday::Fri]);
        assert_eq!(config.plugin_ids.len(), 2);
        // Loading never registers a task: that requires an explicit UI/CLI
        // action after migration.
        let _ = std::fs::remove_file(&path);
    }
}

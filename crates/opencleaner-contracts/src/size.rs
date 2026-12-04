//! Byte-size formatting shared by the plugins and the UI.
//! Port of `OpenCleaner.Contracts.SizeFormatter`.

use std::sync::{OnceLock, RwLock};

/// French defaults — the source language of the application.
const FRENCH_UNITS: [&str; 5] = ["o", "Ko", "Mo", "Go", "To"];
const ENGLISH_UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

static UNITS: OnceLock<RwLock<[String; 5]>> = OnceLock::new();

fn units() -> &'static RwLock<[String; 5]> {
    UNITS.get_or_init(|| RwLock::new(FRENCH_UNITS.map(str::to_owned)))
}

/// Adapts the unit symbols to the interface language.
pub fn configure_units(
    byte_unit: &str,
    kilobyte: &str,
    megabyte: &str,
    gigabyte: &str,
    terabyte: &str,
) {
    let mut guard = units().write().expect("size units lock poisoned");
    *guard = [
        byte_unit.to_owned(),
        kilobyte.to_owned(),
        megabyte.to_owned(),
        gigabyte.to_owned(),
        terabyte.to_owned(),
    ];
}

pub fn configure_language(language: crate::Language) {
    let u = match language {
        crate::Language::French => FRENCH_UNITS,
        crate::Language::English => ENGLISH_UNITS,
    };
    configure_units(u[0], u[1], u[2], u[3], u[4]);
}

/// Formats a byte count using C# compatible thresholds and rounding.
///
/// The original uses the (slightly unusual) TiB threshold 1_099_511_627_776
/// with two decimals, GiB 1_073_741_824 with two decimals, MiB with one, and
/// KiB with none. We reproduce those rules exactly so reports stay comparable.
pub fn format(bytes: i64) -> String {
    let units = units().read().expect("size units lock poisoned");
    if bytes >= 1_099_511_627_776 {
        format!("{:.2} {}", bytes as f64 / 1_099_511_627_776.0, units[4])
    } else if bytes >= 1_073_741_824 {
        format!("{:.2} {}", bytes as f64 / 1_073_741_824.0, units[3])
    } else if bytes >= 1_048_576 {
        format!("{:.1} {}", bytes as f64 / 1_048_576.0, units[2])
    } else if bytes >= 1_024 {
        format!("{:.0} {}", bytes as f64 / 1_024.0, units[1])
    } else {
        format!("{} {}", bytes, units[0])
    }
}

/// Object-oriented facade so callers can use `SizeFormatter::format(...)`.
pub struct SizeFormatter;

impl SizeFormatter {
    pub fn configure_units(b: &str, k: &str, m: &str, g: &str, t: &str) {
        configure_units(b, k, m, g, t);
    }
    pub fn format(bytes: i64) -> String {
        format(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_french_units() {
        configure_language(crate::Language::French);
        assert_eq!(format(0), "0 o");
        assert_eq!(format(999), "999 o");
        assert_eq!(format(1024), "1 Ko");
        assert_eq!(format(1_048_576), "1.0 Mo");
        assert_eq!(format(1_073_741_824), "1.00 Go");
    }

    #[test]
    fn formats_english_units() {
        configure_language(crate::Language::English);
        assert_eq!(format(0), "0 B");
        assert_eq!(format(2048), "2 KB");
        configure_language(crate::Language::French);
    }
}

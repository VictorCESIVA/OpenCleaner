//! Theme catalog, color math and palette derivation.
//!
//! Ported from `OpenCleaner.Core.Theming`. The palette builder is pure so the
//! UI can request a fresh set of colors at any time.

pub mod catalog;
pub mod color_math;
pub mod palette;

pub use catalog::{ThemeCatalog, ThemePreset};
pub use color_math::{ColorMath, HslColor, RgbaColor};
pub use palette::ThemePalette;

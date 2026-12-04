//! Embedded translation catalogues and the pure lookup/formatting helpers.
//!
//! The original C# service deserializes a flat `{ "key": "value" }` map with
//! `System.Text.Json`. We keep exactly the same shape here: the two files are
//! embedded verbatim with `include_str!`, parsed once into an immutable map and
//! never touched again at runtime. There is no file I/O and no extra dependency
//! (`serde_json` is already a dependency of the core crate).

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use opencleaner_contracts::Language;

/// Raw embedded catalogues (verbatim copies of the C# resources).
pub const STRINGS_FR: &str = include_str!("strings-fr.json");
pub const STRINGS_EN: &str = include_str!("strings-en.json");

/// A parsed, immutable, flat key -> text catalogue for one language.
#[derive(Debug, Clone)]
pub struct Catalog {
    language: Language,
    values: HashMap<String, String>,
}

impl Catalog {
    pub fn language(&self) -> Language {
        self.language
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Look up a key. Blank translations count as missing so the caller can
    /// fall back, mirroring `LocalizationCatalog.TryGet` in C#.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values
            .get(key)
            .map(String::as_str)
            .filter(|value| !value.trim().is_empty())
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }
}

fn parse(language: Language, json: &str) -> Catalog {
    let values: HashMap<String, String> =
        serde_json::from_str(json).expect("embedded translation catalogue must be valid JSON");
    Catalog { language, values }
}

static FR: OnceLock<Catalog> = OnceLock::new();
static EN: OnceLock<Catalog> = OnceLock::new();

/// The lazily parsed catalogue for a language.
pub fn catalog(language: Language) -> &'static Catalog {
    match language {
        Language::French => FR.get_or_init(|| parse(Language::French, STRINGS_FR)),
        Language::English => EN.get_or_init(|| parse(Language::English, STRINGS_EN)),
    }
}

/// Resolve a key against a catalogue, then French, then the key itself.
///
/// Factored out of [`resolve`] so tests can exercise the French fallback with a
/// synthetic primary catalogue (the two shipped catalogues deliberately have
/// identical key sets, so the fallback branch is otherwise never reached).
pub(crate) fn resolve_in(primary: &Catalog, key: &str) -> String {
    if key.is_empty() {
        return String::new();
    }
    if let Some(value) = primary.get(key) {
        return value.to_owned();
    }
    if primary.language() != Language::French {
        if let Some(value) = catalog(Language::French).get(key) {
            return value.to_owned();
        }
    }
    key.to_owned()
}

/// Resolve the raw template for `key` using the current language, with French
/// then the key itself as fallbacks.
pub fn resolve(language: Language, key: &str) -> String {
    resolve_in(catalog(language), key)
}

/// Replace `{name}` placeholders with the matching `(name, value)` pair.
///
/// Placeholders without a matching argument are left untouched. This also
/// covers the numeric `{0}`, `{1}`… placeholders inherited from the C#
/// catalogues: pass `("0", value)`, `("1", value)`, … as the argument names.
pub fn render(template: &str, args: &[(&str, &str)]) -> String {
    if args.is_empty() || !template.contains('{') {
        return template.to_owned();
    }

    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match args.iter().find(|(arg, _)| *arg == name) {
                    Some((_, value)) => out.push_str(*value),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                // Unclosed brace: emit it and stop scanning.
                out.push('{');
                rest = after;
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// All keys of a catalogue, useful for tests and diagnostics.
pub fn keys_for(language: Language) -> Vec<&'static str> {
    catalog(language).keys().collect()
}

/// Return `(missing_in_other, extra_in_other)` relative to `reference`.
pub fn key_diff(reference: Language, other: Language) -> (Vec<&'static str>, Vec<&'static str>) {
    let reference_keys: HashSet<_> = keys_for(reference).into_iter().collect();
    let other_keys: HashSet<_> = keys_for(other).into_iter().collect();
    let missing = reference_keys.difference(&other_keys).copied().collect();
    let extra = other_keys.difference(&reference_keys).copied().collect();
    (missing, extra)
}

#[cfg(test)]
pub(crate) fn catalog_from_pairs(language: Language, pairs: &[(&str, &str)]) -> Catalog {
    Catalog {
        language,
        values: pairs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    }
}

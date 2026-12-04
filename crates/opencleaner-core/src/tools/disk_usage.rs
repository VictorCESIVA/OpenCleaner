//! Single-pass disk usage scanner. Port of `DiskUsageService.cs`.
//!
//! Junctions and reparse points are counted as skipped but never followed.
//! The top-level subdirectories are scanned in parallel with Rayon, each
//! subtree itself being walked sequentially exactly like the C# original.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use opencleaner_contracts::CancellationToken;
use opencleaner_contracts::ProgressFn;
use rayon::prelude::*;
use serde::de::Deserializer;
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

use crate::platform;

const MIB: i64 = 1024 * 1024;

/// A directory or file together with the totals of its whole subtree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiskUsageNode {
    pub name: String,
    pub full_path: String,
    pub is_file: bool,
    /// File size, or directory size including all of its content.
    pub size: i64,
    /// Bytes of files directly contained (excluding subdirectories).
    pub direct_file_bytes: i64,
    /// Number of files in the subtree.
    pub file_count: i32,
    /// Number of directories in the subtree, including this one.
    pub directory_count: i32,
    /// Direct files too small to be listed individually.
    pub other_file_count: i32,
    pub skipped_entries: i32,
    pub is_protected: bool,
    pub last_write_time: Option<DateTime<Utc>>,
    /// Children in descending size order (both directories and files).
    pub children: Vec<DiskUsageNode>,
}

impl DiskUsageNode {
    pub fn new(name: impl Into<String>, full_path: impl Into<String>, is_file: bool) -> Self {
        Self::aggregate(name, full_path, is_file, 0, false)
    }

    /// Creates an aggregate entry (residual, synthetic total) with an explicit size.
    pub fn aggregate(
        name: impl Into<String>,
        full_path: impl Into<String>,
        is_file: bool,
        size: i64,
        is_protected: bool,
    ) -> Self {
        Self {
            name: name.into(),
            full_path: full_path.into(),
            is_file,
            size,
            direct_file_bytes: if is_file { size } else { 0 },
            file_count: 0,
            directory_count: 0,
            other_file_count: 0,
            skipped_entries: 0,
            is_protected,
            last_write_time: None,
            children: Vec::new(),
        }
    }

    pub fn directories(&self) -> impl Iterator<Item = &DiskUsageNode> {
        self.children.iter().filter(|n| !n.is_file)
    }

    pub fn files(&self) -> impl Iterator<Item = &DiskUsageNode> {
        self.children.iter().filter(|n| n.is_file)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtensionUsage {
    pub extension: String,
    pub size: i64,
    pub count: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiskUsageResult {
    pub root: DiskUsageNode,
    pub total_size: i64,
    pub total_files: i32,
    pub total_directories: i32,
    pub skipped_entries: i32,
    pub largest_files: Vec<DiskUsageNode>,
    pub extensions: Vec<ExtensionUsage>,
}

/// Wrapper around the optional "is protected" callback so that
/// [`DiskUsageOptions`] can still derive `Debug`, `Clone`, `PartialEq`,
/// `Serialize` and `Deserialize`.
#[derive(Clone, Default)]
pub struct ProtectedChecker(Option<Arc<dyn Fn(&str) -> bool + Send + Sync>>);

impl ProtectedChecker {
    pub fn new<F>(callback: F) -> Self
    where
        F: Fn(&str) -> bool + Send + Sync + 'static,
    {
        Self(Some(Arc::new(callback)))
    }

    pub fn check(&self, path: &str) -> bool {
        self.0.as_ref().map(|f| f(path)).unwrap_or(false)
    }
}

impl std::fmt::Debug for ProtectedChecker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "ProtectedChecker(callback)"
        } else {
            "ProtectedChecker"
        })
    }
}

impl PartialEq for ProtectedChecker {
    fn eq(&self, _other: &Self) -> bool {
        // Callbacks are opaque; two option sets are equal when their numeric
        // settings are equal (serde round-trips drop the callback).
        true
    }
}

impl Serialize for ProtectedChecker {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_none()
    }
}

impl<'de> Deserialize<'de> for ProtectedChecker {
    fn deserialize<D>(_deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(Self(None))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DiskUsageOptions {
    /// Minimum size for a file to appear individually.
    pub min_file_size_for_listing: i64,
    pub max_largest_files: usize,
    pub max_files_per_directory: usize,
    pub max_extensions: usize,
    pub max_parallelism: usize,
    #[serde(default)]
    pub is_protected: ProtectedChecker,
}

impl Default for DiskUsageOptions {
    fn default() -> Self {
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        Self {
            min_file_size_for_listing: MIB,
            max_largest_files: 200,
            max_files_per_directory: 256,
            max_extensions: 12,
            max_parallelism: cpus.clamp(1, 8),
            is_protected: ProtectedChecker::default(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("Dossier introuvable : {0}")]
    DirectoryNotFound(String),
    #[error("Le dossier analysé est un lien ou une jonction.")]
    ReparsePointRoot,
    #[error("Analyse annulée.")]
    Cancelled,
    #[error("{0}")]
    Io(String),
}

#[derive(Debug, Default)]
struct ExtensionsAggregator {
    values: HashMap<String, (i64, i32)>,
}

impl ExtensionsAggregator {
    fn add(&mut self, extension: &str, size: i64) {
        // C# uses StringComparer.OrdinalIgnoreCase and ToLowerInvariant().
        let key = if extension.is_empty() {
            "(aucune)".to_owned()
        } else {
            extension.to_lowercase()
        };
        let entry = self.values.entry(key).or_insert((0, 0));
        entry.0 += size;
        entry.1 += 1;
    }

    fn merge(&mut self, other: &ExtensionsAggregator) {
        for (key, (size, count)) in &other.values {
            let entry = self.values.entry(key.clone()).or_insert((0, 0));
            entry.0 += size;
            entry.1 += count;
        }
    }

    fn top(&self, count: usize) -> Vec<ExtensionUsage> {
        let mut result: Vec<ExtensionUsage> = self
            .values
            .iter()
            .map(|(extension, (size, count))| ExtensionUsage {
                extension: extension.clone(),
                size: *size,
                count: *count,
            })
            .collect();
        result.sort_by(|a, b| {
            b.size
                .cmp(&a.size)
                .then_with(|| a.extension.cmp(&b.extension))
        });
        result.truncate(count);
        result
    }
}

/// Keeps the N largest files without sorting millions of entries.
#[derive(Debug)]
struct TopFileCollector {
    capacity: usize,
    tie: bool,
    items: Vec<DiskUsageNode>,
}

impl TopFileCollector {
    fn new(capacity: usize, tie: bool) -> Self {
        Self {
            capacity: capacity.max(1),
            tie,
            items: Vec::with_capacity(capacity.min(64)),
        }
    }

    fn position(&self, size: i64) -> usize {
        self.items.partition_point(|node| node.size > size)
    }

    fn add(&mut self, node: DiskUsageNode) {
        if self.items.len() < self.capacity {
            let index = self.position(node.size);
            self.items.insert(index, node);
            return;
        }
        let smallest = self.items.last().map(|n| n.size).unwrap_or(i64::MIN);
        if node.size < smallest || (node.size == smallest && self.tie) {
            return;
        }
        self.items.pop();
        let index = self.position(node.size);
        self.items.insert(index, node);
    }

    fn merge(&mut self, other: &TopFileCollector) {
        for node in &other.items {
            self.add(node.clone());
        }
    }

    fn snapshot(&self) -> Vec<DiskUsageNode> {
        self.items.clone()
    }
}

impl Default for TopFileCollector {
    fn default() -> Self {
        Self::new(200, false)
    }
}

#[derive(Debug, Default)]
struct ScanContext {
    skipped: AtomicI32,
    extensions: Mutex<ExtensionsAggregator>,
    top_files: Mutex<TopFileCollector>,
    completed: AtomicUsize,
}

impl ScanContext {
    fn add_skipped(&self) {
        self.skipped.fetch_add(1, Ordering::Relaxed);
    }

    fn skipped(&self) -> i32 {
        self.skipped.load(Ordering::Relaxed)
    }
}

pub struct DiskUsageService;

impl DiskUsageService {
    /// Walks `root` once and builds per-directory totals, the largest files
    /// and the extension breakdown. Read-only; junctions are never followed.
    pub fn scan(
        root: impl AsRef<Path>,
        options: Option<DiskUsageOptions>,
        progress: Option<ProgressFn>,
        ct: CancellationToken,
    ) -> Result<DiskUsageResult, ScanError> {
        ct.throw_if_cancelled().map_err(|_| ScanError::Cancelled)?;
        let options = options.unwrap_or_default();
        let root = root.as_ref();
        if root.as_os_str().is_empty() {
            return Err(ScanError::InvalidInput("Chemin racine vide.".to_owned()));
        }
        let full_root = std::path::absolute(root).map_err(|e| ScanError::Io(e.to_string()))?;
        let meta = fs::symlink_metadata(&full_root)
            .map_err(|_| ScanError::DirectoryNotFound(full_root.to_string_lossy().into_owned()))?;
        if !meta.is_dir() {
            return Err(ScanError::DirectoryNotFound(
                full_root.to_string_lossy().into_owned(),
            ));
        }
        let full_root_string = full_root
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_owned();
        if meta.file_type().is_symlink() || platform::has_reparse_attribute(&full_root_string) {
            return Err(ScanError::ReparsePointRoot);
        }

        let ctx = Arc::new(ScanContext::default());
        let mut root_node = DiskUsageNode::new(full_root_string.clone(), full_root_string, false);
        root_node.last_write_time = try_last_write(&full_root);
        root_node.is_protected = options.is_protected.check(&root_node.full_path);
        root_node.directory_count = 1;

        add_direct_files(&full_root, &mut root_node, &options, &ctx, &ct)?;

        let directories = enumerate_directories(&full_root, &ctx);
        let parallelism = options.max_parallelism.max(1);
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(parallelism)
            .build();
        let built: Vec<Option<DiskUsageNode>> = match pool {
            Ok(pool) => pool.install(|| {
                directories
                    .par_iter()
                    .map(|dir| {
                        ct.throw_if_cancelled().map_err(|_| ScanError::Cancelled)?;
                        if is_reparse(dir) {
                            ctx.add_skipped();
                            return Ok(None);
                        }
                        let node = build_directory(dir, &options, &ctx, &ct)?;
                        let done = ctx.completed.fetch_add(1, Ordering::Relaxed) + 1;
                        if let Some(report) = &progress {
                            report(done as f64 / directories.len() as f64);
                        }
                        Ok(Some(node))
                    })
                    .collect::<Result<Vec<_>, ScanError>>()
            })?,
            Err(_) => directories
                .iter()
                .map(|dir| {
                    ct.throw_if_cancelled().map_err(|_| ScanError::Cancelled)?;
                    if is_reparse(dir) {
                        ctx.add_skipped();
                        return Ok(None);
                    }
                    build_directory(dir, &options, &ctx, &ct).map(Some)
                })
                .collect::<Result<Vec<_>, ScanError>>()?,
        };

        for child in built.into_iter().flatten() {
            root_node.size += child.size;
            root_node.file_count += child.file_count;
            root_node.directory_count += child.directory_count;
            root_node.skipped_entries += child.skipped_entries;
            root_node.children.push(child);
        }
        root_node.size += root_node.direct_file_bytes;
        root_node.skipped_entries = ctx.skipped();
        root_node.children.sort_by(|a, b| b.size.cmp(&a.size));

        if let Some(report) = &progress {
            report(1.0);
        }

        let extensions = ctx
            .extensions
            .lock()
            .map_err(|e| ScanError::Io(e.to_string()))?;
        let top_files = ctx
            .top_files
            .lock()
            .map_err(|e| ScanError::Io(e.to_string()))?;
        Ok(DiskUsageResult {
            total_size: root_node.size,
            total_files: root_node.file_count,
            total_directories: root_node.directory_count,
            skipped_entries: root_node.skipped_entries,
            root: root_node,
            largest_files: top_files.snapshot(),
            extensions: extensions.top(options.max_extensions),
        })
    }
}

fn try_last_write(path: &Path) -> Option<DateTime<Utc>> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    Some(DateTime::<Utc>::from(modified))
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn is_reparse(path: &Path) -> bool {
    let symlink = fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    symlink || platform::has_reparse_attribute(&path_string(path))
}

fn enumerate_directories(dir: &Path, ctx: &ScanContext) -> Vec<PathBuf> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => {
            ctx.add_skipped();
            return Vec::new();
        }
    };
    let mut result = Vec::new();
    for entry in entries.flatten() {
        match entry.file_type() {
            Ok(kind) if kind.is_dir() && !kind.is_symlink() => result.push(entry.path()),
            Ok(_) => {}
            Err(_) => ctx.add_skipped(),
        }
    }
    result
}

fn build_directory(
    dir: &Path,
    options: &DiskUsageOptions,
    ctx: &ScanContext,
    ct: &CancellationToken,
) -> Result<DiskUsageNode, ScanError> {
    ct.throw_if_cancelled().map_err(|_| ScanError::Cancelled)?;
    let mut node = DiskUsageNode::new(
        dir.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path_string(dir),
        false,
    );
    node.last_write_time = try_last_write(dir);
    node.is_protected = options.is_protected.check(&node.full_path);
    node.directory_count = 1;

    add_direct_files(dir, &mut node, options, ctx, ct)?;

    for child_dir in enumerate_directories(dir, ctx) {
        ct.throw_if_cancelled().map_err(|_| ScanError::Cancelled)?;
        if is_reparse(&child_dir) {
            ctx.add_skipped();
            node.skipped_entries += 1;
            continue;
        }
        let child = build_directory(&child_dir, options, ctx, ct)?;
        node.size += child.size;
        node.file_count += child.file_count;
        node.directory_count += child.directory_count;
        node.skipped_entries += child.skipped_entries;
        node.children.push(child);
    }

    node.size += node.direct_file_bytes;
    node.children.sort_by(|a, b| b.size.cmp(&a.size));
    Ok(node)
}

fn add_direct_files(
    dir: &Path,
    node: &mut DiskUsageNode,
    options: &DiskUsageOptions,
    ctx: &ScanContext,
    ct: &CancellationToken,
) -> Result<(), ScanError> {
    let mut listed = TopFileCollector::new(options.max_files_per_directory.max(1), true);
    let mut local_extensions = ExtensionsAggregator::default();
    let mut local_top = TopFileCollector::new(options.max_largest_files.max(1), false);
    let mut direct_bytes = 0i64;
    let mut direct_files = 0i32;

    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => {
            ctx.add_skipped();
            return Ok(());
        }
    };
    let mut checked = 0usize;
    for entry in entries.flatten() {
        checked += 1;
        if checked & 0xff == 0 {
            ct.throw_if_cancelled().map_err(|_| ScanError::Cancelled)?;
        }
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(_) => {
                ctx.add_skipped();
                node.skipped_entries += 1;
                continue;
            }
        };
        if !kind.is_file() {
            continue;
        }
        let path = entry.path();
        if kind.is_symlink() || platform::has_reparse_attribute(&path_string(&path)) {
            ctx.add_skipped();
            node.skipped_entries += 1;
            continue;
        }
        let length = match entry.metadata() {
            Ok(meta) if meta.is_file() => (meta.len() as i128).min(i64::MAX as i128) as i64,
            Ok(_) => continue,
            Err(_) => {
                ctx.add_skipped();
                node.skipped_entries += 1;
                continue;
            }
        };

        direct_bytes = direct_bytes.saturating_add(length);
        direct_files += 1;
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let extension = Path::new(&file_name)
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy().to_lowercase()))
            .unwrap_or_default();
        local_extensions.add(&extension, length);

        if length >= options.min_file_size_for_listing {
            let mut file_node = DiskUsageNode::new(file_name, path_string(&path), true);
            file_node.size = length;
            file_node.direct_file_bytes = length;
            file_node.file_count = 1;
            file_node.last_write_time = try_last_write(&path);
            listed.add(file_node.clone());
            local_top.add(file_node);
        }
    }

    ct.throw_if_cancelled().map_err(|_| ScanError::Cancelled)?;
    node.direct_file_bytes = direct_bytes;
    node.file_count = direct_files;
    node.children.extend(listed.snapshot());
    node.other_file_count = (direct_files - node.children.len() as i32).max(0);

    if let Ok(mut extensions) = ctx.extensions.lock() {
        extensions.merge(&local_extensions);
    }
    if let Ok(mut top) = ctx.top_files.lock() {
        top.merge(&local_top);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_defaults_match_original() {
        let options = DiskUsageOptions::default();
        assert_eq!(options.min_file_size_for_listing, MIB);
        assert_eq!(options.max_largest_files, 200);
        assert_eq!(options.max_files_per_directory, 256);
        assert_eq!(options.max_extensions, 12);
        assert!((1..=8).contains(&options.max_parallelism));
    }

    #[test]
    fn aggregate_file_sets_direct_bytes() {
        let node = DiskUsageNode::aggregate("x", r"C:\x", true, 42, true);
        assert_eq!(node.direct_file_bytes, 42);
        assert_eq!(node.size, 42);
        assert!(node.is_protected);
    }

    #[test]
    fn top_collector_keeps_largest_without_ties() {
        let mut collector = TopFileCollector::new(2, false);
        for size in [1, 5, 3, 9, 4] {
            collector.add(DiskUsageNode::aggregate(
                size.to_string(),
                "",
                true,
                size,
                false,
            ));
        }
        assert_eq!(
            collector
                .snapshot()
                .iter()
                .map(|n| n.size)
                .collect::<Vec<_>>(),
            vec![9, 5]
        );
    }

    #[test]
    fn top_collector_keeps_first_on_tie_when_requested() {
        let mut collector = TopFileCollector::new(2, true);
        for name in ["a", "b", "c"] {
            collector.add(DiskUsageNode::aggregate(name, "", true, 7, false));
        }
        let names: Vec<_> = collector
            .snapshot()
            .iter()
            .map(|n| n.name.clone())
            .collect();
        // C#'s BinarySearch inserts an equal-size item at the found index (0),
        // so the newest equal item leads; "c" is skipped once the cap is full.
        assert_eq!(names, vec!["b", "a"]);
    }

    #[test]
    fn extensions_aggregate_and_sort() {
        let mut agg = ExtensionsAggregator::default();
        agg.add(".txt", 10);
        agg.add(".TXT", 5);
        agg.add("", 2);
        let top = agg.top(2);
        assert_eq!(top[0].extension, ".txt");
        assert_eq!(top[0].size, 15);
        assert_eq!(top[0].count, 2);
        assert_eq!(top[1].extension, "(aucune)");
    }
}

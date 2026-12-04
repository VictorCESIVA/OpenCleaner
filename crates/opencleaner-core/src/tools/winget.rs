//! winget command wrapper, upgrade-list parser and upgrade orchestration.
//! Ports of `WingetService.cs`, `WingetUpgradeParser.cs`,
//! `WingetUpgradeService.cs`, `WingetPackageId.cs` and the model files.

use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use opencleaner_contracts::CancellationToken;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};

/// Progress callback for winget's textual output.
pub type WingetProgressFn = Arc<dyn Fn(&str) + Send + Sync>;

// ---------------------------------------------------------------------------
// Models
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WingetUpgradeItem {
    pub id: String,
    pub name: String,
    pub current_version: String,
    pub available_version: String,
    pub source: String,
    pub has_unknown_version: bool,
    pub name_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WingetUpgradeList {
    pub items: Vec<WingetUpgradeItem>,
    pub warnings: Vec<String>,
    pub exit_code: i32,
    pub parse_failed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WingetUpgradeTarget {
    pub id: String,
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default = "default_scope")]
    pub scope: String,
    #[serde(default)]
    pub include_unknown: bool,
}

impl WingetUpgradeTarget {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            source: default_source(),
            scope: default_scope(),
            include_unknown: false,
        }
    }
}

fn default_source() -> String {
    "winget".to_owned()
}
fn default_scope() -> String {
    "default".to_owned()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WingetPackageUpdate {
    pub id: String,
    pub phase: String,
    pub exit_code: i32,
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WingetBatchResult {
    pub packages: Vec<WingetPackageUpdate>,
    pub succeeded: i32,
    pub failed: i32,
    pub cancelled: i32,
}

impl WingetBatchResult {
    pub fn was_cancelled(&self) -> bool {
        self.cancelled > 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WingetUpgradePhase;

impl WingetUpgradePhase {
    pub const RUNNING: &'static str = "running";
    pub const OUTPUT: &'static str = "output";
    pub const SUCCEEDED: &'static str = "succeeded";
    pub const FAILED: &'static str = "failed";
    pub const CANCELLED: &'static str = "cancelled";
    pub const SKIPPED: &'static str = "skipped";
}

pub const WINGET_PHASE_RUNNING: &str = WingetUpgradePhase::RUNNING;
pub const WINGET_PHASE_OUTPUT: &str = WingetUpgradePhase::OUTPUT;
pub const WINGET_PHASE_SUCCEEDED: &str = WingetUpgradePhase::SUCCEEDED;
pub const WINGET_PHASE_FAILED: &str = WingetUpgradePhase::FAILED;
pub const WINGET_PHASE_CANCELLED: &str = WingetUpgradePhase::CANCELLED;
pub const WINGET_PHASE_SKIPPED: &str = WingetUpgradePhase::SKIPPED;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WingetResult {
    pub exit_code: i32,
    pub output: String,
    #[serde(default)]
    pub timed_out: bool,
    #[serde(default)]
    pub truncated: bool,
    #[serde(default)]
    pub error: String,
}

// ---------------------------------------------------------------------------
// Package identifiers
// ---------------------------------------------------------------------------

pub struct WingetPackageId;

impl WingetPackageId {
    pub const MAX_LENGTH: usize = 200;

    fn pattern() -> &'static Regex {
        static RE: OnceLock<Regex> = OnceLock::new();
        RE.get_or_init(|| {
            RegexBuilder::new(r"^[A-Za-z0-9][A-Za-z0-9._+~-]{0,199}\z")
                .case_insensitive(true)
                .build()
                .expect("valid package id regex")
        })
    }

    pub fn is_valid(id: &str) -> bool {
        !id.is_empty() && Self::pattern().is_match(id)
    }

    /// Deduplicates identifiers case-insensitively, preserving first-seen order.
    pub fn distinct(ids: &[String]) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut result = Vec::new();
        for id in ids {
            if seen.insert(id.to_lowercase()) {
                result.push(id.clone());
            }
        }
        result
    }
}

// ---------------------------------------------------------------------------
// Process runner
// ---------------------------------------------------------------------------

pub struct WingetService;

impl WingetService {
    pub const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
    pub const MAX_OUTPUT_LINES: usize = 10_000;
    pub const MAX_LINE_LENGTH: usize = 8192;
    pub const TIMEOUT: Duration = Duration::from_secs(30);
    const IS_AVAILABLE_TIMEOUT: Duration = Duration::from_secs(5);

    pub fn is_available() -> bool {
        let mut child = match Command::new("winget")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(_) => return false,
        };
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => return status.success(),
                Ok(None) => {
                    if start.elapsed() >= Self::IS_AVAILABLE_TIMEOUT {
                        let _ = child.kill();
                        let _ = child.wait();
                        return false;
                    }
                }
                Err(_) => return false,
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Runs winget with an argument vector. Output is UTF-8 (lossy) and bounded
    /// by bytes, lines and per-line length. The child is killed on cancellation
    /// or timeout.
    pub fn run(
        arguments: &[String],
        progress: Option<WingetProgressFn>,
        ct: CancellationToken,
        executable_path: &str,
    ) -> Result<WingetResult, String> {
        if arguments.is_empty() {
            return Err("Au moins un argument est requis.".to_owned());
        }
        let mut command = Command::new(executable_path);
        command
            .args(arguments)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW — match ProcessStartInfo.CreateNoWindow.
            command.creation_flags(0x0800_0000);
        }

        let mut child = command
            .spawn()
            .map_err(|e| format!("winget n'a pas pu être démarré : {e}"))?;
        let stdout = child.stdout.take().expect("stdout piped");
        let stderr = child.stderr.take().expect("stderr piped");

        let budget = Arc::new(Mutex::new(OutputBudget::default()));
        let reported = Arc::new(AtomicUsize::new(0));
        let out = Arc::new(Mutex::new(BoundedOutput::new(
            budget.clone(),
            progress.clone(),
            reported.clone(),
        )));
        let err = Arc::new(Mutex::new(BoundedOutput::new(
            budget.clone(),
            progress,
            reported,
        )));
        let out_thread = spawn_pump(stdout, out.clone());
        let err_thread = spawn_pump(stderr, err.clone());

        let start = Instant::now();
        let mut timed_out = false;
        let exit_code = loop {
            if ct.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                let _ = out_thread.join();
                let _ = err_thread.join();
                return Err("winget annulé.".to_owned());
            }
            match child.try_wait() {
                Ok(Some(status)) => break status.code().unwrap_or(-1),
                Ok(None) => {
                    if !timed_out && start.elapsed() >= Self::TIMEOUT {
                        timed_out = true;
                        let _ = child.kill();
                        let _ = child.wait();
                        continue;
                    }
                    if timed_out && start.elapsed() > Self::TIMEOUT + Duration::from_secs(5) {
                        let _ = out_thread.join();
                        let _ = err_thread.join();
                        return Err("winget n'a pas pu être arrêté.".to_owned());
                    }
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = out_thread.join();
                    let _ = err_thread.join();
                    return Err(format!("winget n'a pas pu être surveillé : {e}"));
                }
            }
            thread::sleep(Duration::from_millis(20));
        };

        let _ = out_thread.join();
        let _ = err_thread.join();
        let truncated = { budget.lock().map(|b| b.truncated).unwrap_or(false) };
        let (stdout_text, out_line_truncated, out_lines) = {
            let guard = out.lock().map_err(|e| e.to_string())?;
            (guard.text.clone(), guard.line_truncated, guard.line_count)
        };
        let (stderr_text, err_line_truncated, err_lines) = {
            let guard = err.lock().map_err(|e| e.to_string())?;
            (guard.text.clone(), guard.line_truncated, guard.line_count)
        };
        let _ = (out_lines, err_lines);
        let truncated = truncated || out_line_truncated || err_line_truncated;
        let mut output = stdout_text.trim_end().to_owned();
        if truncated {
            const NOTICE: &str = "[sortie tronquée]";
            if !output.contains(NOTICE) {
                output = if output.is_empty() {
                    NOTICE.to_owned()
                } else {
                    format!("{output}\n{NOTICE}")
                };
            }
        }
        Ok(WingetResult {
            exit_code,
            output,
            timed_out,
            truncated,
            error: stderr_text.trim_end().to_owned(),
        })
    }

    /// Splits a command line the way `ProcessStartInfo.ArgumentList` does in
    /// the original: quotes group arguments, `\"` is an escaped quote.
    pub fn split_arguments(command_line: &str) -> Result<Vec<String>, String> {
        let chars: Vec<char> = command_line.chars().collect();
        let mut result = Vec::new();
        let mut current = String::new();
        let mut quoted = false;
        let mut i = 0usize;
        while i < chars.len() {
            let c = chars[i];
            if c == '\\' && i + 1 < chars.len() && chars[i + 1] == '"' {
                current.push('"');
                i += 1;
            } else if c == '"' {
                quoted = !quoted;
            } else if c.is_whitespace() && !quoted {
                if !current.is_empty() {
                    result.push(std::mem::take(&mut current));
                }
            } else {
                current.push(c);
            }
            i += 1;
        }
        if quoted {
            return Err("Guillemet non fermé.".to_owned());
        }
        if !current.is_empty() {
            result.push(current);
        }
        if result.is_empty() {
            return Err("Au moins un argument est requis.".to_owned());
        }
        Ok(result)
    }
}

#[derive(Debug, Default)]
struct OutputBudget {
    bytes: usize,
    lines: usize,
    truncated: bool,
}

impl OutputBudget {
    fn try_reserve(&mut self, bytes: usize) -> bool {
        if self.lines >= WingetService::MAX_OUTPUT_LINES
            || self.bytes.saturating_add(bytes) > WingetService::MAX_OUTPUT_BYTES
        {
            self.truncated = true;
            return false;
        }
        self.bytes += bytes;
        self.lines += 1;
        true
    }
}

struct BoundedOutput {
    budget: Arc<Mutex<OutputBudget>>,
    progress: Option<WingetProgressFn>,
    reported: Arc<AtomicUsize>,
    text: String,
    line_truncated: bool,
    line_count: usize,
}

impl BoundedOutput {
    fn new(
        budget: Arc<Mutex<OutputBudget>>,
        progress: Option<WingetProgressFn>,
        reported: Arc<AtomicUsize>,
    ) -> Self {
        Self {
            budget,
            progress,
            reported,
            text: String::new(),
            line_truncated: false,
            line_count: 0,
        }
    }

    fn append(&mut self, mut line: String) {
        if line.chars().count() > WingetService::MAX_LINE_LENGTH {
            line = line.chars().take(WingetService::MAX_LINE_LENGTH).collect();
            self.line_truncated = true;
        }
        let bytes = line.len() + 1;
        let reserved = self
            .budget
            .lock()
            .map(|mut b| b.try_reserve(bytes))
            .unwrap_or(false);
        if !reserved {
            return;
        }
        self.text.push_str(&line);
        self.text.push('\n');
        self.line_count += 1;
        let should_report =
            self.reported.fetch_add(1, Ordering::Relaxed) < WingetService::MAX_OUTPUT_LINES;
        if should_report {
            if let Some(progress) = &self.progress {
                progress(&line);
            }
        }
    }
}

fn spawn_pump<R>(reader: R, sink: Arc<Mutex<BoundedOutput>>) -> thread::JoinHandle<()>
where
    R: Read + Send + 'static,
{
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer) {
                Ok(0) => break,
                Ok(_) => {
                    while matches!(buffer.last(), Some(b'\n' | b'\r')) {
                        buffer.pop();
                    }
                    let line = String::from_utf8_lossy(&buffer).into_owned();
                    if let Ok(mut output) = sink.lock() {
                        output.append(line);
                    }
                }
                Err(_) => break,
            }
        }
    })
}

// ---------------------------------------------------------------------------
// Upgrade list parser
// ---------------------------------------------------------------------------

struct ParserRegexes {
    ansi_csi: Regex,
    ansi_osc: Regex,
    column_separator: Regex,
    footer: Regex,
    ellipsis: Regex,
}

fn regexes() -> &'static ParserRegexes {
    static RE: OnceLock<ParserRegexes> = OnceLock::new();
    RE.get_or_init(|| ParserRegexes {
        ansi_csi: Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]").expect("ansi csi regex"),
        ansi_osc: Regex::new(r"\x1b\][^\x07]*(?:\x07|\x1b\\)").expect("ansi osc regex"),
        column_separator: Regex::new(r"\s{2,}").expect("column separator regex"),
        footer: Regex::new(r"^\s*\d+\s+.*\.\s*$").expect("footer regex"),
        ellipsis: Regex::new(r"(?:\.\.\.|…)\s*$").expect("ellipsis regex"),
    })
}

const UNKNOWN_VERSIONS: &[&str] = &[
    "",
    "unknown",
    "inconnu",
    "inconnue",
    "inconnu(e)",
    "?",
    "—",
    "–",
    "-",
    "n/a",
    "n/d",
];

const NO_MATCH_MESSAGES: &[&str] = &[
    "no installed package found",
    "no applicable update",
    "no applicable upgrade",
    "no upgrades available",
    "no update available",
    "aucun paquet",
    "aucune mise à niveau",
    "aucune mise a jour",
    "aucune mise à jour",
    "aucun logiciel",
    "aucune application",
];

const WARNING_PREFIXES: &[&str] = &[
    "warning",
    "avertissement",
    "attention",
    "error",
    "erreur",
    "échec",
    "echec",
    "failed",
    "impossible",
];

pub struct WingetUpgradeParser;

impl WingetUpgradeParser {
    pub const MAX_ROWS: usize = 1000;
    pub const MAX_LINE_LENGTH: usize = 8192;
    pub const MAX_WARNINGS: usize = 100;
    pub const MAX_WARNING_BYTES: usize = 16 * 1024;

    pub fn parse(output: &str, exit_code: i32) -> WingetUpgradeList {
        let text = strip_control(output);
        let lines = split_lines(&text);
        let re = regexes();
        let mut warnings: Vec<String> = Vec::new();
        let mut warning_bytes = 0usize;

        let mut header_index: Option<usize> = None;
        let mut fallback_index: Option<usize> = None;
        let mut layout: Option<ColumnLayout> = None;
        let mut no_match = false;
        let mut zero_upgrades = false;
        let mut has_content = false;

        for (i, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            has_content = true;
            if is_no_match(line) {
                no_match = true;
                continue;
            }
            if re.footer.is_match(line) {
                zero_upgrades = read_footer_count(line) == 0;
                break;
            }
            if is_warning(line) {
                push_warning(&mut warnings, &mut warning_bytes, line, Self::MAX_WARNINGS);
            }
            if header_index.is_none() && is_header(line) {
                header_index = Some(i);
                layout = try_get_column_layout(line);
                continue;
            }
            if header_index.is_none()
                && fallback_index.is_none()
                && try_parse_row(line, None).is_some()
            {
                fallback_index = Some(i);
            }
        }

        if no_match || zero_upgrades {
            return WingetUpgradeList {
                items: Vec::new(),
                warnings,
                exit_code,
                parse_failed: false,
            };
        }

        let start = header_index.map(|i| i + 1).or(fallback_index);
        let Some(start) = start else {
            return WingetUpgradeList {
                items: Vec::new(),
                warnings,
                exit_code,
                parse_failed: has_content,
            };
        };

        let mut items = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut rows_truncated = false;
        for line in lines.iter().skip(start) {
            if line.is_empty() {
                continue;
            }
            if re.footer.is_match(line) || is_no_match(line) {
                break;
            }
            if is_warning(line) {
                push_warning(&mut warnings, &mut warning_bytes, line, Self::MAX_WARNINGS);
            }
            let Some(item) = try_parse_row(line, layout) else {
                continue;
            };
            if items.len() >= Self::MAX_ROWS {
                rows_truncated = true;
                break;
            }
            // C# uses HashSet<string>(StringComparer.OrdinalIgnoreCase).
            if seen.insert(format!("{}\0{}", item.id, item.source).to_lowercase()) {
                items.push(item);
            }
        }
        if rows_truncated {
            push_warning(
                &mut warnings,
                &mut warning_bytes,
                &format!("Liste tronquée à {} mises à niveau.", Self::MAX_ROWS),
                Self::MAX_WARNINGS,
            );
        }
        WingetUpgradeList {
            items,
            warnings,
            exit_code,
            parse_failed: false,
        }
    }

    /// Test-friendly entry point mirroring the C# `internal` overload.
    pub fn try_parse_row(line: &str) -> Option<WingetUpgradeItem> {
        try_parse_row(line, None)
    }
}

fn push_warning(warnings: &mut Vec<String>, bytes: &mut usize, value: &str, max_warnings: usize) {
    if warnings.len() >= max_warnings {
        return;
    }
    let needed = value.len() + 1;
    if *bytes + needed > WingetUpgradeParser::MAX_WARNING_BYTES {
        return;
    }
    warnings.push(value.to_owned());
    *bytes += needed;
}

#[derive(Debug, Clone, Copy)]
struct ColumnLayout {
    id: usize,
    version: usize,
    available: usize,
    source: usize,
}

impl ColumnLayout {
    fn is_valid(&self) -> bool {
        self.id > 0
            && self.version > self.id
            && self.available > self.version
            && self.source > self.available
    }
}

fn try_parse_row(line: &str, layout: Option<ColumnLayout>) -> Option<WingetUpgradeItem> {
    let trimmed = line.trim();
    if trimmed.is_empty() || regexes().footer.is_match(trimmed) {
        return None;
    }
    if let Some(layout) = layout {
        if layout.is_valid() {
            if let Some(item) = try_slice_row(line, layout) {
                return Some(item);
            }
        }
    }

    let tokens: Vec<&str> = regexes().column_separator.split(trimmed).collect();
    if tokens.len() < 5 {
        return None;
    }
    let source = tokens.last()?.trim();
    if !is_allowed_source(source) {
        return None;
    }
    let id = tokens[tokens.len() - 4].trim();
    if !WingetPackageId::is_valid(id) || has_ellipsis(id) {
        return None;
    }
    let current = tokens[tokens.len() - 3].trim();
    let available = tokens[tokens.len() - 2].trim();
    let name = tokens[..tokens.len() - 4].join("  ");
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    Some(WingetUpgradeItem {
        id: id.to_owned(),
        name: name.to_owned(),
        current_version: current.to_owned(),
        available_version: available.to_owned(),
        source: source.to_lowercase(),
        has_unknown_version: is_unknown_version(current) || is_unknown_version(available),
        name_truncated: has_ellipsis(name),
    })
}

fn try_slice_row(line: &str, layout: ColumnLayout) -> Option<WingetUpgradeItem> {
    if line.len() < layout.source {
        return None;
    }
    let name = line.get(..layout.id)?.trim();
    let id = line.get(layout.id..layout.version)?.trim();
    let current = line.get(layout.version..layout.available)?.trim();
    let available = line.get(layout.available..layout.source)?.trim();
    let source = line.get(layout.source..)?.trim();
    if name.is_empty() || !is_allowed_source(source) {
        return None;
    }
    if !WingetPackageId::is_valid(id) || has_ellipsis(id) {
        return None;
    }
    Some(WingetUpgradeItem {
        id: id.to_owned(),
        name: name.to_owned(),
        current_version: current.to_owned(),
        available_version: available.to_owned(),
        source: source.to_lowercase(),
        has_unknown_version: is_unknown_version(current) || is_unknown_version(available),
        name_truncated: has_ellipsis(name),
    })
}

fn try_get_column_layout(header: &str) -> Option<ColumnLayout> {
    let trimmed = header.trim_end();
    let id = find_label(trimmed, &["ID", "Identifiant"])?;
    let version = find_label(trimmed, &["Version"])?;
    let available = find_label(trimmed, &["Disponible", "Available"])?;
    let source = trimmed.rfind(' ')? + 1;
    let layout = ColumnLayout {
        id,
        version,
        available,
        source,
    };
    if layout.is_valid() {
        Some(layout)
    } else {
        None
    }
}

fn find_label(line: &str, labels: &[&str]) -> Option<usize> {
    for label in labels {
        let pattern = format!(r"\b{}\b", regex::escape(label));
        let re = RegexBuilder::new(&pattern)
            .case_insensitive(true)
            .build()
            .ok()?;
        if let Some(found) = re.find(line) {
            return Some(found.start());
        }
    }
    None
}

fn strip_control(text: &str) -> String {
    let mut value = text.trim_start_matches('\u{feff}').to_owned();
    value = value.replace("\r\n", "\n").replace('\r', "\n");
    let re = regexes();
    value = re.ansi_csi.replace_all(&value, "").into_owned();
    value = re.ansi_osc.replace_all(&value, "").into_owned();
    value.trim_start_matches('\u{feff}').to_owned()
}

fn split_lines(text: &str) -> Vec<String> {
    text.split('\n')
        .map(|line| {
            let truncated: String = if line.chars().count() > WingetUpgradeParser::MAX_LINE_LENGTH {
                line.chars()
                    .take(WingetUpgradeParser::MAX_LINE_LENGTH)
                    .collect()
            } else {
                line.to_owned()
            };
            truncated.trim().to_owned()
        })
        .collect()
}

fn is_header(line: &str) -> bool {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 4 {
        return false;
    }
    if is_allowed_source(tokens[tokens.len() - 1]) {
        return false;
    }
    tokens
        .iter()
        .any(|token| token.eq_ignore_ascii_case("ID") || token.eq_ignore_ascii_case("Identifiant"))
}

fn is_no_match(line: &str) -> bool {
    let lower = line.to_lowercase();
    NO_MATCH_MESSAGES
        .iter()
        .any(|message| lower.contains(message))
}

fn read_footer_count(line: &str) -> i64 {
    let trimmed = line.trim_start();
    let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<i64>().unwrap_or(-1)
}

fn is_warning(line: &str) -> bool {
    let value = line.trim_start();
    WARNING_PREFIXES.iter().any(|prefix| {
        value
            .get(..prefix.len())
            .map(|head| head.eq_ignore_ascii_case(prefix))
            .unwrap_or(false)
    })
}

fn has_ellipsis(value: &str) -> bool {
    regexes().ellipsis.is_match(value)
}

fn is_unknown_version(value: &str) -> bool {
    let normalized = value.trim();
    UNKNOWN_VERSIONS
        .iter()
        .any(|unknown| normalized.eq_ignore_ascii_case(unknown))
}

// ---------------------------------------------------------------------------
// Upgrade service
// ---------------------------------------------------------------------------

pub const WINGET_SOURCE: &str = "winget";
pub const STORE_SOURCE: &str = "msstore";
pub const DEFAULT_SCOPE: &str = "default";
pub const USER_SCOPE: &str = "user";
pub const MACHINE_SCOPE: &str = "machine";

pub const LIST_ARGUMENTS: &[&str] = &[
    "list",
    "--upgrade-available",
    "--include-unknown",
    "--accept-source-agreements",
    "--disable-interactivity",
];

pub fn is_allowed_source(source: &str) -> bool {
    source.eq_ignore_ascii_case(WINGET_SOURCE) || source.eq_ignore_ascii_case(STORE_SOURCE)
}

pub fn is_allowed_scope(scope: &str) -> bool {
    scope.eq_ignore_ascii_case(DEFAULT_SCOPE)
        || scope.eq_ignore_ascii_case(USER_SCOPE)
        || scope.eq_ignore_ascii_case(MACHINE_SCOPE)
}

pub struct WingetUpgradeService;

impl WingetUpgradeService {
    pub fn list(
        ct: CancellationToken,
        progress: Option<WingetProgressFn>,
        executable_path: &str,
    ) -> Result<WingetUpgradeList, String> {
        let args: Vec<String> = LIST_ARGUMENTS.iter().map(|s| (*s).to_owned()).collect();
        let result = WingetService::run(&args, progress, ct, executable_path)?;
        let mut output = result.output;
        if !result.error.trim().is_empty() {
            output = if output.is_empty() {
                result.error
            } else {
                format!("{output}\n{}", result.error)
            };
        }
        Ok(WingetUpgradeParser::parse(&output, result.exit_code))
    }

    pub fn build_upgrade_arguments(target: &WingetUpgradeTarget) -> Result<Vec<String>, String> {
        if !WingetPackageId::is_valid(&target.id) {
            return Err("Identifiant de paquet winget invalide.".to_owned());
        }
        if !is_allowed_source(&target.source) {
            return Err("Source winget invalide.".to_owned());
        }
        if !is_allowed_scope(&target.scope) {
            return Err("Portée winget invalide.".to_owned());
        }

        let source = target.source.to_lowercase();
        let scope = target.scope.to_lowercase();
        let mut arguments = vec![
            "upgrade".to_owned(),
            "--id".to_owned(),
            target.id.clone(),
            "--exact".to_owned(),
            "--source".to_owned(),
            source,
        ];
        if !scope.eq_ignore_ascii_case(DEFAULT_SCOPE) {
            arguments.push("--scope".to_owned());
            arguments.push(scope);
        }
        if target.include_unknown {
            arguments.push("--include-unknown".to_owned());
        }
        arguments.push("--silent".to_owned());
        arguments.push("--accept-package-agreements".to_owned());
        arguments.push("--accept-source-agreements".to_owned());
        arguments.push("--disable-interactivity".to_owned());
        Ok(arguments)
    }

    /// Sequential batch upgrade producing one final record per package.
    pub fn upgrade_batch(
        targets: &[WingetUpgradeTarget],
        ct: CancellationToken,
        progress: Option<WingetProgressFn>,
        executable_path: &str,
    ) -> WingetBatchResult {
        let mut result = WingetBatchResult {
            packages: Vec::new(),
            succeeded: 0,
            failed: 0,
            cancelled: 0,
        };
        for target in targets {
            if ct.is_cancelled() {
                result.cancelled += 1;
                result.packages.push(WingetPackageUpdate {
                    id: target.id.clone(),
                    phase: WingetUpgradePhase::CANCELLED.to_owned(),
                    exit_code: -1,
                    message: None,
                });
                continue;
            }
            let args = match Self::build_upgrade_arguments(target) {
                Ok(args) => args,
                Err(message) => {
                    result.failed += 1;
                    result.packages.push(WingetPackageUpdate {
                        id: target.id.clone(),
                        phase: WingetUpgradePhase::SKIPPED.to_owned(),
                        exit_code: -1,
                        message: Some(message),
                    });
                    continue;
                }
            };
            if let Some(report) = &progress {
                report(&format!("{} : installation…", target.id));
            }
            result.packages.push(WingetPackageUpdate {
                id: target.id.clone(),
                phase: WingetUpgradePhase::RUNNING.to_owned(),
                exit_code: 0,
                message: None,
            });
            match WingetService::run(&args, progress.clone(), ct.clone(), executable_path) {
                Ok(run) if run.timed_out => {
                    result.cancelled += 1;
                    result.packages.push(WingetPackageUpdate {
                        id: target.id.clone(),
                        phase: WingetUpgradePhase::CANCELLED.to_owned(),
                        exit_code: run.exit_code,
                        message: Some("Délai dépassé".to_owned()),
                    });
                }
                Ok(run) if run.exit_code == 0 => {
                    result.succeeded += 1;
                    result.packages.push(WingetPackageUpdate {
                        id: target.id.clone(),
                        phase: WingetUpgradePhase::SUCCEEDED.to_owned(),
                        exit_code: 0,
                        message: None,
                    });
                }
                Ok(run) => {
                    result.failed += 1;
                    let message = if run.error.trim().is_empty() {
                        run.output
                    } else {
                        run.error
                    };
                    result.packages.push(WingetPackageUpdate {
                        id: target.id.clone(),
                        phase: WingetUpgradePhase::FAILED.to_owned(),
                        exit_code: run.exit_code,
                        message: Some(message),
                    });
                }
                Err(message) => {
                    if ct.is_cancelled() {
                        result.cancelled += 1;
                        result.packages.push(WingetPackageUpdate {
                            id: target.id.clone(),
                            phase: WingetUpgradePhase::CANCELLED.to_owned(),
                            exit_code: -1,
                            message: None,
                        });
                    } else {
                        result.failed += 1;
                        result.packages.push(WingetPackageUpdate {
                            id: target.id.clone(),
                            phase: WingetUpgradePhase::FAILED.to_owned(),
                            exit_code: -1,
                            message: Some(message),
                        });
                    }
                }
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed_width_row(
        name: &str,
        id: &str,
        current: &str,
        available: &str,
        source: &str,
    ) -> String {
        format!("{name:<30}{id:<25}{current:<14}{available:<14}{source}")
    }

    #[test]
    fn package_id_validation() {
        assert!(WingetPackageId::is_valid("Google.Chrome"));
        assert!(WingetPackageId::is_valid("9nblggh4n0vr"));
        assert!(WingetPackageId::is_valid("A"));
        assert!(WingetPackageId::is_valid("Foo_Bar+Test~1.2-3"));
        assert!(!WingetPackageId::is_valid(""));
        assert!(!WingetPackageId::is_valid(".chrome"));
        assert!(!WingetPackageId::is_valid("has space"));
        assert!(!WingetPackageId::is_valid("bad/id"));
        assert!(!WingetPackageId::is_valid(&"a".repeat(201)));
        assert!(WingetPackageId::is_valid(&"a".repeat(200)));
    }

    #[test]
    fn package_id_distinct_is_case_insensitive_and_ordered() {
        let ids = vec!["Foo.Bar".to_owned(), "foo.bar".to_owned(), "Baz".to_owned()];
        assert_eq!(WingetPackageId::distinct(&ids), vec!["Foo.Bar", "Baz"]);
    }

    #[test]
    fn parses_french_header_and_rows() {
        let header = fixed_width_row("Nom", "ID", "Version", "Disponible", "Source");
        let output = format!(
            "{header}\n{}\n{}\n2 mises à niveau disponibles.\n",
            fixed_width_row("Google Chrome", "Google.Chrome", "120.0", "121.0", "winget"),
            fixed_width_row("Microsoft Edge", "Microsoft.Edge", "1.0", "2.0", "msstore"),
        );
        let list = WingetUpgradeParser::parse(&output, 0);
        assert!(!list.parse_failed);
        assert_eq!(list.items.len(), 2);
        assert_eq!(list.items[0].id, "Google.Chrome");
        assert_eq!(list.items[0].current_version, "120.0");
        assert_eq!(list.items[1].source, "msstore");
    }

    #[test]
    fn parses_english_rows_without_header() {
        let output =
            "Mozilla Firefox  Mozilla.Firefox  119.0  120.0  winget\n\n1 upgrade available.\n";
        let list = WingetUpgradeParser::parse(output, 0);
        assert_eq!(list.items.len(), 1);
        assert_eq!(list.items[0].name, "Mozilla Firefox");
        assert_eq!(list.items[0].id, "Mozilla.Firefox");
    }

    #[test]
    fn detects_no_match_and_zero_footer() {
        let empty = WingetUpgradeParser::parse("Aucune mise à jour disponible.", 0);
        assert!(empty.items.is_empty());
        assert!(!empty.parse_failed);
        let zero = WingetUpgradeParser::parse("Nom ID Version Disponible Source\n0 upgrades.\n", 0);
        assert!(zero.items.is_empty());
    }

    #[test]
    fn strips_ansi_and_collects_warnings_and_dedupes() {
        let output = "\u{feff}\x1b[1;31mNom ID Version Disponible Source\x1b[0m\n\
                      Avertissement : détail mineur\n\
                      App  Foo.Bar  1.0  2.0  winget\n\
                      App  FOO.BAR  1.0  2.0  winget\n";
        let list = WingetUpgradeParser::parse(output, 0);
        assert_eq!(list.items.len(), 1);
        // C# scans warnings in both the header-detection and row-extraction
        // passes, so a warning before the first data row is recorded twice.
        assert_eq!(list.warnings.len(), 2);
        assert!(list.warnings.iter().all(|w| w.starts_with("Avertissement")));
    }

    #[test]
    fn unknown_versions_and_truncated_names() {
        let item = WingetUpgradeParser::try_parse_row(
            "Some Very Long App...  Foo.Bar  unknown  2.0  winget",
        )
        .unwrap();
        assert!(item.has_unknown_version);
        assert!(item.name_truncated);
        assert_eq!(item.id, "Foo.Bar");
    }

    #[test]
    fn split_arguments_handles_quotes_and_escapes() {
        let args =
            WingetService::split_arguments("upgrade --id \"Foo Bar\" --exact --source winget")
                .unwrap();
        assert_eq!(
            args,
            vec!["upgrade", "--id", "Foo Bar", "--exact", "--source", "winget"]
        );
        let escaped = WingetService::split_arguments(r#"--id "A\"B""#).unwrap();
        assert_eq!(escaped, vec!["--id", "A\"B"]);
        assert!(WingetService::split_arguments("\"unclosed").is_err());
    }

    #[test]
    fn build_upgrade_arguments_validates_and_orders() {
        let target = WingetUpgradeTarget::new("Foo.Bar");
        let args = WingetUpgradeService::build_upgrade_arguments(&target).unwrap();
        assert_eq!(args[0], "upgrade");
        assert_eq!(args[2], "Foo.Bar");
        assert!(args.contains(&"--exact".to_owned()));
        assert!(!args.contains(&"--scope".to_owned()));
        let scoped = WingetUpgradeTarget {
            scope: "machine".to_owned(),
            include_unknown: true,
            ..target
        };
        let args = WingetUpgradeService::build_upgrade_arguments(&scoped).unwrap();
        assert!(args.contains(&"--scope".to_owned()));
        assert!(args.contains(&"machine".to_owned()));
        assert!(args.contains(&"--include-unknown".to_owned()));
        assert!(
            WingetUpgradeService::build_upgrade_arguments(&WingetUpgradeTarget {
                source: "evil".to_owned(),
                ..WingetUpgradeTarget::new("Foo")
            })
            .is_err()
        );
    }

    #[test]
    fn source_and_scope_allowlists() {
        assert!(is_allowed_source("WINGET"));
        assert!(is_allowed_source("msstore"));
        assert!(!is_allowed_source("other"));
        assert!(is_allowed_scope("USER"));
        assert!(is_allowed_scope("machine"));
        assert!(!is_allowed_scope("kernel"));
    }
}

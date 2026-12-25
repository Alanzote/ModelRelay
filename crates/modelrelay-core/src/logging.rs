//! Typed, content-free structured JSONL operator logger.
//!
//! Writes bounded newline-delimited JSON records (`schema: 1`) under
//! `<install-dir>/logs/operator-<YYYYMMDDTHHMMSSZ>-<pid>.jsonl` with
//! rotation (`4 MiB`, up to `4` rotations per run) and startup retention
//! pruning (`<= 16` regular files). Prompts, responses, tool arguments,
//! permits, and secrets are structurally excluded.
use crate::{Error, Result, ipc::sanitize_detail};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;

pub const LOG_SCHEMA: u32 = 1;
pub const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_ROTATIONS_PER_RUN: u32 = 4;
pub const MAX_RETAINED_FILES: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LogValue {
    Bool(bool),
    Int(i64),
    Uint(u64),
    Str(String),
}

impl LogValue {
    pub fn sanitized_str(raw: &str) -> Option<Self> {
        sanitize_detail(raw).map(Self::Str)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogRecord {
    pub schema: u32,
    pub ts: String,
    pub level: LogLevel,
    pub component: String,
    pub event: String,
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fields: BTreeMap<String, LogValue>,
}

/// Pure-Rust civil date from days since Unix epoch (1970-01-01).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(m <= 2);
    (year, m as u32, d as u32)
}

/// Format Unix epoch milliseconds as UTC ISO-8601 (`YYYY-MM-DDTHH:MM:SS.mmmZ`).
pub fn format_utc_iso8601_ms(epoch_ms: u128) -> String {
    let total_secs = (epoch_ms / 1_000) as i64;
    let millis = (epoch_ms % 1_000) as u32;
    let days = total_secs.div_euclid(86_400);
    let rem = total_secs.rem_euclid(86_400) as u32;
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

/// Format Unix epoch milliseconds as compact UTC filename stamp (`YYYYMMDDTHHMMSSZ`).
pub fn format_utc_filename_stamp(epoch_ms: u128) -> String {
    let total_secs = (epoch_ms / 1_000) as i64;
    let days = total_secs.div_euclid(86_400);
    let rem = total_secs.rem_euclid(86_400) as u32;
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}{month:02}{day:02}T{hour:02}{min:02}{sec:02}Z")
}

fn now_epoch_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    let reparse = meta.file_attributes() & 0x400 != 0;
    #[cfg(not(windows))]
    let reparse = false;
    meta.file_type().is_symlink() || reparse
}

fn ensure_safe_logs_dir(base: &Path) -> Result<PathBuf> {
    let base_meta = fs::symlink_metadata(base).map_err(|_| Error::File)?;
    if !base_meta.is_dir() || is_reparse_or_symlink(&base_meta) {
        return Err(Error::Path);
    }
    let dir = base.join("logs");
    match fs::symlink_metadata(&dir) {
        Ok(m) => {
            if !m.is_dir() || is_reparse_or_symlink(&m) {
                return Err(Error::Path);
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fs::create_dir(&dir).map_err(|_| Error::File)?;
            let m = fs::symlink_metadata(&dir).map_err(|_| Error::File)?;
            if !m.is_dir() || is_reparse_or_symlink(&m) {
                return Err(Error::Path);
            }
        }
        Err(_) => return Err(Error::File),
    }
    Ok(dir)
}

fn is_operator_log_name(name: &str) -> bool {
    name.starts_with("operator-") && name.ends_with(".jsonl")
}

/// Remove oldest regular `operator-*.jsonl` files in `logs_dir` so at most `keep` remain.
pub fn prune_old_logs(logs_dir: &Path, keep: usize) -> Result<usize> {
    let mut regular_files: Vec<(String, PathBuf)> = Vec::new();
    let entries = fs::read_dir(logs_dir).map_err(|_| Error::File)?;
    for entry in entries {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() || is_reparse_or_symlink(&meta) {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if is_operator_log_name(&name) {
            regular_files.push((name, path));
        }
    }
    // Filenames begin with UTC timestamp (`operator-YYYYMMDDTHHMMSSZ-...`), so lexicographic
    // order matches chronological order. Keep the newest `keep` files.
    regular_files.sort_by(|a, b| a.0.cmp(&b.0));
    let mut removed = 0usize;
    if regular_files.len() > keep {
        let drop_count = regular_files.len() - keep;
        for (_, path) in regular_files.into_iter().take(drop_count) {
            if fs::remove_file(path).is_ok() {
                removed += 1;
            }
        }
    }
    Ok(removed)
}

pub struct Logger {
    dir: PathBuf,
    stem: String,
    file: Option<File>,
    written: u64,
    rotation: u32,
    max_file_bytes: u64,
    max_rotations: u32,
    pid: u32,
    run_id: Option<String>,
}

impl Logger {
    pub fn open_with_limits(
        base: &Path,
        max_file_bytes: u64,
        max_rotations: u32,
        max_retained: usize,
    ) -> Result<Self> {
        let dir = ensure_safe_logs_dir(base)?;
        let _ = prune_old_logs(&dir, max_retained.saturating_sub(1));
        let pid = std::process::id();
        let stamp = format_utc_filename_stamp(now_epoch_ms());
        let (stem, file) = create_unique_log_file(&dir, &stamp, pid)?;
        Ok(Self {
            dir,
            stem,
            file: Some(file),
            written: 0,
            rotation: 0,
            max_file_bytes,
            max_rotations,
            pid,
            run_id: None,
        })
    }

    pub fn open(base: &Path) -> Result<Self> {
        Self::open_with_limits(
            base,
            MAX_FILE_BYTES,
            MAX_ROTATIONS_PER_RUN,
            MAX_RETAINED_FILES,
        )
    }

    pub fn set_run_id(&mut self, run_id: &str) {
        self.run_id = sanitize_detail(run_id);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn write_entry(
        &mut self,
        level: LogLevel,
        component: &str,
        event: &str,
        request_id: Option<&str>,
        plugin_id: Option<&str>,
        reason: Option<&str>,
        detail: Option<&str>,
        raw_fields: BTreeMap<String, LogValue>,
    ) {
        let mut fields = BTreeMap::new();
        for (k, v) in raw_fields {
            let Some(clean_key) = sanitize_ident(&k) else {
                continue;
            };
            let clean_val = match v {
                LogValue::Str(s) => match LogValue::sanitized_str(&s) {
                    Some(v) => v,
                    None => continue,
                },
                other => other,
            };
            fields.insert(clean_key, clean_val);
        }
        let record = LogRecord {
            schema: LOG_SCHEMA,
            ts: format_utc_iso8601_ms(now_epoch_ms()),
            level,
            component: sanitize_ident(component).unwrap_or_else(|| "unknown".into()),
            event: sanitize_ident(event).unwrap_or_else(|| "event".into()),
            pid: self.pid,
            run_id: self.run_id.clone(),
            request_id: request_id.and_then(sanitize_detail),
            plugin_id: plugin_id.and_then(sanitize_detail),
            reason: reason.and_then(sanitize_detail),
            detail: detail.and_then(sanitize_detail),
            fields,
        };
        let Ok(mut line) = serde_json::to_vec(&record) else {
            return;
        };
        line.push(b'\n');
        let bytes_len = line.len() as u64;

        if self.written > 0 && self.written.saturating_add(bytes_len) > self.max_file_bytes {
            self.rotate();
        }
        let Some(file) = self.file.as_mut() else {
            return;
        };
        if file
            .write_all(&line)
            .and_then(|()| file.sync_data())
            .is_ok()
        {
            self.written = self.written.saturating_add(bytes_len);
        }
    }

    fn rotate(&mut self) {
        self.file = None;
        if self.rotation >= self.max_rotations {
            return;
        }
        self.rotation += 1;
        let next_path = self
            .dir
            .join(format!("{}-r{}.jsonl", self.stem, self.rotation));
        if let Ok(meta) = fs::symlink_metadata(&self.dir)
            && (!meta.is_dir() || is_reparse_or_symlink(&meta))
        {
            return;
        }
        if let Ok(file) = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(next_path)
        {
            self.file = Some(file);
            self.written = 0;
        }
    }
}

fn create_unique_log_file(dir: &Path, stamp: &str, pid: u32) -> Result<(String, File)> {
    for attempt in 0u32..16 {
        let stem = if attempt == 0 {
            format!("operator-{stamp}-{pid}")
        } else {
            format!("operator-{stamp}-{pid}-{attempt}")
        };
        let path = dir.join(format!("{stem}.jsonl"));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((stem, file)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(Error::File),
        }
    }
    Err(Error::File)
}

fn sanitize_ident(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        .take(64)
        .collect();
    (!cleaned.is_empty()).then_some(cleaned)
}

static GLOBAL: OnceLock<Mutex<Logger>> = OnceLock::new();

pub fn init(base: &Path) -> Result<()> {
    let logger = Logger::open(base)?;
    GLOBAL.set(Mutex::new(logger)).map_err(|_| Error::File)?;
    std::panic::set_hook(Box::new(|info| {
        let mut fields = BTreeMap::new();
        if let Some(loc) = info.location() {
            if let Some(v) = LogValue::sanitized_str(loc.file()) {
                fields.insert("file".into(), v);
            }
            fields.insert("line".into(), LogValue::Uint(u64::from(loc.line())));
        }
        emit_full(
            LogLevel::Error,
            "panic",
            "panic",
            None,
            None,
            None,
            None,
            fields,
        );
    }));
    Ok(())
}

pub fn set_run_id(run_id: &str) {
    if let Some(lock) = GLOBAL.get()
        && let Ok(mut guard) = lock.lock()
    {
        guard.set_run_id(run_id);
    }
}

#[allow(clippy::too_many_arguments)]
pub fn emit_full(
    level: LogLevel,
    component: &str,
    event: &str,
    request_id: Option<&str>,
    plugin_id: Option<&str>,
    reason: Option<&str>,
    detail: Option<&str>,
    fields: BTreeMap<String, LogValue>,
) {
    if let Some(lock) = GLOBAL.get()
        && let Ok(mut guard) = lock.lock()
    {
        guard.write_entry(
            level, component, event, request_id, plugin_id, reason, detail, fields,
        );
    }
}

pub fn emit(level: LogLevel, component: &str, event: &str, detail: Option<&str>) {
    emit_full(
        level,
        component,
        event,
        None,
        None,
        None,
        detail,
        BTreeMap::new(),
    );
}

pub fn emit_reason(
    level: LogLevel,
    component: &str,
    event: &str,
    reason: &str,
    detail: Option<&str>,
) {
    emit_full(
        level,
        component,
        event,
        None,
        None,
        Some(reason),
        detail,
        BTreeMap::new(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch_dir(name: &str) -> PathBuf {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "modelrelay-log-test-{name}-{}-{uniq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn utc_iso8601_formats_epoch_and_leap_day_accurately() {
        assert_eq!(format_utc_iso8601_ms(0), "1970-01-01T00:00:00.000Z");
        // 2024-02-29T12:34:56.789Z == 1709210096789 ms
        assert_eq!(
            format_utc_iso8601_ms(1_709_210_096_789),
            "2024-02-29T12:34:56.789Z"
        );
        assert_eq!(
            format_utc_filename_stamp(1_709_210_096_789),
            "20240229T123456Z"
        );
    }

    #[test]
    fn logger_writes_sanitized_jsonl_rotates_and_caps_rotations() {
        let dir = scratch_dir("rotate");
        let mut logger = Logger::open_with_limits(&dir, 300, 2, 16).unwrap();
        logger.set_run_id("run-42");
        for i in 0..12 {
            let mut fields = BTreeMap::new();
            fields.insert("seq".into(), LogValue::Uint(i));
            fields.insert("note".into(), LogValue::Str("line1\n\x00line2".into()));
            logger.write_entry(
                LogLevel::Info,
                "scheduler",
                "profile_switch",
                Some("req-1"),
                Some("lmstudio"),
                None,
                Some("detail\twith\r\ncontrols"),
                fields,
            );
        }
        drop(logger);
        let logs_dir = dir.join("logs");
        let mut files: Vec<PathBuf> = fs::read_dir(&logs_dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        files.sort();
        // Initial file + at most 2 rotations = 3 files max.
        assert_eq!(files.len(), 3);
        let mut parsed = 0usize;
        for f in &files {
            for line in fs::read_to_string(f).unwrap().lines() {
                let rec: LogRecord = serde_json::from_str(line).unwrap();
                assert_eq!(rec.schema, 1);
                assert_eq!(rec.run_id.as_deref(), Some("run-42"));
                assert_eq!(rec.detail.as_deref(), Some("detail with controls"));
                assert_eq!(
                    rec.fields.get("note"),
                    Some(&LogValue::Str("line1 line2".into()))
                );
                assert!(rec.ts.ends_with('Z'));
                parsed += 1;
            }
        }
        assert!((3..12).contains(&parsed));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_retention_prunes_oldest_operator_jsonl_files() {
        let dir = scratch_dir("prune");
        let logs_dir = dir.join("logs");
        fs::create_dir_all(&logs_dir).unwrap();
        for i in 0..20 {
            let name = format!("operator-20260101T0000{i:02}Z-100.jsonl");
            fs::write(logs_dir.join(name), "{}\n").unwrap();
        }
        // Unrelated file must NOT be deleted.
        fs::write(logs_dir.join("keep-me.txt"), "ok\n").unwrap();

        let _logger = Logger::open_with_limits(&dir, MAX_FILE_BYTES, 4, 16).unwrap();
        let mut names: Vec<String> = fs::read_dir(&logs_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert!(names.contains(&"keep-me.txt".to_owned()));
        let op_files: Vec<_> = names.iter().filter(|n| is_operator_log_name(n)).collect();
        assert_eq!(op_files.len(), 16);
        assert!(!names.contains(&"operator-20260101T000000Z-100.jsonl".to_owned()));
        assert!(!names.contains(&"operator-20260101T000004Z-100.jsonl".to_owned()));
        assert!(names.contains(&"operator-20260101T000005Z-100.jsonl".to_owned()));
        let _ = fs::remove_dir_all(&dir);
    }
}

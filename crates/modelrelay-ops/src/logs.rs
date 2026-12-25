//! Shared read-only structured operator log reader for `modelrelay logs` and `modelrelay-ui`.
use crate::{OpsResult, fs_safe};
use modelrelay_core::logging::{LogLevel, LogRecord, LogValue};
use serde::Serialize;
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
};

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;

pub const MAX_LOG_READ_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_LINE_BYTES: u64 = 64 * 1024;
pub const MAX_TAIL: usize = 2_000;

#[derive(Clone, Debug)]
pub struct LogQuery {
    pub tail: usize,
    pub min_level: Option<LogLevel>,
    pub component: Option<String>,
    pub run_id: Option<String>,
    pub file: Option<PathBuf>,
}

impl Default for LogQuery {
    fn default() -> Self {
        Self {
            tail: 50,
            min_level: None,
            component: None,
            run_id: None,
            file: None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct LogInspectResult {
    pub file: Option<String>,
    pub available_files: Vec<String>,
    pub total_parsed: usize,
    pub matched: usize,
    pub malformed_lines: usize,
    pub truncated_tail: bool,
    pub entries: Vec<LogRecord>,
}

fn is_reparse_or_symlink(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    let reparse = meta.file_attributes() & 0x400 != 0;
    #[cfg(not(windows))]
    let reparse = false;
    meta.file_type().is_symlink() || reparse
}

fn is_operator_log_name(name: &str) -> bool {
    name.starts_with("operator-") && name.ends_with(".jsonl")
}

/// List regular `operator-*.jsonl` files under `<install_dir>/logs/` sorted newest-first.
pub fn list_log_files(install_dir: &Path) -> OpsResult<Vec<PathBuf>> {
    let logs_dir = install_dir.join("logs");
    if !fs_safe::check_directory_chain(&logs_dir)? {
        return Ok(Vec::new());
    }
    let mut found: Vec<(String, PathBuf)> = Vec::new();
    let entries = fs::read_dir(&logs_dir)
        .map_err(|e| format!("cannot read logs directory {}: {e}", logs_dir.display()))?;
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
            found.push((name, path));
        }
    }
    // Newest first based on UTC stamp filename.
    found.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(found.into_iter().map(|(_, p)| p).collect())
}

fn open_safe_log_file(path: &Path) -> OpsResult<File> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let abs_parent = if parent.is_absolute() {
            parent.to_path_buf()
        } else {
            std::env::current_dir()
                .map_err(|e| format!("cannot resolve working directory: {e}"))?
                .join(parent)
        };
        if !fs_safe::check_directory_chain(&abs_parent)? {
            return Err(format!(
                "log directory does not exist: {}",
                parent.display()
            ));
        }
    }
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("cannot inspect log file {}: {e}", path.display()))?;
    if !meta.is_file() || is_reparse_or_symlink(&meta) {
        return Err(format!(
            "unsafe log file (symlink, reparse point, or non-regular): {}",
            path.display()
        ));
    }
    if meta.len() > MAX_LOG_READ_BYTES {
        return Err(format!(
            "log file exceeds 16 MiB safety limit ({} bytes): {}",
            meta.len(),
            path.display()
        ));
    }
    File::open(path).map_err(|e| format!("cannot open log file {}: {e}", path.display()))
}

/// Inspect a structured operator JSONL log file with bounded filtering and tailing.
pub fn inspect_logs(install_dir: &Path, query: &LogQuery) -> OpsResult<LogInspectResult> {
    let tail_limit = query.tail.min(MAX_TAIL);
    let available = list_log_files(install_dir)?;
    let available_files: Vec<String> = available
        .iter()
        .map(|p| fs_safe::strip_verbatim(p).display().to_string())
        .collect();

    let target = match &query.file {
        Some(p) => p.clone(),
        None => match available.first() {
            Some(newest) => newest.clone(),
            None => {
                return Ok(LogInspectResult {
                    file: None,
                    available_files,
                    total_parsed: 0,
                    matched: 0,
                    malformed_lines: 0,
                    truncated_tail: false,
                    entries: Vec::new(),
                });
            }
        },
    };

    let file = open_safe_log_file(&target)?;
    let mut reader = BufReader::new(file);
    let mut total_parsed = 0usize;
    let mut matched = 0usize;
    let mut malformed_lines = 0usize;
    let mut ring: VecDeque<LogRecord> = VecDeque::with_capacity(tail_limit.min(256));
    let mut buf = Vec::new();

    loop {
        buf.clear();
        let n = reader
            .by_ref()
            .take(MAX_LINE_BYTES + 1)
            .read_until(b'\n', &mut buf)
            .map_err(|e| format!("failed reading log file {}: {e}", target.display()))?;
        if n == 0 {
            break;
        }
        if n as u64 > MAX_LINE_BYTES {
            malformed_lines += 1;
            // Drain remainder of oversized line cleanly.
            if !buf.ends_with(b"\n") {
                let mut discard = Vec::new();
                while let Ok(read) = reader.by_ref().take(4096).read_until(b'\n', &mut discard) {
                    if read == 0 || discard.ends_with(b"\n") {
                        break;
                    }
                    discard.clear();
                }
            }
            continue;
        }
        let Ok(text) = std::str::from_utf8(&buf) else {
            malformed_lines += 1;
            continue;
        };
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<LogRecord>(trimmed) else {
            malformed_lines += 1;
            continue;
        };
        total_parsed += 1;
        if let Some(min) = query.min_level
            && record.level < min
        {
            continue;
        }
        if let Some(ref comp) = query.component
            && !record.component.eq_ignore_ascii_case(comp)
        {
            continue;
        }
        if let Some(ref rid) = query.run_id
            && record.run_id.as_deref() != Some(rid.as_str())
        {
            continue;
        }
        matched += 1;
        if tail_limit > 0 {
            if ring.len() == tail_limit {
                ring.pop_front();
            }
            ring.push_back(record);
        }
    }

    let entries: Vec<LogRecord> = ring.into_iter().collect();
    let truncated_tail = matched > entries.len();
    let file_display = fs_safe::strip_verbatim(&target).display().to_string();
    Ok(LogInspectResult {
        file: Some(file_display),
        available_files,
        total_parsed,
        matched,
        malformed_lines,
        truncated_tail,
        entries,
    })
}

pub fn format_logs_text(res: &LogInspectResult) -> String {
    let Some(ref file) = res.file else {
        return "No operator log files found under logs/.\n".to_owned();
    };
    let mut out = format!(
        "Log: {file} ({} shown / {} matched / {} parsed",
        res.entries.len(),
        res.matched,
        res.total_parsed
    );
    if res.malformed_lines > 0 {
        out.push_str(&format!(
            ", {} malformed lines skipped",
            res.malformed_lines
        ));
    }
    out.push_str(")\n");
    for rec in &res.entries {
        out.push_str(&format!(
            "{} [{:<5}] {}: {}",
            rec.ts,
            rec.level.as_str().to_ascii_uppercase(),
            rec.component,
            rec.event
        ));
        if let Some(ref rid) = rec.run_id {
            out.push_str(&format!(" run={rid}"));
        }
        if let Some(ref reason) = rec.reason {
            out.push_str(&format!(" reason={reason}"));
        }
        if let Some(ref detail) = rec.detail {
            out.push_str(&format!(" detail=\"{detail}\""));
        }
        for (k, v) in &rec.fields {
            match v {
                LogValue::Bool(b) => out.push_str(&format!(" {k}={b}")),
                LogValue::Int(n) => out.push_str(&format!(" {k}={n}")),
                LogValue::Uint(n) => out.push_str(&format!(" {k}={n}")),
                LogValue::Str(s) => out.push_str(&format!(" {k}=\"{s}\"")),
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use modelrelay_core::logging::Logger;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn scratch_dir(name: &str) -> PathBuf {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "modelrelay-ops-logs-{name}-{}-{uniq}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn inspect_logs_filters_tails_and_counts_malformed_lines() {
        let dir = scratch_dir("filter");
        let mut logger = Logger::open(&dir).unwrap();
        logger.set_run_id("run-1");
        logger.write_entry(
            LogLevel::Debug,
            "proxy",
            "tick",
            None,
            None,
            None,
            None,
            Default::default(),
        );
        logger.write_entry(
            LogLevel::Info,
            "operator",
            "ready",
            None,
            None,
            None,
            Some("listener up"),
            Default::default(),
        );
        logger.write_entry(
            LogLevel::Error,
            "scheduler",
            "blocked",
            None,
            None,
            Some("QuiescenceUnverified"),
            Some("drift"),
            Default::default(),
        );
        drop(logger);

        let log_file = list_log_files(&dir).unwrap().remove(0);
        // Append one malformed line to ensure graceful skipping + counting.
        fs::OpenOptions::new()
            .append(true)
            .open(&log_file)
            .unwrap()
            .write_all(b"{not-json}\n")
            .unwrap();

        let all = inspect_logs(&dir, &LogQuery::default()).unwrap();
        assert_eq!(all.total_parsed, 3);
        assert_eq!(all.malformed_lines, 1);
        assert_eq!(all.entries.len(), 3);

        let errs = inspect_logs(
            &dir,
            &LogQuery {
                min_level: Some(LogLevel::Warn),
                component: Some("scheduler".into()),
                run_id: Some("run-1".into()),
                ..LogQuery::default()
            },
        )
        .unwrap();
        assert_eq!(errs.entries.len(), 1);
        assert_eq!(errs.entries[0].event, "blocked");

        let tailed = inspect_logs(
            &dir,
            &LogQuery {
                tail: 1,
                ..LogQuery::default()
            },
        )
        .unwrap();
        assert!(tailed.truncated_tail);
        assert_eq!(tailed.entries.len(), 1);
        assert_eq!(tailed.entries[0].event, "blocked");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspect_logs_rejects_oversized_file() {
        let dir = scratch_dir("oversized");
        let big = dir.join("big.jsonl");
        let f = File::create(&big).unwrap();
        f.set_len(MAX_LOG_READ_BYTES + 1).unwrap();
        let err = inspect_logs(
            &dir,
            &LogQuery {
                file: Some(big),
                ..LogQuery::default()
            },
        )
        .unwrap_err();
        assert!(err.contains("16 MiB"), "{err}");
        let _ = fs::remove_dir_all(&dir);
    }
}

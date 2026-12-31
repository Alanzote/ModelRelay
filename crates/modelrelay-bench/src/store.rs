//! Content-free per-run artifact storage under `<install_dir>/benchmarks/<run-id>/`
//! (`plan.json`, incremental `trials.jsonl`, `summary.json`, `summary.csv`, and `baselines.json`).
use crate::{
    agentic::AgenticSummary,
    spec::{BENCH_SCHEMA, BenchMode, BenchPlan, EngineMode, WorkloadSuite},
    spill::{CandidateStatus, CandidateSummary},
};
use modelrelay_monitor::HostInfo;
use modelrelay_ops::fs_safe::{atomic_replace, check_directory_chain, read_regular_text};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrialRecord {
    pub candidate_id: String,
    pub candidate_label: String,
    pub case_name: String,
    pub round: u32,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub completion_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttft_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefill_tps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decode_tps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub makespan_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_per_wall_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_overlap_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch_ms: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunSummary {
    pub schema: u32,
    pub run_id: String,
    pub relay_version: String,
    pub created_unix_s: u64,
    pub mode: BenchMode,
    pub engine: EngineMode,
    pub suite: WorkloadSuite,
    pub plan_sha256: String,
    pub completed: bool,
    pub cancelled: bool,
    pub duration_s: f64,
    pub host: HostInfo,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<CandidateSummary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agentic: Option<AgenticSummary>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaselinesDoc {
    pub schema: u32,
    pub baselines: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunIndexEntry {
    pub run_id: String,
    pub path: PathBuf,
    pub created_unix_s: u64,
    pub mode: BenchMode,
    pub engine: EngineMode,
    pub completed: bool,
    pub cancelled: bool,
    pub candidate_count: usize,
    pub baseline_names: Vec<String>,
}

pub fn benchmarks_root(install_dir: &Path) -> PathBuf {
    install_dir.join("benchmarks")
}

pub fn new_run_id(mode: BenchMode) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let tag = match mode {
        BenchMode::Verify => "verify",
        BenchMode::Prefill => "prefill",
        BenchMode::Sweep => "sweep",
        BenchMode::Switch => "switch",
        BenchMode::Agentic => "agentic",
    };
    format!("{tag}-{ts}-{}", std::process::id())
}

pub fn prepare_run_dir(
    install_dir: &Path,
    explicit_out: Option<&Path>,
    run_id: &str,
) -> Result<PathBuf, String> {
    let dir = match explicit_out {
        Some(p) => p.to_path_buf(),
        None => benchmarks_root(install_dir).join(run_id),
    };
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create benchmarks root: {e}"))?;
        check_directory_chain(parent)?;
    }
    fs::create_dir_all(&dir).map_err(|e| format!("failed to create run directory: {e}"))?;
    check_directory_chain(&dir)?;
    Ok(dir)
}

pub fn write_plan(run_dir: &Path, plan: &BenchPlan) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(plan).map_err(|e| e.to_string())?;
    atomic_replace(&run_dir.join("plan.json"), &bytes, "plan.json")
}

pub fn append_trial(run_dir: &Path, trial: &TrialRecord) -> Result<(), String> {
    let mut line = serde_json::to_string(trial).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(run_dir.join("trials.jsonl"))
        .map_err(|e| format!("failed to open trials.jsonl: {e}"))?;
    file.write_all(line.as_bytes())
        .and_then(|()| file.flush())
        .map_err(|e| format!("failed to write trials.jsonl: {e}"))
}

pub fn write_summary(run_dir: &Path, summary: &RunSummary) -> Result<(), String> {
    let json_bytes = serde_json::to_vec_pretty(summary).map_err(|e| e.to_string())?;
    atomic_replace(&run_dir.join("summary.json"), &json_bytes, "summary.json")?;
    let csv = render_summary_csv(summary);
    atomic_replace(&run_dir.join("summary.csv"), csv.as_bytes(), "summary.csv")?;
    Ok(())
}

pub fn render_summary_csv(summary: &RunSummary) -> String {
    let mut out = String::from(
        "id,label,status,context,max_parallel,runtime,load_s,ttft_ms,prefill_tps,decode_tps,output_per_wall_s,switch_ms,peak_vram_mib,free_vram_mib,rank_score\n",
    );
    let opt = |v: Option<f64>| v.map(|n| format!("{n:.2}")).unwrap_or_default();
    for c in &summary.candidates {
        let status = match c.status {
            CandidateStatus::Pass => "pass",
            CandidateStatus::SpillRisk => "spill_risk",
            CandidateStatus::Failed => "failed",
        };
        let load_s = c.load_ms.map(|m| m as f64 / 1000.0);
        let line = format!(
            "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}\n",
            csv_escape(&c.id),
            csv_escape(&c.label),
            status,
            c.context,
            c.max_parallel,
            csv_escape(c.runtime_id.as_deref().unwrap_or("")),
            opt(load_s),
            opt(c.median_ttft_ms),
            opt(c.median_prefill_tps),
            opt(c.median_decode_tps),
            opt(c.median_output_per_wall_s),
            opt(c.median_switch_ms),
            opt(c.hardware.peak_vram_mib),
            opt(c.hardware.min_free_vram_mib),
            opt(c.rank_score),
        );
        out.push_str(&line);
    }
    out
}

pub(crate) fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

pub fn load_summary(path_or_dir: &Path) -> Result<RunSummary, String> {
    let file = if path_or_dir.is_dir() {
        path_or_dir.join("summary.json")
    } else {
        path_or_dir.to_path_buf()
    };
    let doc = read_regular_text(&file, 8 * 1024 * 1024)?
        .ok_or_else(|| format!("summary file not found: {}", file.display()))?;
    let summary: RunSummary =
        serde_json::from_str(&doc.text).map_err(|e| format!("invalid summary.json: {e}"))?;
    if summary.schema != BENCH_SCHEMA {
        return Err(format!("unsupported summary schema {}", summary.schema));
    }
    Ok(summary)
}

pub fn load_baselines(install_dir: &Path) -> Result<BaselinesDoc, String> {
    let path = benchmarks_root(install_dir).join("baselines.json");
    let Some(doc) = read_regular_text(&path, 512 * 1024)? else {
        return Ok(BaselinesDoc {
            schema: BENCH_SCHEMA,
            baselines: BTreeMap::new(),
        });
    };
    let parsed: BaselinesDoc =
        serde_json::from_str(&doc.text).map_err(|e| format!("invalid baselines.json: {e}"))?;
    if parsed.schema != BENCH_SCHEMA {
        return Err(format!("unsupported baselines schema {}", parsed.schema));
    }
    Ok(parsed)
}

pub fn set_baseline(install_dir: &Path, name: &str, run_ref: &str) -> Result<PathBuf, String> {
    let clean = name.trim();
    if clean.is_empty()
        || clean.len() > 64
        || !clean
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err("baseline name must be 1..=64 ASCII letters, digits, '-', '_', or '.'".into());
    }
    let resolved = resolve_run_summary_path(install_dir, run_ref)?;
    let summary = load_summary(&resolved)?;
    let root = benchmarks_root(install_dir);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    check_directory_chain(&root)?;
    let mut doc = load_baselines(install_dir)?;
    doc.schema = BENCH_SCHEMA;
    doc.baselines.insert(clean.to_owned(), summary.run_id);
    let path = root.join("baselines.json");
    let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
    atomic_replace(&path, &bytes, "baselines.json")?;
    Ok(path)
}

pub fn remove_baseline(install_dir: &Path, name: &str) -> Result<bool, String> {
    let mut doc = load_baselines(install_dir)?;
    let removed = doc.baselines.remove(name.trim()).is_some();
    if removed {
        let root = benchmarks_root(install_dir);
        let path = root.join("baselines.json");
        let bytes = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
        atomic_replace(&path, &bytes, "baselines.json")?;
    }
    Ok(removed)
}

/// Resolve a path, run ID, or baseline name to its `summary.json` path.
pub fn resolve_run_summary_path(install_dir: &Path, reference: &str) -> Result<PathBuf, String> {
    let direct = PathBuf::from(reference);
    if direct.is_file() {
        return Ok(direct);
    }
    if direct.is_dir() && direct.join("summary.json").is_file() {
        return Ok(direct.join("summary.json"));
    }
    let by_id = benchmarks_root(install_dir)
        .join(reference)
        .join("summary.json");
    if by_id.is_file() {
        return Ok(by_id);
    }
    let baselines = load_baselines(install_dir)?;
    if let Some(run_id) = baselines.baselines.get(reference) {
        let p = benchmarks_root(install_dir)
            .join(run_id)
            .join("summary.json");
        if p.is_file() {
            return Ok(p);
        }
    }
    Err(format!("benchmark run or baseline `{reference}` not found"))
}

/// List all valid benchmark runs saved under `<install_dir>/benchmarks/`, newest first.
pub fn list_runs(install_dir: &Path) -> Result<Vec<RunIndexEntry>, String> {
    let root = benchmarks_root(install_dir);
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let baselines = load_baselines(install_dir).unwrap_or_default();
    let mut entries = Vec::new();
    let rd = fs::read_dir(&root).map_err(|e| format!("failed to read benchmarks dir: {e}"))?;
    for item in rd.flatten() {
        let dir = item.path();
        if !dir.is_dir() {
            continue;
        }
        let summary_path = dir.join("summary.json");
        if !summary_path.is_file() {
            continue;
        }
        let Ok(summary) = load_summary(&summary_path) else {
            continue;
        };
        let baseline_names = baselines
            .baselines
            .iter()
            .filter(|(_, rid)| *rid == &summary.run_id)
            .map(|(name, _)| name.clone())
            .collect();
        entries.push(RunIndexEntry {
            run_id: summary.run_id,
            path: dir,
            created_unix_s: summary.created_unix_s,
            mode: summary.mode,
            engine: summary.engine,
            completed: summary.completed,
            cancelled: summary.cancelled,
            candidate_count: summary.candidates.len(),
            baseline_names,
        });
    }
    entries.sort_by_key(|b| std::cmp::Reverse(b.created_unix_s));
    Ok(entries)
}

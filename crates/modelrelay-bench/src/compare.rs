//! Structured A/B diffing and configurable regression gating between two benchmark runs.
use crate::store::RunSummary;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MetricDelta {
    pub baseline: Option<f64>,
    pub candidate: Option<f64>,
    pub delta: Option<f64>,
    pub delta_pct: Option<f64>,
}

impl MetricDelta {
    fn compute(baseline: Option<f64>, candidate: Option<f64>) -> Self {
        let (delta, delta_pct) = match (baseline, candidate) {
            (Some(b), Some(c)) => {
                let d = round2(c - b);
                let pct = if b.abs() > 1e-9 {
                    Some(round2(((c - b) / b) * 100.0))
                } else {
                    None
                };
                (Some(d), pct)
            }
            _ => (None, None),
        };
        Self {
            baseline,
            candidate,
            delta,
            delta_pct,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CandidateDiff {
    pub label: String,
    pub load_s: MetricDelta,
    pub ttft_ms: MetricDelta,
    pub prefill_tps: MetricDelta,
    pub decode_tps: MetricDelta,
    pub output_per_wall_s: MetricDelta,
    pub peak_vram_mib: MetricDelta,
    pub free_vram_mib: MetricDelta,
    pub regressions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AgenticDiff {
    pub baseline_passed: bool,
    pub candidate_passed: bool,
    pub duration_s: MetricDelta,
    pub total_requests: MetricDelta,
    pub transitions: MetricDelta,
    pub reloads: MetricDelta,
    pub regressions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompareReport {
    pub baseline_run_id: String,
    pub candidate_run_id: String,
    pub regression_tolerance_pct: Option<f64>,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<CandidateDiff>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agentic: Option<AgenticDiff>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub regressions: Vec<String>,
}

/// Compare two `RunSummary` documents and optionally evaluate regression tolerance (`pct` > 0).
pub fn compare_runs(
    baseline: &RunSummary,
    candidate: &RunSummary,
    tolerance_pct: Option<f64>,
) -> CompareReport {
    let mut diffs = Vec::new();
    let mut all_regressions = Vec::new();

    for b in &baseline.candidates {
        let matched = candidate
            .candidates
            .iter()
            .find(|c| c.label == b.label)
            .or_else(|| {
                if baseline.candidates.len() == 1 && candidate.candidates.len() == 1 {
                    candidate.candidates.first()
                } else {
                    None
                }
            });
        let Some(c) = matched else {
            continue;
        };

        let load_s = MetricDelta::compute(
            b.load_ms.map(|m| round2(m as f64 / 1000.0)),
            c.load_ms.map(|m| round2(m as f64 / 1000.0)),
        );
        let ttft_ms = MetricDelta::compute(b.median_ttft_ms, c.median_ttft_ms);
        let prefill_tps = MetricDelta::compute(b.median_prefill_tps, c.median_prefill_tps);
        let decode_tps = MetricDelta::compute(b.median_decode_tps, c.median_decode_tps);
        let output_per_wall_s =
            MetricDelta::compute(b.median_output_per_wall_s, c.median_output_per_wall_s);
        let peak_vram_mib =
            MetricDelta::compute(b.hardware.peak_vram_mib, c.hardware.peak_vram_mib);
        let free_vram_mib =
            MetricDelta::compute(b.hardware.min_free_vram_mib, c.hardware.min_free_vram_mib);

        let mut regs = Vec::new();
        if let Some(tol) = tolerance_pct {
            if let Some(pct) = decode_tps.delta_pct
                && pct < -tol
            {
                regs.push(format!("{}: decode_tps regressed by {pct:+.1}%", c.label));
            }
            if let Some(pct) = prefill_tps.delta_pct
                && pct < -tol
            {
                regs.push(format!("{}: prefill_tps regressed by {pct:+.1}%", c.label));
            }
            if let Some(pct) = output_per_wall_s.delta_pct
                && pct < -tol
            {
                regs.push(format!(
                    "{}: output_per_wall_s regressed by {pct:+.1}%",
                    c.label
                ));
            }
            if let Some(pct) = load_s.delta_pct
                && pct > tol
            {
                regs.push(format!("{}: load_s regressed by {pct:+.1}%", c.label));
            }
        }
        all_regressions.extend(regs.clone());
        diffs.push(CandidateDiff {
            label: if b.label == c.label {
                b.label.clone()
            } else {
                format!("{} -> {}", b.label, c.label)
            },
            load_s,
            ttft_ms,
            prefill_tps,
            decode_tps,
            output_per_wall_s,
            peak_vram_mib,
            free_vram_mib,
            regressions: regs,
        });
    }

    let agentic = match (&baseline.agentic, &candidate.agentic) {
        (Some(ba), Some(ca)) => {
            let duration_s = MetricDelta::compute(Some(ba.duration_s), Some(ca.duration_s));
            let total_requests = MetricDelta::compute(
                ba.diagnostics_requests.map(|v| v as f64),
                ca.diagnostics_requests.map(|v| v as f64),
            );
            let transitions = MetricDelta::compute(
                ba.transitions.map(|v| v as f64),
                ca.transitions.map(|v| v as f64),
            );
            let reloads =
                MetricDelta::compute(ba.reloads.map(|v| v as f64), ca.reloads.map(|v| v as f64));
            let mut regs = Vec::new();
            if ba.passed && !ca.passed {
                regs.push("agentic suite regressed from PASS to FAIL".into());
            }
            if let (Some(tol), Some(pct)) = (tolerance_pct, duration_s.delta_pct)
                && pct > tol
            {
                regs.push(format!("agentic duration_s regressed by {pct:+.1}%"));
            }
            all_regressions.extend(regs.clone());
            Some(AgenticDiff {
                baseline_passed: ba.passed,
                candidate_passed: ca.passed,
                duration_s,
                total_requests,
                transitions,
                reloads,
                regressions: regs,
            })
        }
        _ => None,
    };

    let passed = all_regressions.is_empty();
    CompareReport {
        baseline_run_id: baseline.run_id.clone(),
        candidate_run_id: candidate.run_id.clone(),
        regression_tolerance_pct: tolerance_pct,
        passed,
        candidates: diffs,
        agentic,
        regressions: all_regressions,
    }
}

pub fn format_compare_table(report: &CompareReport) -> String {
    let mut out = format!(
        "Compare: {} (baseline) vs {} (candidate)\n",
        report.baseline_run_id, report.candidate_run_id
    );
    if !report.candidates.is_empty() {
        out.push_str(
            "Candidate                      | Load (s)       | Prefill (t/s)  | Decode (t/s)   | Wall (out/s)   | Peak VRAM (MiB)\n",
        );
        out.push_str(&"-".repeat(115));
        out.push('\n');
        for row in &report.candidates {
            let fmt = |d: &MetricDelta| -> String {
                match (d.candidate, d.delta_pct) {
                    (Some(c), Some(p)) => format!("{c:.1} ({p:+.1}%)"),
                    (Some(c), None) => format!("{c:.1}"),
                    _ => "-".into(),
                }
            };
            out.push_str(&format!(
                "{:<30} | {:<14} | {:<14} | {:<14} | {:<14} | {}\n",
                row.label,
                fmt(&row.load_s),
                fmt(&row.prefill_tps),
                fmt(&row.decode_tps),
                fmt(&row.output_per_wall_s),
                fmt(&row.peak_vram_mib),
            ));
        }
    }
    if let Some(ag) = &report.agentic {
        out.push_str(&format!(
            "Agentic: baseline={} candidate={} duration_s={:?} -> {:?}\n",
            if ag.baseline_passed { "PASS" } else { "FAIL" },
            if ag.candidate_passed { "PASS" } else { "FAIL" },
            ag.duration_s.baseline,
            ag.duration_s.candidate,
        ));
    }
    if !report.regressions.is_empty() {
        out.push_str("\nRegressions:\n");
        for r in &report.regressions {
            out.push_str(&format!("  - {r}\n"));
        }
    }
    out
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        monitor::HardwareAgg,
        spec::{BENCH_SCHEMA, BenchMode, EngineMode, WorkloadSuite},
        spill::{CandidateStatus, CandidateSummary},
    };
    use modelrelay_monitor::HostInfo;
    use serde_json::json;

    fn dummy_summary(id: &str, decode: f64, load_ms: u64) -> RunSummary {
        RunSummary {
            schema: BENCH_SCHEMA,
            run_id: id.into(),
            relay_version: "0.1.0".into(),
            created_unix_s: 1,
            mode: BenchMode::Sweep,
            engine: EngineMode::RawEngine,
            suite: WorkloadSuite::Quick,
            plan_sha256: "0".repeat(64),
            completed: true,
            cancelled: false,
            duration_s: 10.0,
            host: HostInfo::basic(),
            candidates: vec![CandidateSummary {
                id: "c001".into(),
                label: "dev-128k".into(),
                status: CandidateStatus::Pass,
                status_reasons: Vec::new(),
                base_profile: Some("developer".into()),
                backend_id: "mock".into(),
                runtime_id: Some("rt".into()),
                model: "m".into(),
                context: 131_072,
                max_parallel: 2,
                unified_kv_cache: true,
                settings: json!({}),
                trials_completed: 3,
                trials_failed: 0,
                load_ms: Some(load_ms),
                median_ttft_ms: Some(500.0),
                median_prefill_tps: Some(3000.0),
                median_decode_tps: Some(decode),
                median_output_per_wall_s: Some(decode * 0.8),
                median_switch_ms: None,
                hardware: HardwareAgg::default(),
                verified_modules: Vec::new(),
                rank_score: Some(1.0),
            }],
            agentic: None,
        }
    }

    #[test]
    fn compare_flags_regression_beyond_tolerance() {
        let base = dummy_summary("base", 100.0, 8000);
        let slower = dummy_summary("cand", 88.0, 8100);
        let rep = compare_runs(&base, &slower, Some(5.0));
        assert!(!rep.passed);
        assert!(!rep.regressions.is_empty());

        let faster = dummy_summary("fast", 110.0, 7500);
        let rep_ok = compare_runs(&base, &faster, Some(5.0));
        assert!(rep_ok.passed);
        assert!(rep_ok.regressions.is_empty());
    }
}

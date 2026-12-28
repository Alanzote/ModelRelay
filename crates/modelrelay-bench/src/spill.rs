//! Hardware-agnostic VRAM/WDDM spill guardrail classification and multi-objective candidate ranking.
use crate::{
    monitor::HardwareAgg,
    spec::{RankGoal, SpillPolicy},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidateStatus {
    Pass,
    SpillRisk,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CandidateSummary {
    pub id: String,
    pub label: String,
    pub status: CandidateStatus,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub status_reasons: Vec<String>,
    pub base_profile: Option<String>,
    pub backend_id: String,
    pub runtime_id: Option<String>,
    pub model: String,
    pub context: u32,
    pub max_parallel: u32,
    pub unified_kv_cache: bool,
    pub settings: serde_json::Value,
    pub trials_completed: usize,
    pub trials_failed: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_ttft_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_prefill_tps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_decode_tps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_output_per_wall_s: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_switch_ms: Option<f64>,
    pub hardware: HardwareAgg,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verified_modules: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank_score: Option<f64>,
}

/// Evaluate hardware-agnostic VRAM headroom and PCIe/throughput anomaly rules across all candidates.
pub fn classify_and_rank(
    candidates: &mut [CandidateSummary],
    policy: &SpillPolicy,
    goal: RankGoal,
) {
    let best_decode = candidates
        .iter()
        .filter(|c| c.trials_failed == 0 && c.trials_completed > 0)
        .filter_map(|c| c.median_decode_tps)
        .fold(0.0_f64, f64::max);

    for cand in candidates.iter_mut() {
        cand.status_reasons.clear();
        if cand.trials_completed == 0 || cand.trials_failed > 0 {
            cand.status = CandidateStatus::Failed;
            if cand.trials_completed == 0 {
                cand.status_reasons.push("no completed trials".into());
            } else {
                cand.status_reasons
                    .push(format!("{} trial(s) failed", cand.trials_failed));
            }
            continue;
        }

        let mut spill = false;
        if let (Some(total), Some(free)) = (
            cand.hardware.vram_total_mib,
            cand.hardware.min_free_vram_mib,
        ) {
            let min_required = policy
                .min_free_vram_mib
                .max(total * policy.min_free_vram_pct / 100.0);
            if free < min_required {
                spill = true;
                cand.status_reasons.push(format!(
                    "low free VRAM ({free:.0} MiB < {min_required:.0} MiB guardrail)"
                ));
            }
        }

        if let (Some(pcie_thresh), Some(med_rx)) =
            (policy.pcie_rx_warn_kb_s, cand.hardware.median_pcie_rx_kb_s)
            && med_rx >= pcie_thresh
        {
            let decode_cliff = policy
                .decode_cliff_ratio
                .zip(cand.median_decode_tps)
                .is_some_and(|(ratio, dec)| best_decode > 0.0 && dec < best_decode * ratio);
            if decode_cliff {
                spill = true;
                cand.status_reasons.push(format!(
                    "sustained PCIe RX ({med_rx} KB/s) with decode cliff"
                ));
            }
        }

        cand.status = if spill {
            CandidateStatus::SpillRisk
        } else {
            CandidateStatus::Pass
        };
    }

    // Compute normalized ranking scores across passing candidates.
    let max_wall = max_metric(candidates, |c| c.median_output_per_wall_s);
    let max_decode = max_metric(candidates, |c| c.median_decode_tps);
    let max_prefill = max_metric(candidates, |c| c.median_prefill_tps);
    let min_load = min_metric(candidates, |c| c.load_ms.map(|v| v as f64));

    for cand in candidates.iter_mut() {
        if cand.status != CandidateStatus::Pass {
            cand.rank_score = None;
            continue;
        }
        let wall_n = norm_higher(cand.median_output_per_wall_s, max_wall);
        let dec_n = norm_higher(cand.median_decode_tps, max_decode);
        let pre_n = norm_higher(cand.median_prefill_tps, max_prefill);
        let load_n = norm_lower(cand.load_ms.map(|v| v as f64), min_load);

        let score = match goal {
            RankGoal::Balanced => 0.40 * wall_n + 0.30 * dec_n + 0.20 * pre_n + 0.10 * load_n,
            RankGoal::WallThroughput => wall_n,
            RankGoal::Decode => dec_n,
            RankGoal::Prefill => pre_n,
            RankGoal::LoadTime => load_n,
        };
        cand.rank_score = Some((score * 1000.0).round() / 1000.0);
    }
}

fn max_metric(items: &[CandidateSummary], f: impl Fn(&CandidateSummary) -> Option<f64>) -> f64 {
    items
        .iter()
        .filter(|c| c.status == CandidateStatus::Pass)
        .filter_map(f)
        .fold(0.0_f64, f64::max)
}

fn min_metric(items: &[CandidateSummary], f: impl Fn(&CandidateSummary) -> Option<f64>) -> f64 {
    items
        .iter()
        .filter(|c| c.status == CandidateStatus::Pass)
        .filter_map(f)
        .filter(|v| *v > 0.0)
        .fold(f64::INFINITY, f64::min)
}

fn norm_higher(v: Option<f64>, max: f64) -> f64 {
    match v {
        Some(x) if max > 0.0 => (x / max).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

fn norm_lower(v: Option<f64>, min: f64) -> f64 {
    match v {
        Some(x) if x > 0.0 && min.is_finite() => (min / x).clamp(0.0, 1.0),
        _ => 0.0,
    }
}

/// Return the highest-ranked `Pass` candidate (if any).
pub fn recommended_candidate(candidates: &[CandidateSummary]) -> Option<&CandidateSummary> {
    candidates
        .iter()
        .filter(|c| c.status == CandidateStatus::Pass)
        .max_by(|a, b| {
            a.rank_score
                .unwrap_or(0.0)
                .total_cmp(&b.rank_score.unwrap_or(0.0))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_cand(id: &str, decode: f64, wall: f64, free_mib: f64) -> CandidateSummary {
        CandidateSummary {
            id: id.into(),
            label: id.into(),
            status: CandidateStatus::Pass,
            status_reasons: Vec::new(),
            base_profile: Some("developer".into()),
            backend_id: "mock".into(),
            runtime_id: None,
            model: "m".into(),
            context: 131_072,
            max_parallel: 2,
            unified_kv_cache: true,
            settings: json!({}),
            trials_completed: 3,
            trials_failed: 0,
            load_ms: Some(8000),
            median_ttft_ms: Some(500.0),
            median_prefill_tps: Some(3000.0),
            median_decode_tps: Some(decode),
            median_output_per_wall_s: Some(wall),
            median_switch_ms: None,
            hardware: HardwareAgg {
                samples: 10,
                vram_total_mib: Some(24_564.0),
                peak_vram_mib: Some(24_564.0 - free_mib),
                min_free_vram_mib: Some(free_mib),
                ..HardwareAgg::default()
            },
            verified_modules: Vec::new(),
            rank_score: None,
        }
    }

    #[test]
    fn flags_low_vram_as_spill_risk_and_excludes_from_recommendation() {
        let mut cands = vec![
            sample_cand("spill", 120.0, 100.0, 400.0),
            sample_cand("safe", 95.0, 82.0, 2200.0),
        ];
        classify_and_rank(&mut cands, &SpillPolicy::default(), RankGoal::Balanced);
        assert_eq!(cands[0].status, CandidateStatus::SpillRisk);
        assert!(cands[0].rank_score.is_none());
        assert_eq!(cands[1].status, CandidateStatus::Pass);
        assert_eq!(recommended_candidate(&cands).unwrap().id, "safe");
    }
}

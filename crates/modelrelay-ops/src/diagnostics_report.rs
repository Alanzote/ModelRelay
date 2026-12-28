//! Offline analyzer for exported or sealed ModelRelay diagnostics JSONL files.
use crate::OpsResult;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{BufRead, BufReader, Read},
    path::Path,
};

#[cfg(windows)]
use std::os::windows::fs::MetadataExt;

const MAX_REPORT_BYTES: u64 = 64 * 1024 * 1024;

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub schema: u64,
    pub relay: Option<String>,
    pub detailed: bool,
    pub sealed: bool,
    pub duration_ms: Option<f64>,
    pub requests: u64,
    pub completed: u64,
    pub canceled: u64,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub aborted_cancels: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub median_cancel_settle_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_cancel_settle_ms: Option<f64>,
    pub incomplete: u64,
    pub samples: u64,
    pub dropped: Option<u64>,
    pub capped: Option<bool>,
    pub active_at_stop: Option<u64>,
    pub lifecycle: LifecycleSummary,
    pub queue_reasons: BTreeMap<String, u64>,
    pub timing_ms: TimingSummary,
    pub profiles: Vec<ProfileSummary>,
    pub hardware: Option<HardwareSummary>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct LifecycleSummary {
    pub startup: u64,
    pub transition: u64,
    pub reload: u64,
    pub reuse: u64,
    pub other: u64,
    pub short_residency_switches: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct TimingSummary {
    pub total_queue_ms: f64,
    pub total_prepare_ms: f64,
    pub total_load_ms: f64,
    pub total_unload_ms: f64,
    pub total_ttft_ms: f64,
    pub total_generation_ms: f64,
    pub longest_gap_ms: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct ProfileSummary {
    pub profile: usize,
    pub context: u32,
    pub requests: u64,
    pub completed: u64,
    pub median_ttft_ms: Option<f64>,
    pub median_generation_ms: Option<f64>,
    pub median_prompt_tokens: Option<u64>,
    pub median_completion_tokens: Option<u64>,
    pub median_engine_prompt_tps: Option<f64>,
    pub median_engine_generation_tps: Option<f64>,
    pub median_estimated_generation_tps: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct HardwareSummary {
    pub samples: u64,
    pub gpu_util_mean_pct: Option<f64>,
    pub gpu_util_median_pct: Option<f64>,
    pub gpu_util_max_pct: Option<u32>,
    pub gpu_zero_samples: u64,
    pub vram_peak_mib: Option<f64>,
    pub vram_total_mib: Option<f64>,
    pub power_mean_w: Option<f64>,
    pub power_max_w: Option<f64>,
    pub temp_max_c: Option<u32>,
    pub pcie_rx_median_kb_s: Option<u32>,
    pub pcie_tx_median_kb_s: Option<u32>,
    pub cpu_mean_pct: Option<f64>,
}

#[derive(Default)]
struct ProfileAcc {
    context: u32,
    requests: u64,
    completed: u64,
    ttft_ms: Vec<f64>,
    gen_ms: Vec<f64>,
    prompt_tokens: Vec<u64>,
    completion_tokens: Vec<u64>,
    engine_prompt_tps: Vec<f64>,
    engine_gen_tps: Vec<f64>,
    est_gen_tps: Vec<f64>,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn median_f64(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(|a, b| a.total_cmp(b));
    let mid = values.len() / 2;
    let m = if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2.0
    };
    Some(round2(m))
}

fn median_u64(values: &mut [u64]) -> Option<u64> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) / 2
    })
}

fn median_u32(values: &mut [u32]) -> Option<u32> {
    if values.is_empty() {
        return None;
    }
    values.sort_unstable();
    let mid = values.len() / 2;
    Some(if values.len() % 2 == 1 {
        values[mid]
    } else {
        ((u64::from(values[mid - 1]) + u64::from(values[mid])) / 2) as u32
    })
}

fn mean_f64(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    Some(round2(values.iter().sum::<f64>() / values.len() as f64))
}

pub fn analyze_reader<R: Read>(reader: R) -> OpsResult<Report> {
    let mut lines = BufReader::new(reader).lines();
    let first = lines
        .next()
        .ok_or_else(|| "empty diagnostics file".to_owned())?
        .map_err(|e| e.to_string())?;
    let header: Value = serde_json::from_str(&first).map_err(|e| e.to_string())?;
    let schema = header["schema"]
        .as_u64()
        .ok_or_else(|| "missing schema header".to_owned())?;
    if schema != 1 {
        return Err(format!("unsupported diagnostics schema {schema}"));
    }
    let relay = header["relay"].as_str().map(ToOwned::to_owned);
    let detailed = header["detailed"].as_bool().unwrap_or(false);

    let mut requests = 0u64;
    let mut completed = 0u64;
    let mut canceled = 0u64;
    let mut aborted_cancels = 0u64;
    let mut cancel_settle_ms_samples: Vec<f64> = Vec::new();
    let mut incomplete = 0u64;
    let mut samples = 0u64;
    let mut sealed = false;
    let mut duration_ms = None;
    let mut dropped = None;
    let mut capped = None;
    let mut active_at_stop = None;
    let mut lifecycle = LifecycleSummary::default();
    let mut queue_reasons: BTreeMap<String, u64> = BTreeMap::new();
    let mut total_queue_us = 0u128;
    let mut total_prepare_us = 0u128;
    let mut total_load_us = 0u128;
    let mut total_unload_us = 0u128;
    let mut total_ttft_us = 0u128;
    let mut total_gen_us = 0u128;
    let mut longest_gap_us: Option<u128> = None;
    let mut max_end_us = 0u128;

    let mut current_residency_count: Option<u64> = None;
    let mut profiles: BTreeMap<usize, ProfileAcc> = BTreeMap::new();

    let mut gpu_pcts: Vec<f64> = Vec::new();
    let mut gpu_max: Option<u32> = None;
    let mut gpu_zeros = 0u64;
    let mut vram_peak_bytes: Option<u64> = None;
    let mut vram_total_bytes: Option<u64> = None;
    let mut power_w: Vec<f64> = Vec::new();
    let mut temp_max: Option<u32> = None;
    let mut pcie_rx: Vec<u32> = Vec::new();
    let mut pcie_tx: Vec<u32> = Vec::new();
    let mut cpu_pcts: Vec<f64> = Vec::new();

    for line in lines {
        let line = line.map_err(|e| e.to_string())?;
        if line.trim().is_empty() {
            continue;
        }
        let v: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if let Some(summary) = v.get("summary").and_then(Value::as_object) {
            sealed = true;
            duration_ms = summary
                .get("duration_us")
                .and_then(Value::as_u64)
                .map(|us| round2(us as f64 / 1000.0));
            dropped = summary.get("dropped").and_then(Value::as_u64);
            capped = summary.get("capped").and_then(Value::as_bool);
            active_at_stop = summary.get("active_at_stop").and_then(Value::as_u64);
            continue;
        }
        if let Some(sample) = v.get("sample").and_then(Value::as_object) {
            samples += 1;
            if let Some(gpu) = sample
                .get("gpu_pct")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
            {
                gpu_pcts.push(f64::from(gpu));
                gpu_max = Some(gpu_max.map_or(gpu, |m| m.max(gpu)));
                if gpu == 0 {
                    gpu_zeros += 1;
                }
            }
            if let Some(used) = sample.get("gpu_memory_used_bytes").and_then(Value::as_u64) {
                vram_peak_bytes = Some(vram_peak_bytes.map_or(used, |m| m.max(used)));
            }
            if let Some(total) = sample.get("gpu_memory_total_bytes").and_then(Value::as_u64) {
                vram_total_bytes = Some(vram_total_bytes.map_or(total, |m| m.max(total)));
            }
            if let Some(mw) = sample.get("power_mw").and_then(Value::as_u64) {
                power_w.push(mw as f64 / 1000.0);
            }
            if let Some(c) = sample
                .get("temperature_c")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
            {
                temp_max = Some(temp_max.map_or(c, |m| m.max(c)));
            }
            if let Some(rx) = sample
                .get("pcie_rx_kb_s")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
            {
                pcie_rx.push(rx);
            }
            if let Some(tx) = sample
                .get("pcie_tx_kb_s")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
            {
                pcie_tx.push(tx);
            }
            if let Some(cpu) = sample.get("system_cpu_pct").and_then(Value::as_f64) {
                cpu_pcts.push(cpu);
            }
            continue;
        }
        if v.get("profile").is_none() || v.get("outcome").is_none() {
            continue;
        }
        requests += 1;
        let outcome = v["outcome"].as_str().unwrap_or("incomplete");
        match outcome {
            "completed" => completed += 1,
            "canceled" => {
                canceled += 1;
                if let Some(us) = v.get("cancel_settle_us").and_then(Value::as_u64) {
                    aborted_cancels += 1;
                    cancel_settle_ms_samples.push(us as f64 / 1000.0);
                }
            }
            _ => incomplete += 1,
        }
        let lc = v["lifecycle"].as_str().unwrap_or("other");
        match lc {
            "startup" => {
                lifecycle.startup += 1;
                current_residency_count = Some(1);
            }
            "transition" => {
                lifecycle.transition += 1;
                if let Some(prev) = current_residency_count
                    && prev <= 2
                {
                    lifecycle.short_residency_switches += 1;
                }
                current_residency_count = Some(1);
            }
            "reload" => {
                lifecycle.reload += 1;
                current_residency_count = Some(1);
            }
            "reuse" => {
                lifecycle.reuse += 1;
                current_residency_count = Some(current_residency_count.unwrap_or(0) + 1);
            }
            _ => lifecycle.other += 1,
        }
        if let Some(reason) = v["queue_reason"].as_str()
            && reason != "none"
        {
            *queue_reasons.entry(reason.to_owned()).or_default() += 1;
        }
        let u128_field = |key: &str| v[key].as_u64().map(u128::from);
        total_queue_us += u128_field("queue_us").unwrap_or_default();
        total_prepare_us += u128_field("prepare_us").unwrap_or_default();
        total_load_us += u128_field("load_us").unwrap_or_default();
        total_unload_us += u128_field("unload_us").unwrap_or_default();
        if let Some(gap) = u128_field("max_gap_us") {
            longest_gap_us = Some(longest_gap_us.map_or(gap, |m| m.max(gap)));
        }
        if let Some(end) = u128_field("end_us") {
            max_end_us = max_end_us.max(end);
        }

        let profile_idx = v["profile"].as_u64().unwrap_or(0) as usize;
        let context = v["context"].as_u64().unwrap_or(0) as u32;
        let acc = profiles.entry(profile_idx).or_default();
        acc.context = context;
        acc.requests += 1;
        if outcome == "completed" {
            acc.completed += 1;
        }
        let first_out = [
            u128_field("first_text_us"),
            u128_field("first_reasoning_us"),
        ]
        .into_iter()
        .flatten()
        .min();
        if let (Some(sent), Some(first)) = (u128_field("sent_us"), first_out)
            && first >= sent
        {
            let ttft = first - sent;
            total_ttft_us += ttft;
            acc.ttft_ms.push(ttft as f64 / 1000.0);
        }
        if let (Some(first), Some(last)) = (first_out, u128_field("last_frame_us"))
            && last >= first
        {
            let gen_span = last - first;
            total_gen_us += gen_span;
            acc.gen_ms.push(gen_span as f64 / 1000.0);
        }
        if let Some(p) = v["prompt_tokens"].as_u64() {
            acc.prompt_tokens.push(p);
        }
        if let Some(c) = v["completion_tokens"].as_u64() {
            acc.completion_tokens.push(c);
        }
        if let Some(r) = v["engine_prompt_tps"].as_f64() {
            acc.engine_prompt_tps.push(r);
        }
        if let Some(r) = v["engine_generation_tps"].as_f64() {
            acc.engine_gen_tps.push(r);
        }
        if let Some(r) = v["estimated_generation_tps"].as_f64() {
            acc.est_gen_tps.push(r);
        }
    }

    if duration_ms.is_none() && max_end_us > 0 {
        duration_ms = Some(round2(max_end_us as f64 / 1000.0));
    }

    let profile_rows = profiles
        .into_iter()
        .map(|(profile, mut acc)| ProfileSummary {
            profile,
            context: acc.context,
            requests: acc.requests,
            completed: acc.completed,
            median_ttft_ms: median_f64(&mut acc.ttft_ms),
            median_generation_ms: median_f64(&mut acc.gen_ms),
            median_prompt_tokens: median_u64(&mut acc.prompt_tokens),
            median_completion_tokens: median_u64(&mut acc.completion_tokens),
            median_engine_prompt_tps: median_f64(&mut acc.engine_prompt_tps),
            median_engine_generation_tps: median_f64(&mut acc.engine_gen_tps),
            median_estimated_generation_tps: median_f64(&mut acc.est_gen_tps),
        })
        .collect();

    let hardware = if samples > 0 {
        let power_max = power_w.iter().copied().reduce(f64::max).map(round2);
        Some(HardwareSummary {
            samples,
            gpu_util_mean_pct: mean_f64(&gpu_pcts),
            gpu_util_median_pct: median_f64(&mut gpu_pcts),
            gpu_util_max_pct: gpu_max,
            gpu_zero_samples: gpu_zeros,
            vram_peak_mib: vram_peak_bytes.map(|b| round2(b as f64 / (1024.0 * 1024.0))),
            vram_total_mib: vram_total_bytes.map(|b| round2(b as f64 / (1024.0 * 1024.0))),
            power_mean_w: mean_f64(&power_w),
            power_max_w: power_max,
            temp_max_c: temp_max,
            pcie_rx_median_kb_s: median_u32(&mut pcie_rx),
            pcie_tx_median_kb_s: median_u32(&mut pcie_tx),
            cpu_mean_pct: mean_f64(&cpu_pcts),
        })
    } else {
        None
    };

    let median_cancel_settle_ms = median_f64(&mut cancel_settle_ms_samples);
    let max_cancel_settle_ms = cancel_settle_ms_samples
        .iter()
        .copied()
        .reduce(f64::max)
        .map(round2);

    Ok(Report {
        schema,
        relay,
        detailed,
        sealed,
        duration_ms,
        requests,
        completed,
        canceled,
        aborted_cancels,
        median_cancel_settle_ms,
        max_cancel_settle_ms,
        incomplete,
        samples,
        dropped,
        capped,
        active_at_stop,
        lifecycle,
        queue_reasons,
        timing_ms: TimingSummary {
            total_queue_ms: round2(total_queue_us as f64 / 1000.0),
            total_prepare_ms: round2(total_prepare_us as f64 / 1000.0),
            total_load_ms: round2(total_load_us as f64 / 1000.0),
            total_unload_ms: round2(total_unload_us as f64 / 1000.0),
            total_ttft_ms: round2(total_ttft_us as f64 / 1000.0),
            total_generation_ms: round2(total_gen_us as f64 / 1000.0),
            longest_gap_ms: longest_gap_us.map(|us| round2(us as f64 / 1000.0)),
        },
        profiles: profile_rows,
        hardware,
    })
}

pub fn analyze_file(path: &Path) -> OpsResult<Report> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let is_reparse = meta.file_attributes() & 0x400 != 0;
    #[cfg(not(windows))]
    let is_reparse = false;
    if !meta.is_file() || meta.file_type().is_symlink() || is_reparse {
        return Err("expected a regular local diagnostics file".to_owned());
    }
    if meta.len() > MAX_REPORT_BYTES {
        return Err("diagnostics file exceeds 64 MiB safety limit".to_owned());
    }
    analyze_reader(File::open(path).map_err(|e| e.to_string())?)
}

pub fn format_report_text(report: &Report) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Diagnostics report | schema {} | relay {} | level {} | sealed {}",
        report.schema,
        report.relay.as_deref().unwrap_or("unknown"),
        if report.detailed {
            "detailed"
        } else {
            "standard"
        },
        report.sealed
    );
    let _ = writeln!(
        out,
        "Requests: {} total ({} completed, {} canceled, {} incomplete) | duration: {} | dropped: {}",
        report.requests,
        report.completed,
        report.canceled,
        report.incomplete,
        report
            .duration_ms
            .map_or_else(|| "n/a".into(), |ms| format!("{:.2} s", ms / 1000.0)),
        report
            .dropped
            .map_or_else(|| "unknown".into(), |n| n.to_string()),
    );
    if report.aborted_cancels > 0 {
        let _ = writeln!(
            out,
            "Aborted cancels: {} | settle median {} ms | max {} ms",
            report.aborted_cancels,
            report
                .median_cancel_settle_ms
                .map_or_else(|| "n/a".into(), |ms| format!("{ms:.1}")),
            report
                .max_cancel_settle_ms
                .map_or_else(|| "n/a".into(), |ms| format!("{ms:.1}")),
        );
    }
    let _ = writeln!(
        out,
        "Lifecycle: startup {} | transition {} | reload {} | reuse {} | short switches {}",
        report.lifecycle.startup,
        report.lifecycle.transition,
        report.lifecycle.reload,
        report.lifecycle.reuse,
        report.lifecycle.short_residency_switches,
    );
    if !report.queue_reasons.is_empty() {
        let reasons = report
            .queue_reasons
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(", ");
        let _ = writeln!(out, "Queue reasons: {reasons}");
    }
    let _ = writeln!(
        out,
        "Timing totals (s): queue {:.2} | prepare {:.2} (load {:.2}, unload {:.2}) | ttft {:.2} | gen {:.2} | max gap {}",
        report.timing_ms.total_queue_ms / 1000.0,
        report.timing_ms.total_prepare_ms / 1000.0,
        report.timing_ms.total_load_ms / 1000.0,
        report.timing_ms.total_unload_ms / 1000.0,
        report.timing_ms.total_ttft_ms / 1000.0,
        report.timing_ms.total_generation_ms / 1000.0,
        report
            .timing_ms
            .longest_gap_ms
            .map_or_else(|| "n/a".into(), |ms| format!("{:.2} ms", ms)),
    );
    for p in &report.profiles {
        let _ = writeln!(
            out,
            "  Profile {} (ctx {}): {} reqs ({} ok) | med TTFT {} | med gen {} | med prompt/out {}/{} | est gen t/s {}",
            p.profile,
            p.context,
            p.requests,
            p.completed,
            p.median_ttft_ms
                .map_or_else(|| "n/a".into(), |v| format!("{v:.1} ms")),
            p.median_generation_ms
                .map_or_else(|| "n/a".into(), |v| format!("{v:.1} ms")),
            p.median_prompt_tokens
                .map_or_else(|| "n/a".into(), |v| v.to_string()),
            p.median_completion_tokens
                .map_or_else(|| "n/a".into(), |v| v.to_string()),
            p.median_estimated_generation_tps
                .map_or_else(|| "n/a".into(), |v| format!("{v:.1}")),
        );
    }
    if let Some(hw) = &report.hardware {
        let _ = writeln!(
            out,
            "Hardware ({} samples): GPU mean/med/max {}/{}/{}% ({} zero) | VRAM peak {} / {} MiB | power mean/max {}/{} W | temp max {} C | PCIe RX med {} kB/s | CPU mean {}%",
            hw.samples,
            hw.gpu_util_mean_pct
                .map_or_else(|| "n/a".into(), |v| format!("{v:.1}")),
            hw.gpu_util_median_pct
                .map_or_else(|| "n/a".into(), |v| format!("{v:.1}")),
            hw.gpu_util_max_pct
                .map_or_else(|| "n/a".into(), |v| v.to_string()),
            hw.gpu_zero_samples,
            hw.vram_peak_mib
                .map_or_else(|| "n/a".into(), |v| format!("{v:.0}")),
            hw.vram_total_mib
                .map_or_else(|| "n/a".into(), |v| format!("{v:.0}")),
            hw.power_mean_w
                .map_or_else(|| "n/a".into(), |v| format!("{v:.1}")),
            hw.power_max_w
                .map_or_else(|| "n/a".into(), |v| format!("{v:.1}")),
            hw.temp_max_c
                .map_or_else(|| "n/a".into(), |v| v.to_string()),
            hw.pcie_rx_median_kb_s
                .map_or_else(|| "n/a".into(), |v| v.to_string()),
            hw.cpu_mean_pct
                .map_or_else(|| "n/a".into(), |v| format!("{v:.1}")),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_requests_short_switches_and_hardware_samples() {
        let jsonl = concat!(
            r#"{"schema":1,"relay":"0.1.0","start_unix_us":1000,"detailed":true,"logical_cpus":16}"#,
            "\n",
            r#"{"mode":"operator","profile":0,"context":524288,"cap":32768,"bytes":1000,"messages":4,"stream":true,"start_us":100,"queue_us":500,"prepare_us":2000,"load_us":1500,"unload_us":0,"active_slots":1,"peak_active":1,"reserved_kv_tokens":2000,"queue_reason":"none","lifecycle":"startup","sent_us":2600,"http":200,"first_frame_us":12600,"first_text_us":12600,"first_reasoning_us":null,"last_frame_us":32600,"frames":10,"max_gap_us":4000,"max_gap_start_us":20000,"end_us":33000,"outcome":"completed","prompt_tokens":1000,"cached_tokens":0,"completion_tokens":21,"engine_prompt_tps":1500.0,"engine_generation_tps":50.0,"estimated_uncached_tps":100000.0,"estimated_generation_tps":1000.0}"#,
            "\n",
            r#"{"at_us":15000,"sample":{"system_cpu_pct":25.0,"gpu_pct":80,"gpu_memory_used_bytes":21474836480,"gpu_memory_total_bytes":25769803776,"pcie_rx_kb_s":20000,"pcie_tx_kb_s":500,"power_mw":250000,"temperature_c":60}}"#,
            "\n",
            r#"{"at_us":25000,"sample":{"system_cpu_pct":15.0,"gpu_pct":0,"gpu_memory_used_bytes":22548578304,"gpu_memory_total_bytes":25769803776,"pcie_rx_kb_s":10000,"pcie_tx_kb_s":100,"power_mw":150000,"temperature_c":55}}"#,
            "\n",
            r#"{"mode":"operator","profile":1,"context":131072,"cap":32768,"bytes":500,"messages":2,"stream":true,"start_us":40000,"queue_us":1000,"prepare_us":3000,"load_us":2000,"unload_us":500,"active_slots":1,"peak_active":1,"reserved_kv_tokens":1000,"queue_reason":"profile_switch","lifecycle":"transition","sent_us":44000,"http":200,"first_frame_us":46000,"first_text_us":46000,"first_reasoning_us":null,"last_frame_us":56000,"frames":5,"max_gap_us":2000,"max_gap_start_us":50000,"end_us":57000,"outcome":"completed","prompt_tokens":500,"cached_tokens":0,"completion_tokens":11,"engine_prompt_tps":null,"engine_generation_tps":null,"estimated_uncached_tps":250000.0,"estimated_generation_tps":1000.0}"#,
            "\n",
            r#"{"summary":{"total_queue_us":1500,"total_prepare_us":5000,"longest_gap_us":4000,"requests":2,"incomplete":0,"samples":2,"startup":1,"transition":1,"reload":0,"reuse":0,"dropped":0,"capped":false,"active_at_stop":0,"duration_us":60000}}"#,
            "\n"
        );
        let report = analyze_reader(jsonl.as_bytes()).unwrap();
        assert!(report.sealed);
        assert_eq!(report.requests, 2);
        assert_eq!(report.completed, 2);
        assert_eq!(report.lifecycle.startup, 1);
        assert_eq!(report.lifecycle.transition, 1);
        assert_eq!(report.lifecycle.short_residency_switches, 1);
        assert_eq!(report.queue_reasons.get("profile_switch"), Some(&1));
        assert_eq!(report.timing_ms.longest_gap_ms, Some(4.0));
        assert_eq!(report.profiles.len(), 2);
        assert_eq!(report.profiles[0].median_ttft_ms, Some(10.0));
        assert_eq!(report.profiles[1].median_ttft_ms, Some(2.0));
        let hw = report.hardware.unwrap();
        assert_eq!(hw.samples, 2);
        assert_eq!(hw.gpu_zero_samples, 1);
        assert_eq!(hw.gpu_util_max_pct, Some(80));
        assert_eq!(hw.vram_peak_mib, Some(21504.0));
        assert_eq!(hw.power_max_w, Some(250.0));
        assert_eq!(hw.temp_max_c, Some(60));
    }

    #[test]
    fn analyzes_aborted_cancel_settle_timings() {
        let input = concat!(
            r#"{"schema":1,"relay":"0.1.0","start_unix_us":1,"detailed":false,"logical_cpus":8}"#,
            "\n",
            r#"{"mode":"operator","profile":1,"context":196608,"cap":24576,"bytes":4096,"stream":true,"start_us":100,"queue_us":10,"prepare_us":20,"load_us":0,"unload_us":0,"active_slots":1,"peak_active":1,"reserved_kv_tokens":5000,"queue_reason":"none","lifecycle":"reuse","sent_us":150,"http":200,"frames":4,"end_us":5000,"outcome":"canceled","cancel_mode":"abort_streaming","cancel_settle_us":180000}"#,
            "\n",
            r#"{"mode":"operator","profile":1,"context":196608,"cap":24576,"bytes":4096,"stream":true,"start_us":6000,"queue_us":10,"prepare_us":20,"load_us":0,"unload_us":0,"active_slots":1,"peak_active":1,"reserved_kv_tokens":5000,"queue_reason":"none","lifecycle":"reuse","sent_us":6050,"frames":0,"end_us":9000,"outcome":"canceled","cancel_mode":"abort_prefill","cancel_settle_us":420000}"#,
            "\n",
            r#"{"summary":{"total_queue_us":20,"total_prepare_us":40,"requests":2,"incomplete":2,"samples":0,"startup":0,"transition":0,"reload":0,"reuse":2,"dropped":0,"capped":false,"active_at_stop":0,"duration_us":10000}}"#,
            "\n"
        );
        let rep = analyze_reader(input.as_bytes()).unwrap();
        assert_eq!(rep.canceled, 2);
        assert_eq!(rep.aborted_cancels, 2);
        assert_eq!(rep.median_cancel_settle_ms, Some(300.0));
        assert_eq!(rep.max_cancel_settle_ms, Some(420.0));
        let text = format_report_text(&rep);
        assert!(text.contains("Aborted cancels: 2 | settle median 300.0 ms | max 420.0 ms"));
    }
}

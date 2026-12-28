//! Background numeric hardware sampler for benchmark trials.
//! Wraps `modelrelay-monitor` (native NVML + CPU/RAM on Windows, degrading cleanly when absent).
use modelrelay_monitor::{HostInfo, Monitor, Sample};
use serde::{Deserialize, Serialize};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const MIB: f64 = 1024.0 * 1024.0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct HardwareAgg {
    pub samples: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vram_total_mib: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_vram_mib: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_free_vram_mib: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_gpu_util_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peak_pcie_rx_kb_s: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub median_pcie_rx_kb_s: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_power_w: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_temp_c: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mean_cpu_pct: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TimedSample {
    pub elapsed_ms: u64,
    pub sample: Sample,
}

pub fn open_platform_monitor(gpu_index: u32) -> Box<dyn Monitor> {
    #[cfg(windows)]
    {
        Box::new(modelrelay_monitor_windows::open_gpu(gpu_index))
    }
    #[cfg(not(windows))]
    {
        let _ = gpu_index;
        struct NullMonitor;
        impl Monitor for NullMonitor {
            fn sample(&mut self) -> Sample {
                Sample::default()
            }
        }
        Box::new(NullMonitor)
    }
}

pub fn probe_host_info(gpu_index: u32) -> HostInfo {
    let mon = open_platform_monitor(gpu_index);
    mon.host_info()
}

pub struct SamplerHandle {
    stop: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<TimedSample>>>,
    latest: Arc<Mutex<Sample>>,
    thread: Option<JoinHandle<()>>,
    host: HostInfo,
}

impl SamplerHandle {
    pub fn start(gpu_index: u32, interval: Duration) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let samples = Arc::new(Mutex::new(Vec::new()));
        let latest = Arc::new(Mutex::new(Sample::default()));
        let stop_bg = stop.clone();
        let samples_bg = samples.clone();
        let latest_bg = latest.clone();
        let started = Instant::now();
        let (info_tx, info_rx) = std::sync::mpsc::channel::<HostInfo>();

        let thread = thread::Builder::new()
            .name("modelrelay-bench-monitor".into())
            .spawn(move || {
                // Construct monitor on the worker thread per `modelrelay-monitor` contract.
                let mut monitor = open_platform_monitor(gpu_index);
                let _ = info_tx.send(monitor.host_info());
                let first = monitor.sample();
                *latest_bg.lock().unwrap() = first;
                while !stop_bg.load(Ordering::Relaxed) {
                    let s = monitor.sample();
                    *latest_bg.lock().unwrap() = s;
                    samples_bg.lock().unwrap().push(TimedSample {
                        elapsed_ms: started.elapsed().as_millis() as u64,
                        sample: s,
                    });
                    let sleep_step = Duration::from_millis(50);
                    let mut slept = Duration::ZERO;
                    while slept < interval && !stop_bg.load(Ordering::Relaxed) {
                        let chunk = sleep_step.min(interval - slept);
                        thread::sleep(chunk);
                        slept += chunk;
                    }
                }
            })
            .ok();

        let host = info_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or_else(|_| HostInfo::basic());

        Self {
            stop,
            samples,
            latest,
            thread,
            host,
        }
    }

    pub fn host_info(&self) -> &HostInfo {
        &self.host
    }

    pub fn cursor(&self) -> usize {
        self.samples.lock().unwrap().len()
    }

    pub fn latest(&self) -> Sample {
        *self.latest.lock().unwrap()
    }

    pub fn aggregate_since(&self, start_idx: usize) -> HardwareAgg {
        let guard = self.samples.lock().unwrap();
        let slice = guard.get(start_idx..).unwrap_or(&[]);
        aggregate_samples(slice, self.host.gpu_vram_total_bytes)
    }
}

impl Drop for SamplerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn aggregate_samples(slice: &[TimedSample], fallback_vram_total: Option<u64>) -> HardwareAgg {
    let mut total_bytes = fallback_vram_total;
    let mut peak_used_bytes: Option<u64> = None;
    let mut gpu_utils = Vec::new();
    let mut pcie_rx = Vec::new();
    let mut power_mw = Vec::new();
    let mut max_temp: Option<u32> = None;
    let mut cpus = Vec::new();

    for ts in slice {
        let s = ts.sample;
        if let Some(t) = s.gpu_memory_total_bytes
            && t > 0
        {
            total_bytes = Some(t);
        }
        if let Some(used) = s.gpu_memory_used_bytes {
            peak_used_bytes = Some(peak_used_bytes.map_or(used, |p| p.max(used)));
        }
        if let Some(u) = s.gpu_pct {
            gpu_utils.push(f64::from(u));
        }
        if let Some(rx) = s.pcie_rx_kb_s {
            pcie_rx.push(rx);
        }
        if let Some(pw) = s.power_mw {
            power_mw.push(f64::from(pw) / 1000.0);
        }
        if let Some(t) = s.temperature_c {
            max_temp = Some(max_temp.map_or(t, |m| m.max(t)));
        }
        if let Some(c) = s.system_cpu_pct {
            cpus.push(c);
        }
    }

    let vram_total_mib = total_bytes.map(|b| round2(b as f64 / MIB));
    let peak_vram_mib = peak_used_bytes.map(|b| round2(b as f64 / MIB));
    let min_free_vram_mib = match (total_bytes, peak_used_bytes) {
        (Some(tot), Some(used)) => Some(round2(tot.saturating_sub(used) as f64 / MIB)),
        _ => None,
    };

    pcie_rx.sort_unstable();
    let peak_pcie_rx_kb_s = pcie_rx.last().copied();
    let median_pcie_rx_kb_s = if pcie_rx.is_empty() {
        None
    } else {
        Some(pcie_rx[pcie_rx.len() / 2])
    };

    let mean = |vals: &[f64]| -> Option<f64> {
        (!vals.is_empty()).then(|| round2(vals.iter().sum::<f64>() / vals.len() as f64))
    };

    HardwareAgg {
        samples: slice.len(),
        vram_total_mib,
        peak_vram_mib,
        min_free_vram_mib,
        mean_gpu_util_pct: mean(&gpu_utils),
        peak_pcie_rx_kb_s,
        median_pcie_rx_kb_s,
        mean_power_w: mean(&power_mw),
        max_temp_c: max_temp,
        mean_cpu_pct: mean(&cpus),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregates_vram_headroom_and_pcie() {
        let gib = 1024 * 1024 * 1024;
        let samples = vec![
            TimedSample {
                elapsed_ms: 0,
                sample: Sample {
                    gpu_memory_total_bytes: Some(24 * gib),
                    gpu_memory_used_bytes: Some(20 * gib),
                    gpu_pct: Some(80),
                    pcie_rx_kb_s: Some(100_000),
                    power_mw: Some(300_000),
                    temperature_c: Some(62),
                    system_cpu_pct: Some(25.0),
                    ..Sample::default()
                },
            },
            TimedSample {
                elapsed_ms: 500,
                sample: Sample {
                    gpu_memory_total_bytes: Some(24 * gib),
                    gpu_memory_used_bytes: Some(22 * gib),
                    gpu_pct: Some(100),
                    pcie_rx_kb_s: Some(300_000),
                    power_mw: Some(340_000),
                    temperature_c: Some(68),
                    system_cpu_pct: Some(35.0),
                    ..Sample::default()
                },
            },
        ];
        let agg = aggregate_samples(&samples, None);
        assert_eq!(agg.samples, 2);
        assert_eq!(agg.vram_total_mib, Some(24576.0));
        assert_eq!(agg.peak_vram_mib, Some(22528.0));
        assert_eq!(agg.min_free_vram_mib, Some(2048.0));
        assert_eq!(agg.mean_gpu_util_pct, Some(90.0));
        assert_eq!(agg.peak_pcie_rx_kb_s, Some(300_000));
        assert_eq!(agg.mean_power_w, Some(320.0));
        assert_eq!(agg.max_temp_c, Some(68));
        assert_eq!(agg.mean_cpu_pct, Some(30.0));
    }
}

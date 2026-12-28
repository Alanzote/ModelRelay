//! Synchronous, numeric-only hardware plugin contract. Construct and call on a worker.

/// Optional static host and GPU metadata reported by a monitor implementation.
/// Missing sensors serialize as omitted/null independently so non-NVIDIA or headless hosts work cleanly.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct HostInfo {
    pub os: String,
    pub arch: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_logical_cores: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ram_total_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_index: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_driver: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gpu_vram_total_bytes: Option<u64>,
}

impl HostInfo {
    pub fn basic() -> Self {
        Self {
            os: std::env::consts::OS.to_owned(),
            arch: std::env::consts::ARCH.to_owned(),
            cpu_logical_cores: std::thread::available_parallelism()
                .ok()
                .and_then(|n| u32::try_from(n.get()).ok()),
            ..Self::default()
        }
    }
}

pub trait Monitor {
    fn sample(&mut self) -> Sample;

    fn host_info(&self) -> HostInfo {
        HostInfo::basic()
    }
}

/// Missing measurements serialize as null, independently of other sensors.
#[derive(Default, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Sample {
    pub system_cpu_pct: Option<f64>,
    pub ram_total_bytes: Option<u64>,
    pub ram_available_bytes: Option<u64>,
    pub gpu_index: Option<u32>,
    pub gpu_pct: Option<u32>,
    pub gpu_memory_busy_pct: Option<u32>,
    pub gpu_memory_used_bytes: Option<u64>,
    pub gpu_memory_total_bytes: Option<u64>,
    pub pcie_rx_kb_s: Option<u32>,
    pub pcie_tx_kb_s: Option<u32>,
    pub power_mw: Option<u32>,
    pub temperature_c: Option<u32>,
    pub sm_clock_mhz: Option<u32>,
    pub memory_clock_mhz: Option<u32>,
}
impl Sample {
    pub fn available(&self) -> bool {
        Self {
            gpu_index: None,
            ..*self
        } != Self::default()
    }
}

//! Synchronous, numeric-only hardware plugin contract. Construct and call on a worker.

pub trait Monitor {
    fn sample(&mut self) -> Sample;
}

/// Missing measurements serialize as null, independently of other sensors.
#[derive(Default, Clone, Copy, Debug, PartialEq, serde::Serialize)]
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

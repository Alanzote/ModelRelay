//! Hardware-agnostic, vendor-neutral benchmark engine for ModelRelay (`crates/modelrelay-bench`).
//!
//! Shared by both `modelrelay benchmark` CLI (zero GUI deps) and `modelrelay-ui`'s
//! non-blocking Benchmarks tab. Supports:
//! - Backend-plugin lifecycle benchmarks (`verify`, `sweep`, `switch`)
//! - Optional capability-gated raw-engine sweeps (`prefill`, `sweep --engine raw`)
//! - Declarative agentic task-suite runs (`agentic`: Guided T3 Code + Unattended OpenCode CLI)
//! - Hardware-agnostic VRAM/WDDM spill guardrails, A/B `compare`, and transactional `promote`
pub mod agentic;
pub mod calibrate;
pub mod client;
pub use calibrate::{Calibration, CalibrationOptions, calibrate_profile};
pub mod compare;
pub mod matrix;
pub mod monitor;
pub mod preflight;
pub mod promote;
pub mod spec;
pub mod spill;
pub mod store;
pub mod workloads;

pub use client::CancelToken;
pub use compare::{CompareReport, compare_runs, format_compare_table};
pub use preflight::{PreflightCheck, PreflightReport, check_preflight};
pub use promote::{
    PromoteAdvisory, PromoteOptions, PromotePlan, apply_promote_plan, build_promote_plan,
};
pub use spec::{
    BENCH_SCHEMA, BenchMode, BenchPlan, BenchSpec, EngineMode, PlannedCandidate, RankGoal,
    SpillPolicy, SweepAxis, WorkloadSuite, build_plan, parse_axis_arg,
};
pub use spill::{CandidateStatus, CandidateSummary, classify_and_rank, recommended_candidate};
pub use store::{
    BaselinesDoc, RunIndexEntry, RunSummary, TrialRecord, list_runs, load_baselines, load_summary,
    remove_baseline, resolve_run_summary_path, set_baseline,
};
pub use workloads::{
    BackendDiscovery, EnvironmentDiscovery, RunProgress, discover_environment, execute_plan,
};

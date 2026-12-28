//! Fail-closed GPU exclusivity and preflight checks.
//! Never stops or kills external processes. Uses native Win32 Toolhelp32 process enumeration
//! on Windows (zero PowerShell subprocesses).
use crate::spec::{BenchMode, EngineMode};
use modelrelay_core::control;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightCheck {
    pub name: String,
    pub ok: bool,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightReport {
    pub ok: bool,
    pub checks: Vec<PreflightCheck>,
}

const EXCLUSIVE_GPU_PROCESS_STEMS: &[&str] = &[
    "lm studio",
    "llama-server",
    "llmster",
    "lms",
    "ollama",
    "ollama_llama_server",
];

/// Evaluate mode-specific exclusivity checks without mutating any running process.
pub fn check_preflight(
    mode: BenchMode,
    engine: EngineMode,
    skip_process_check: bool,
) -> PreflightReport {
    let mut checks = Vec::new();
    let runs = control::runs().unwrap_or_default();

    match mode {
        BenchMode::Agentic => {
            let ok = runs.len() == 1;
            checks.push(PreflightCheck {
                name: "relay_running".into(),
                ok,
                detail: if ok {
                    format!("Active ModelRelay operator run: {}", runs[0])
                } else if runs.is_empty() {
                    "Agentic benchmarks require a running ModelRelay operator relay (`modelrelay start`)."
                        .into()
                } else {
                    format!(
                        "Multiple active ModelRelay runs ({}) — stop extras before running agentic benchmarks.",
                        runs.len()
                    )
                },
            });
        }
        _ => {
            let relay_stopped = runs.is_empty();
            checks.push(PreflightCheck {
                name: "relay_stopped".into(),
                ok: relay_stopped,
                detail: if relay_stopped {
                    "No active ModelRelay relay daemon running.".into()
                } else {
                    format!(
                        "Active ModelRelay relay detected ({}) — stop it first (`modelrelay stop`).",
                        runs.join(", ")
                    )
                },
            });

            if matches!(engine, EngineMode::RawEngine) && !skip_process_check {
                let busy = active_gpu_engine_processes();
                let ok = busy.is_empty();
                checks.push(PreflightCheck {
                    name: "gpu_exclusive".into(),
                    ok,
                    detail: if ok {
                        "No conflicting local GPU engine processes detected.".into()
                    } else {
                        format!(
                            "Close or safely stop these processes before raw-engine benchmarks: {}",
                            busy.join(", ")
                        )
                    },
                });
            }
        }
    }

    let ok = checks.iter().all(|c| c.ok);
    PreflightReport { ok, checks }
}

#[cfg(windows)]
fn active_gpu_engine_processes() -> Vec<String> {
    use std::collections::BTreeSet;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
    };

    let mut found = BTreeSet::new();
    let self_pid = std::process::id();
    // SAFETY: Standard Win32 Toolhelp32 snapshot with initialized `dwSize`.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return Vec::new();
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                if entry.th32ProcessID != self_pid {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    let stem = name
                        .strip_suffix(".exe")
                        .or_else(|| name.strip_suffix(".EXE"))
                        .unwrap_or(&name)
                        .to_ascii_lowercase();
                    if EXCLUSIVE_GPU_PROCESS_STEMS.contains(&stem.as_str()) {
                        found.insert(name);
                    }
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    found.into_iter().collect()
}

#[cfg(not(windows))]
fn active_gpu_engine_processes() -> Vec<String> {
    Vec::new()
}

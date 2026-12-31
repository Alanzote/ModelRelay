//! Sequential agentic comparisons. Only the daemon can approve an idle route switch.
use crate::{
    CancelToken,
    agentic::{
        AgenticProgress, AgenticRunOptions, AgenticSummary, CleanupPolicy, StageOptions, fresh_dir,
        load_suite_manifest, run_configured_suite, unique_id,
    },
    store::csv_escape,
};
use modelrelay_core::control;
use modelrelay_ops::{
    config_mgr::load_operator_config, fs_safe::stage_file, provider::provider_routes_for_preset,
};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Clone, Debug, Default)]
pub struct MatrixOptions {
    pub presets: Vec<String>,
    pub suites: Vec<PathBuf>,
    pub merge_mcp: Option<PathBuf>,
    pub cleanup: CleanupPolicy,
    pub agent: AgenticRunOptions,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MatrixCellSummary {
    pub preset: Option<String>,
    pub suite_id: String,
    pub suite_path: PathBuf,
    pub run_dir: Option<PathBuf>,
    pub result: Option<AgenticSummary>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MatrixSummary {
    pub matrix_id: String,
    pub run_dir: Option<PathBuf>,
    pub cells: Vec<MatrixCellSummary>,
    pub passed: usize,
    pub failed: usize,
    pub cancelled: bool,
}

pub fn build_matrix_plan(install: &Path, opts: &MatrixOptions) -> Result<MatrixSummary, String> {
    if opts.suites.is_empty() {
        return Err("at least one suite required".into());
    }
    let config = load_operator_config(&std::path::absolute(install).map_err(|e| e.to_string())?)?;
    let mut presets = Vec::new();
    for id in &opts.presets {
        let cfg = config.as_ref().ok_or("presets require config/relay.json")?;
        if provider_routes_for_preset(&cfg.relay, Some(id))?.is_empty() {
            return Err("empty route preset".into());
        }
        presets.push(Some(id.clone()));
    }
    if presets.is_empty() {
        presets.push(None)
    }
    let suites = opts
        .suites
        .iter()
        .map(|p| load_suite_manifest(p).map(|(_, m)| (p, m.id)))
        .collect::<Result<Vec<_>, _>>()?;
    let mut cells = vec![];
    for preset in presets {
        for (path, id) in &suites {
            cells.push(MatrixCellSummary {
                preset: preset.clone(),
                suite_id: id.clone(),
                suite_path: (*path).clone(),
                run_dir: None,
                result: None,
            });
        }
    }
    Ok(MatrixSummary {
        matrix_id: unique_id().replacen("agentic", "matrix", 1),
        run_dir: None,
        cells,
        passed: 0,
        failed: 0,
        cancelled: false,
    })
}

pub async fn run_matrix(
    install: &Path,
    opts: &MatrixOptions,
    cancel: CancelToken,
    mut progress: impl FnMut(AgenticProgress),
) -> Result<MatrixSummary, String> {
    let mut summary = build_matrix_plan(install, opts)?;
    let initial = if opts.agent.skip_relay_check {
        None
    } else {
        let ids = control::runs().map_err(|_| "cannot identify daemon")?;
        let [id] = ids.as_slice() else {
            return Err("expected one active daemon".into());
        };
        Some(crate::agentic::verified_status(install, id).await?)
    };
    let root = fresh_dir(
        &opts
            .agent
            .explicit_out
            .clone()
            .unwrap_or_else(|| install.join("benchmarks").join(&summary.matrix_id)),
    )?;
    summary.run_dir = Some(root.clone());
    let mut switched = false;
    let result: Result<(), String> = async {
        let mut active = initial.as_ref().and_then(|s| s.active_preset.clone());
        for (i, cell) in summary.cells.iter_mut().enumerate() {
            if cancel.is_cancelled() {
                break;
            }
            if let Some(status) = &initial
                && let Some(id) = cell.preset.as_deref()
                && active != cell.preset
            {
                switched = true;
                let changed = control::set_preset(&status.run_id, Some(id))
                    .await
                    .map_err(|_| "idle preset switch failed")?;
                active = changed.active_preset;
                if active != cell.preset {
                    return Err("preset switch unconfirmed".into());
                }
            }
            let stage = StageOptions {
                suite_path: cell.suite_path.clone(),
                preset: cell.preset.clone(),
                merge_mcp: opts.merge_mcp.clone(),
                explicit_out: Some(root.join(format!("cell-{i:04}"))),
                skip_relay_check: opts.agent.skip_relay_check,
            };
            let (dir, run) = run_configured_suite(
                install,
                &opts.agent,
                &stage,
                opts.cleanup,
                cancel.clone(),
                Arc::new(AtomicBool::new(false)),
                &mut progress,
            )
            .await?;
            let agent = run.agentic.ok_or("missing agentic summary")?;
            if agent.passed {
                summary.passed += 1
            } else {
                summary.failed += 1
            }
            cell.run_dir = Some(dir);
            cell.preset = agent.preset.clone();
            cell.result = Some(agent);
        }
        Ok(())
    }
    .await;
    let restored = if switched && let Some(status) = initial {
        control::set_preset(&status.run_id, status.active_preset.as_deref())
            .await
            .is_ok_and(|s| s.active_preset == status.active_preset)
    } else {
        true
    };
    summary.cancelled = cancel.is_cancelled();
    let saved = save_matrix(&root, &summary);
    if !restored {
        return Err(format!(
            "initial preset restoration unconfirmed; verify relay state. Matrix directory {}",
            root.display()
        ));
    }
    saved?;
    result?;
    Ok(summary)
}

fn save_matrix(dir: &Path, summary: &MatrixSummary) -> Result<(), String> {
    stage_file(
        &dir.join("matrix-summary.json"),
        &serde_json::to_vec_pretty(summary).map_err(|e| e.to_string())?,
    )?;
    stage_file(
        &dir.join("matrix-summary.csv"),
        render_matrix_csv(summary).as_bytes(),
    )
}

pub fn render_matrix_csv(summary: &MatrixSummary) -> String {
    let mut csv = String::from(
        "preset,suite_id,status,duration_s,commits_added,requests,completed,reloads,transitions,vram_peak_mib\n",
    );
    for cell in &summary.cells {
        let mut fields = vec![
            csv_escape(cell.preset.as_deref().unwrap_or("")),
            csv_escape(&cell.suite_id),
        ];
        if let Some(r) = &cell.result {
            fields.extend([
                if r.passed { "PASS" } else { "FAIL" }.into(),
                r.duration_s.to_string(),
                r.commits_added.to_string(),
            ]);
            fields.extend(
                [
                    r.diagnostics_requests,
                    r.diagnostics_completed,
                    r.reloads,
                    r.transitions,
                ]
                .map(|v| v.map(|n| n.to_string()).unwrap_or_default()),
            );
            fields.push(r.vram_peak_mib.map(|n| n.to_string()).unwrap_or_default());
        } else {
            fields.push("NOT RUN".into());
            fields.resize(10, String::new());
        }
        csv.push_str(&fields.join(","));
        csv.push('\n');
    }
    csv
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn serializes_unmeasured_cells_without_inventing_metrics() {
        let plan = build_matrix_plan(
            Path::new("."),
            &MatrixOptions {
                suites: vec![
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benchmarks/taskboard"),
                ],
                ..Default::default()
            },
        )
        .unwrap();
        let restored: MatrixSummary =
            serde_json::from_slice(&serde_json::to_vec(&plan).unwrap()).unwrap();
        assert!(render_matrix_csv(&restored).contains(",taskboard,NOT RUN,,,,,,,"));
        assert_eq!(restored.passed + restored.failed, 0);
    }
}

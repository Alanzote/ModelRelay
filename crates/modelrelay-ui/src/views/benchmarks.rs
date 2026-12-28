//! Tab 4/5 — `Benchmarks`: three full-width underline sub-tabs (`Run & Sweep`,
//! `History & Compare`, and `Agentic`) backed by `modelrelay-bench` on a dedicated
//! cancellable background thread. Strictly vendor-neutral (zero hardcoded GPUs/models).
use crate::{
    icons::Icon,
    state::{AppState, BenchmarksSectionTab, UiAction, WorkerCommand},
    theme::Palette,
    widgets::{self, ButtonTone},
};
use egui::{Align, Layout, RichText, Ui};
use modelrelay_bench::{
    BenchMode, BenchSpec, EngineMode, PromoteOptions, WorkloadSuite,
    agentic::{AgenticDriver, AgenticRunOptions},
    parse_axis_arg,
    spill::CandidateStatus,
};
use modelrelay_tray_platform::FilePicker;
use std::path::PathBuf;

pub fn render_benchmarks(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    widgets::header_row(ui, |ui| {
        ui.vertical(|ui| {
            ui.label(
                RichText::new("Benchmarks")
                    .color(pal.text_primary)
                    .strong()
                    .size(18.0),
            );
            ui.label(
                RichText::new(
                    "Hardware-agnostic profile verification, parameter sweeps, A/B comparisons, and agentic suites.",
                )
                .color(pal.text_muted)
                .size(12.0),
            );
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::action_button(
                ui,
                Icon::Refresh,
                "Refresh",
                ButtonTone::Subtle,
                !state.benchmarks.loading && !state.benchmarks.running,
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::Enqueue(WorkerCommand::LoadBenchmarksData));
            }
        });
    });
    ui.add_space(10.0);

    ui.horizontal(|ui| {
        for (tab, icon) in [
            (BenchmarksSectionTab::RunSweep, Icon::Sliders),
            (BenchmarksSectionTab::HistoryCompare, Icon::Benchmarks),
            (BenchmarksSectionTab::Agentic, Icon::Terminal),
        ] {
            if widgets::underline_tab(ui, icon, tab.label(), state.benchmarks.section == tab, pal)
                .clicked()
            {
                state.benchmarks.section = tab;
            }
        }
    });
    ui.separator();
    ui.add_space(10.0);

    if let Some((ok, msg)) = &state.benchmarks.notice {
        let tone = if *ok { pal.running } else { pal.error };
        notice_card(
            ui,
            tone,
            if *ok { "Benchmarks" } else { "Benchmark Error" },
            msg,
            pal,
        );
        ui.add_space(8.0);
    }

    match state.benchmarks.section {
        BenchmarksSectionTab::RunSweep => render_run_sweep(ui, state, pal, actions),
        BenchmarksSectionTab::HistoryCompare => render_history_compare(ui, state, pal, actions),
        BenchmarksSectionTab::Agentic => render_agentic(ui, state, pal, picker, actions),
    }
}

fn render_run_sweep(ui: &mut Ui, state: &mut AppState, pal: &Palette, actions: &mut Vec<UiAction>) {
    // Host & backend discovery summary card
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Host & Backend Capabilities")
                .color(pal.text_primary)
                .strong()
                .size(13.5),
        );
        ui.add_space(4.0);
        if let Some(disc) = &state.benchmarks.discovery {
            let gpu_text = match (&disc.host.gpu_name, disc.host.gpu_vram_total_bytes) {
                (Some(name), Some(vram)) => format!(
                    "{name} ({:.0} MiB VRAM, driver {})",
                    vram as f64 / (1024.0 * 1024.0),
                    disc.host.gpu_driver.as_deref().unwrap_or("-")
                ),
                (Some(name), None) => name.clone(),
                _ => "CPU/RAM monitor only (no NVML GPU detected)".into(),
            };
            ui.label(
                RichText::new(format!(
                    "Host: {} / {} ({} cores)  |  GPU: {}",
                    disc.host.os,
                    disc.host.arch,
                    disc.host
                        .cpu_logical_cores
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "?".into()),
                    gpu_text
                ))
                .color(pal.text_secondary)
                .size(12.0),
            );
            let raw_supported = disc.backends.iter().any(|b| b.supports_raw_engine);
            let rt_count: usize = disc
                .backends
                .iter()
                .filter_map(|b| b.raw_engine.as_ref())
                .map(|r| r.runtimes.len())
                .sum();
            ui.label(
                RichText::new(format!(
                    "Configured profiles: {}  |  Raw-engine capability: {} ({} runtimes discovered)",
                    if disc.configured_profiles.is_empty() {
                        "none".to_owned()
                    } else {
                        disc.configured_profiles.join(", ")
                    },
                    if raw_supported { "available" } else { "unavailable" },
                    rt_count
                ))
                .color(pal.text_muted)
                .size(11.5),
            );
        } else {
            ui.label(
                RichText::new("Click Refresh to discover host sensors, backends, and runtimes.")
                    .color(pal.text_muted)
                    .size(12.0),
            );
        }
    });

    ui.add_space(10.0);

    // Live progress card when running
    if state.benchmarks.running {
        widgets::card(ui, pal, |ui| {
            widgets::header_row(ui, |ui| {
                ui.label(
                    RichText::new("Active Benchmark Run")
                        .color(pal.text_primary)
                        .strong()
                        .size(14.0),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::action_button(
                        ui,
                        Icon::Stop,
                        "Cancel",
                        ButtonTone::Danger,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::CancelBenchmark));
                    }
                });
            });
            ui.add_space(6.0);
            if let Some(p) = &state.benchmarks.live_progress {
                let frac = if p.estimated_trials > 0 {
                    (p.completed_trials as f32 / p.estimated_trials as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ui.add(egui::ProgressBar::new(frac).show_percentage());
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Candidate {}/{}: {}  |  Stage: {}  |  Trials: {}/{}",
                        p.candidate_index,
                        p.candidate_total,
                        p.candidate_label,
                        p.stage,
                        p.completed_trials,
                        p.estimated_trials
                    ))
                    .color(pal.text_secondary)
                    .size(12.0),
                );
                if let Some(used) = p.vram_used_mib {
                    let tot = p
                        .vram_total_mib
                        .map(|t| format!(" / {t:.0} MiB"))
                        .unwrap_or_default();
                    let util = p
                        .gpu_pct
                        .map(|u| format!("  |  GPU {u}%"))
                        .unwrap_or_default();
                    ui.label(
                        RichText::new(format!("VRAM: {used:.0} MiB{tot}{util}"))
                            .monospace()
                            .color(pal.text_muted)
                            .size(11.5),
                    );
                }
            } else {
                ui.label(
                    RichText::new("Initializing benchmark run...")
                        .color(pal.text_muted)
                        .size(12.0),
                );
            }
        });
        ui.add_space(10.0);
    }

    // Matrix builder card
    let raw_available = state
        .benchmarks
        .discovery
        .as_ref()
        .is_some_and(|d| d.backends.iter().any(|b| b.supports_raw_engine));

    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Benchmark Matrix Configuration")
                .color(pal.text_primary)
                .strong()
                .size(14.0),
        );
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            ui.label(RichText::new("Mode:").color(pal.text_secondary).size(12.0));
            for (m, lbl) in [
                (BenchMode::Verify, "Verify Profiles"),
                (BenchMode::Sweep, "Parameter Sweep"),
                (BenchMode::Prefill, "Prefill Runtimes"),
                (BenchMode::Switch, "Profile Switch"),
            ] {
                if ui
                    .selectable_label(state.benchmarks.mode == m, lbl)
                    .clicked()
                {
                    state.benchmarks.mode = m;
                    if m == BenchMode::Prefill && raw_available {
                        state.benchmarks.engine = EngineMode::RawEngine;
                    }
                    state.benchmarks.preview = None;
                }
            }
        });

        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Engine:")
                    .color(pal.text_secondary)
                    .size(12.0),
            );
            if ui
                .selectable_label(
                    state.benchmarks.engine == EngineMode::BackendLifecycle,
                    "Backend Plugin Lifecycle",
                )
                .clicked()
            {
                state.benchmarks.engine = EngineMode::BackendLifecycle;
                state.benchmarks.preview = None;
            }
            ui.add_enabled_ui(raw_available, |ui| {
                if ui
                    .selectable_label(
                        state.benchmarks.engine == EngineMode::RawEngine,
                        "Raw Engine (exclusive GPU)",
                    )
                    .clicked()
                {
                    state.benchmarks.engine = EngineMode::RawEngine;
                    state.benchmarks.preview = None;
                }
            });
        });

        ui.horizontal(|ui| {
            ui.label(RichText::new("Suite:").color(pal.text_secondary).size(12.0));
            for (s, lbl) in [
                (WorkloadSuite::Single, "Single"),
                (WorkloadSuite::Quick, "Quick"),
                (WorkloadSuite::Full, "Full"),
                (WorkloadSuite::MultiTurnTrace, "Multi-Turn Trace"),
            ] {
                if ui
                    .selectable_label(state.benchmarks.suite == s, lbl)
                    .clicked()
                {
                    state.benchmarks.suite = s;
                    state.benchmarks.preview = None;
                }
            }
        });

        ui.add_space(4.0);
        egui::Grid::new("mr_bench_matrix_grid")
            .num_columns(2)
            .spacing([12.0, 6.0])
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Profile(s) (comma-sep):")
                        .color(pal.text_secondary)
                        .size(12.0),
                );
                ui.text_edit_singleline(&mut state.benchmarks.profiles_text);
                ui.end_row();

                ui.label(
                    RichText::new("Contexts (comma-sep, optional):")
                        .color(pal.text_secondary)
                        .size(12.0),
                );
                ui.text_edit_singleline(&mut state.benchmarks.contexts_text);
                ui.end_row();

                ui.label(
                    RichText::new("Parallel slots (comma-sep, optional):")
                        .color(pal.text_secondary)
                        .size(12.0),
                );
                ui.text_edit_singleline(&mut state.benchmarks.slots_text);
                ui.end_row();

                ui.label(
                    RichText::new("Sweep axes (one KEY=V1,V2 per line):")
                        .color(pal.text_secondary)
                        .size(12.0),
                );
                ui.add(
                    egui::TextEdit::multiline(&mut state.benchmarks.axes_text)
                        .desired_rows(2)
                        .desired_width(360.0),
                );
                ui.end_row();

                ui.label(
                    RichText::new("Rounds / Output tokens:")
                        .color(pal.text_secondary)
                        .size(12.0),
                );
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut state.benchmarks.rounds).range(1..=10));
                    ui.label("rounds");
                    ui.add_space(10.0);
                    ui.add(
                        egui::DragValue::new(&mut state.benchmarks.output_tokens)
                            .range(32..=4096)
                            .speed(32),
                    );
                    ui.label("tokens");
                });
                ui.end_row();
            });

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::action_button(
                ui,
                Icon::Eye,
                "Preview Plan",
                ButtonTone::Default,
                !state.benchmarks.running,
                pal,
            )
            .clicked()
            {
                match build_spec_from_ui(&state.benchmarks) {
                    Ok(spec) => {
                        state.benchmarks.notice = None;
                        actions.push(UiAction::Enqueue(WorkerCommand::PreviewBenchmark { spec }));
                    }
                    Err(e) => {
                        state.benchmarks.notice = Some((false, e));
                    }
                }
            }

            let can_run = !state.benchmarks.running
                && state
                    .benchmarks
                    .preview
                    .as_ref()
                    .is_some_and(|p| p.preflight.ok);
            if widgets::action_button(
                ui,
                Icon::Play,
                "Start Benchmark",
                ButtonTone::Primary,
                can_run,
                pal,
            )
            .clicked()
                && let Some(prev) = &state.benchmarks.preview
            {
                actions.push(UiAction::Enqueue(WorkerCommand::StartBenchmark {
                    spec: prev.spec.clone(),
                    goal: state.benchmarks.rank_goal,
                }));
            }
        });

        if let Some(prev) = &state.benchmarks.preview {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "Preview: {} candidate(s), {} estimated trial(s), plan {}",
                    prev.plan.candidates.len(),
                    prev.plan.estimated_trials,
                    &prev.plan.plan_sha256[..12.min(prev.plan.plan_sha256.len())]
                ))
                .color(pal.text_primary)
                .strong()
                .size(12.5),
            );
            for chk in &prev.preflight.checks {
                let col = if chk.ok { pal.running } else { pal.error };
                ui.label(
                    RichText::new(format!(
                        "[{}] {}: {}",
                        if chk.ok { "OK" } else { "BLOCKED" },
                        chk.name,
                        chk.detail
                    ))
                    .color(col)
                    .size(11.5),
                );
            }
        }
    });
}

fn render_history_compare(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Saved Benchmark Runs")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.0),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} run(s)", state.benchmarks.runs.len()))
                        .color(pal.text_muted)
                        .size(11.5),
                );
            });
        });
        ui.add_space(6.0);

        if state.benchmarks.runs.is_empty() {
            ui.label(
                RichText::new("No saved runs found under benchmarks/ yet.")
                    .color(pal.text_muted)
                    .size(12.0),
            );
        } else {
            for run in &state.benchmarks.runs.clone() {
                ui.horizontal(|ui| {
                    let selected = state.benchmarks.selected_run_id.as_deref() == Some(&run.run_id);
                    if ui
                        .selectable_label(
                            selected,
                            format!(
                                "{}  ({:?}, {} candidates){}",
                                run.run_id,
                                run.mode,
                                run.candidate_count,
                                if run.baseline_names.is_empty() {
                                    String::new()
                                } else {
                                    format!(" [{}]", run.baseline_names.join(", "))
                                }
                            ),
                        )
                        .clicked()
                    {
                        state.benchmarks.selected_run_id = Some(run.run_id.clone());
                        actions.push(UiAction::Enqueue(WorkerCommand::LoadBenchmarkSummary {
                            path: run.path.clone(),
                        }));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Compare B").clicked() {
                            state.benchmarks.compare_candidate = run.run_id.clone();
                        }
                        if ui.small_button("Baseline A").clicked() {
                            state.benchmarks.compare_baseline = run.run_id.clone();
                        }
                    });
                });
            }
        }
    });

    ui.add_space(10.0);

    // Selected run results + Promote action
    if let Some(summary) = state.benchmarks.selected_summary.clone() {
        widgets::card(ui, pal, |ui| {
            ui.label(
                RichText::new(format!(
                    "Run {} — {:?} ({:.1}s)",
                    summary.run_id, summary.mode, summary.duration_s
                ))
                .color(pal.text_primary)
                .strong()
                .size(13.5),
            );
            ui.add_space(6.0);
            egui::Grid::new("mr_bench_candidates_table")
                .striped(true)
                .spacing([10.0, 4.0])
                .show(ui, |ui| {
                    for hdr in [
                        "Candidate",
                        "Status",
                        "Load (s)",
                        "Prefill",
                        "Decode",
                        "Wall",
                        "Free VRAM",
                        "Action",
                    ] {
                        ui.label(
                            RichText::new(hdr)
                                .strong()
                                .color(pal.text_secondary)
                                .size(11.5),
                        );
                    }
                    ui.end_row();

                    for c in &summary.candidates {
                        ui.label(RichText::new(&c.label).monospace().size(11.5));
                        let (st_lbl, st_col) = match c.status {
                            CandidateStatus::Pass => ("Pass", pal.running),
                            CandidateStatus::SpillRisk => ("Spill Risk", pal.busy),
                            CandidateStatus::Failed => ("Failed", pal.error),
                        };
                        widgets::status_pill(ui, st_lbl, st_col, false, pal);
                        let fmt = |v: Option<f64>| {
                            v.map(|n| format!("{n:.1}")).unwrap_or_else(|| "-".into())
                        };
                        ui.label(fmt(c.load_ms.map(|m| m as f64 / 1000.0)));
                        ui.label(fmt(c.median_prefill_tps));
                        ui.label(fmt(c.median_decode_tps));
                        ui.label(fmt(c.median_output_per_wall_s));
                        ui.label(fmt(c.hardware.min_free_vram_mib));

                        let promotable = c.status == CandidateStatus::Pass;
                        if ui
                            .add_enabled(promotable, egui::Button::new("Promote…"))
                            .clicked()
                        {
                            let target = c
                                .base_profile
                                .clone()
                                .unwrap_or_else(|| state.benchmarks.promote_target_profile.clone());
                            state.benchmarks.promote_target_profile = target.clone();
                            state.benchmarks.promote_candidate_id = Some(c.id.clone());
                            actions.push(UiAction::Enqueue(WorkerCommand::PlanBenchmarkPromote {
                                run_ref: summary.run_id.clone(),
                                options: PromoteOptions {
                                    target_profile: target,
                                    candidate_id: Some(c.id.clone()),
                                    goal: state.benchmarks.rank_goal,
                                    route_input_limit: parse_opt_u32(
                                        &state.benchmarks.promote_input_limit,
                                    ),
                                    route_output_cap: parse_opt_u32(
                                        &state.benchmarks.promote_output_cap,
                                    ),
                                    allow_spill_risk: false,
                                },
                            }));
                        }
                        ui.end_row();
                    }
                });

            if let Some(promote) = state.benchmarks.promote_preview.clone() {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(6.0);
                ui.label(
                    RichText::new(format!(
                        "Promote Preview: {} -> profile `{}`",
                        promote.candidate_label, promote.target_profile
                    ))
                    .strong()
                    .color(pal.text_primary)
                    .size(12.5),
                );
                for line in &promote.diff_summary {
                    ui.label(
                        RichText::new(format!("• {line}"))
                            .color(pal.text_secondary)
                            .size(11.5),
                    );
                }
                for adv in &promote.advisories {
                    notice_card(ui, pal.busy, "Provider Advisory", &adv.message, pal);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let stopped = matches!(
                        state.snapshot,
                        crate::state::RelaySnapshot::Stopped
                            | crate::state::RelaySnapshot::Unconfigured
                    );
                    if widgets::action_button(
                        ui,
                        Icon::Check,
                        "Confirm Backup & Promote",
                        ButtonTone::Primary,
                        stopped && !promote.is_noop,
                        pal,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::ApplyBenchmarkPromote {
                            run_ref: summary.run_id.clone(),
                            options: promote.options.clone(),
                        }));
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Close,
                        "Dismiss",
                        ButtonTone::Subtle,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        state.benchmarks.promote_preview = None;
                    }
                });
            }
        });
        ui.add_space(10.0);
    }

    // A/B comparison card
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Side-by-Side A/B Comparison")
                .color(pal.text_primary)
                .strong()
                .size(13.5),
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Baseline A:");
            ui.text_edit_singleline(&mut state.benchmarks.compare_baseline);
            ui.label("Candidate B:");
            ui.text_edit_singleline(&mut state.benchmarks.compare_candidate);
            if widgets::action_button(
                ui,
                Icon::Benchmarks,
                "Compare",
                ButtonTone::Primary,
                !state.benchmarks.compare_baseline.trim().is_empty()
                    && !state.benchmarks.compare_candidate.trim().is_empty(),
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::Enqueue(WorkerCommand::CompareBenchmarks {
                    baseline: state.benchmarks.compare_baseline.trim().to_owned(),
                    candidate: state.benchmarks.compare_candidate.trim().to_owned(),
                    tolerance_pct: Some(5.0),
                }));
            }
        });

        if let Some(cmp) = &state.benchmarks.compare_report {
            ui.add_space(6.0);
            ui.label(
                RichText::new(modelrelay_bench::format_compare_table(cmp))
                    .monospace()
                    .color(pal.text_secondary)
                    .size(11.0),
            );
        }
    });
}

fn render_agentic(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Agentic End-to-End Suite Runner")
                .color(pal.text_primary)
                .strong()
                .size(14.0),
        );
        ui.label(
            RichText::new(
                "Stages a disposable Git workspace, installs project skills, records relay diagnostics, and runs independent verification.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            ui.label("Suite folder / manifest:");
            ui.text_edit_singleline(&mut state.benchmarks.agentic_suite_path);
            if ui.button("Browse…").clicked()
                && let Some(dir) = picker.pick_folder("Select benchmark suite directory")
            {
                state.benchmarks.agentic_suite_path = dir.display().to_string();
            }
        });

        ui.horizontal(|ui| {
            ui.label("Driver:");
            if ui
                .selectable_label(
                    state.benchmarks.agentic_driver == AgenticDriver::Guided,
                    "Guided Host Session (watch batch close)",
                )
                .clicked()
            {
                state.benchmarks.agentic_driver = AgenticDriver::Guided;
            }
            if ui
                .selectable_label(
                    state.benchmarks.agentic_driver == AgenticDriver::HeadlessCli,
                    "Unattended Agent CLI",
                )
                .clicked()
            {
                state.benchmarks.agentic_driver = AgenticDriver::HeadlessCli;
            }
        });

        ui.checkbox(
            &mut state.benchmarks.agentic_keep_workspace,
            "Keep disposable workspace after verification",
        );

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let can_start =
                !state.benchmarks.running && !state.benchmarks.agentic_suite_path.trim().is_empty();
            if widgets::action_button(
                ui,
                Icon::Play,
                "Stage & Start Agentic Suite",
                ButtonTone::Primary,
                can_start,
                pal,
            )
            .clicked()
            {
                let opts = AgenticRunOptions {
                    suite_path: PathBuf::from(state.benchmarks.agentic_suite_path.trim()),
                    driver: state.benchmarks.agentic_driver,
                    keep_workspace: state.benchmarks.agentic_keep_workspace,
                    ..AgenticRunOptions::default()
                };
                actions.push(UiAction::Enqueue(WorkerCommand::StartAgenticBenchmark {
                    options: opts,
                }));
            }
            if state.benchmarks.running {
                if widgets::action_button(
                    ui,
                    Icon::Check,
                    "Finish & Verify Now",
                    ButtonTone::Default,
                    true,
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::FinishGuidedAgentic));
                }
                if widgets::action_button(ui, Icon::Stop, "Cancel", ButtonTone::Danger, true, pal)
                    .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::CancelBenchmark));
                }
            }
        });

        if let Some(prog) = &state.benchmarks.agentic_progress {
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "Stage: {}  |  Workspace: {}",
                    prog.stage,
                    prog.workspace_dir.display()
                ))
                .color(pal.text_primary)
                .size(12.0),
            );
            if ui.button("Copy Benchmark Prompt").clicked() {
                ui.ctx().copy_text(prog.rendered_prompt.clone());
            }
            let mut prompt_view = prog.rendered_prompt.clone();
            ui.add(
                egui::TextEdit::multiline(&mut prompt_view)
                    .desired_rows(6)
                    .desired_width(f32::INFINITY),
            );
        }
    });
}

fn build_spec_from_ui(b: &crate::state::BenchmarksState) -> Result<BenchSpec, String> {
    let profiles: Vec<String> = b
        .profiles_text
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    let contexts: Vec<u32> = b
        .contexts_text
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<u32>()
                .map_err(|_| format!("invalid context `{s}`"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let slots: Vec<u32> = b
        .slots_text
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.parse::<u32>()
                .map_err(|_| format!("invalid slot count `{s}`"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let axes = b
        .axes_text
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(parse_axis_arg)
        .collect::<Result<Vec<_>, _>>()?;

    Ok(BenchSpec {
        mode: b.mode,
        engine: b.engine,
        profiles,
        contexts,
        slots,
        axes,
        suite: b.suite,
        rounds: b.rounds,
        output_tokens: b.output_tokens,
        ..BenchSpec::default()
    })
}

fn parse_opt_u32(s: &str) -> Option<u32> {
    let t = s.trim();
    if t.is_empty() { None } else { t.parse().ok() }
}

fn notice_card(ui: &mut Ui, accent: egui::Color32, title: &str, body: &str, pal: &Palette) {
    widgets::card(ui, pal, |ui| {
        ui.label(RichText::new(title).strong().color(accent).size(12.5));
        ui.label(RichText::new(body).color(pal.text_secondary).size(12.0));
    });
}

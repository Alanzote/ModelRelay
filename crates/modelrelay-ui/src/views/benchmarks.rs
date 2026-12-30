//! Tab 4 — `Benchmarks`: Terminal OLED 3-zone layout matching `Settings` (pinned top header
//! with underline sub-tabs, scrollable content canvas, pinned bottom action footer aligned with
//! the nav rail footer, and centered viewport-responsive modals). Strictly vendor-neutral.
use crate::{
    icons::Icon,
    state::{AppState, BenchmarksSectionTab, ConfigApplyMode, UiAction, WorkerCommand},
    theme::Palette,
    widgets::{self, ButtonTone, ModalSize, ModalTone},
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};
use modelrelay_bench::{
    BenchMode, BenchSpec, EngineMode, PromoteOptions, RankGoal, SpillPolicy, WorkloadSuite,
    agentic::{AgenticDriver, AgenticRunOptions},
    compare::MetricDelta,
    parse_axis_arg,
    spill::{CandidateStatus, classify_and_rank},
};
use modelrelay_tray_platform::FilePicker;
use std::path::PathBuf;

pub fn render_benchmarks(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    // 1. Pinned Top Header (identical rhythm and divider alignment to `Settings`).
    egui::TopBottomPanel::top("mr_benchmarks_header")
        .resizable(false)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(pal.bg_canvas)
                .inner_margin(Margin {
                    left: 20,
                    right: 20,
                    top: 16,
                    bottom: 0,
                }),
        )
        .show_inside(ui, |ui| {
            widgets::header_row(ui, |ui| {
                ui.label(
                    RichText::new("Benchmarks")
                        .color(pal.text_primary)
                        .strong()
                        .size(18.0),
                );
                if state.benchmarks.running {
                    ui.add_space(6.0);
                    widgets::status_pill(ui, "Running", pal.accent, true, pal);
                } else if let Some((true, ref msg)) = state.benchmarks.notice {
                    ui.add_space(6.0);
                    ui.scope(|ui| {
                        widgets::status_pill(ui, "Updated", pal.running, false, pal);
                    })
                    .response
                    .on_hover_text(msg);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(
                        ui,
                        Icon::Refresh,
                        "Refresh hardware sensors, runtimes, and saved runs",
                        !state.benchmarks.loading && !state.benchmarks.running,
                        28.0,
                        pal,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::LoadBenchmarksData));
                    }
                });
            });
            ui.label(
                RichText::new(
                    "Verify configured profiles, sweep hardware parameters, compare runs side-by-side, and run repeatable agentic suites.",
                )
                .color(pal.text_muted)
                .size(12.0),
            );

            ui.add_space(10.0);

            ui.horizontal(|ui| {
                for (tab, icon) in [
                    (BenchmarksSectionTab::RunSweep, Icon::Sliders),
                    (BenchmarksSectionTab::HistoryCompare, Icon::Benchmarks),
                    (BenchmarksSectionTab::Agentic, Icon::Terminal),
                ] {
                    if widgets::underline_tab(
                        ui,
                        icon,
                        tab.label(),
                        state.benchmarks.section == tab,
                        pal,
                    )
                    .clicked()
                    {
                        state.benchmarks.section = tab;
                    }
                }
            });
            let sep_rect = ui.max_rect();
            ui.painter().hline(
                (sep_rect.left() - 20.0)..=(sep_rect.right() + 20.0),
                ui.cursor().top(),
                Stroke::new(1.0_f32, pal.border),
            );
        });

    // 2. Pinned Bottom Action Footer (locked to `MAIN_FOOTER_HEIGHT` to match nav rail + Settings).
    egui::TopBottomPanel::bottom("mr_benchmarks_footer")
        .resizable(false)
        .exact_height(crate::window::MAIN_FOOTER_HEIGHT)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(pal.bg_chrome)
                .inner_margin(Margin::symmetric(20, 10)),
        )
        .show_inside(ui, |ui| {
            let panel_rect = ui.max_rect();
            ui.painter().hline(
                (panel_rect.left() - 20.0)..=(panel_rect.right() + 20.0),
                panel_rect.top() - 10.0,
                Stroke::new(1.0_f32, pal.border),
            );
            render_benchmarks_footer(ui, state, pal, actions);
        });

    // 3. Scrollable Middle Content Canvas.
    egui::CentralPanel::default()
        .frame(Frame::new().fill(pal.bg_canvas))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("mr_benchmarks_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    Frame::new()
                        .inner_margin(Margin {
                            left: 20,
                            right: 20,
                            top: 14,
                            bottom: 16,
                        })
                        .show(ui, |ui| {
                            if let Some((ok, msg)) = state.benchmarks.notice.clone() {
                                if ok {
                                    let mut dismiss = false;
                                    Frame::new()
                                        .fill(pal.tint(pal.running, 14))
                                        .stroke(Stroke::new(1.0_f32, pal.running))
                                        .corner_radius(CornerRadius::same(4))
                                        .inner_margin(Margin::same(10))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            widgets::header_row(ui, |ui| {
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&msg)
                                                            .color(pal.running)
                                                            .size(12.0),
                                                    )
                                                    .wrap(),
                                                );
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        if widgets::icon_button(
                                                            ui,
                                                            Icon::Close,
                                                            "Dismiss notice",
                                                            true,
                                                            22.0,
                                                            pal,
                                                        )
                                                        .clicked()
                                                        {
                                                            dismiss = true;
                                                        }
                                                    },
                                                );
                                            });
                                        });
                                    if dismiss {
                                        state.benchmarks.notice = None;
                                    }
                                    ui.add_space(10.0);
                                } else {
                                    error_callout(ui, &msg, pal);
                                    ui.add_space(10.0);
                                }
                            }
                            match state.benchmarks.section {
                                BenchmarksSectionTab::RunSweep => {
                                    render_run_sweep(ui, state, pal);
                                }
                                BenchmarksSectionTab::HistoryCompare => {
                                    render_history_compare(ui, state, pal, actions);
                                }
                                BenchmarksSectionTab::Agentic => {
                                    render_agentic(ui, state, pal, picker);
                                }
                            }
                        });
                });
        });

    // Centered viewport-responsive modals (Plan Preview, Run Detail, and Promote).
    render_plan_preview_modal(ctx, state, pal, actions);
    render_run_detail_modal(ctx, state, pal, actions);
    render_promote_modal(ctx, state, pal, actions);
}

fn render_benchmarks_footer(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let avail = ui.available_size();
    ui.allocate_ui_with_layout(avail, Layout::left_to_right(Align::Center), |ui| {
        match state.benchmarks.section {
            BenchmarksSectionTab::RunSweep => {
                let (status_line, tone) = if state.benchmarks.running {
                    let s = state
                        .benchmarks
                        .live_progress
                        .as_ref()
                        .map(|p| {
                            format!(
                                "Candidate {}/{} ({}) · {}/{} trials · {}",
                                p.candidate_index,
                                p.candidate_total,
                                p.candidate_label,
                                p.completed_trials,
                                p.estimated_trials,
                                p.stage
                            )
                        })
                        .unwrap_or_else(|| "Benchmark running in background…".into());
                    (s, pal.text_secondary)
                } else if let Some(prev) = &state.benchmarks.preview {
                    if prev.preflight.ok {
                        (
                            format!(
                                "Plan ready: {} candidate(s) · {} trial(s) · preflight passed",
                                prev.plan.candidates.len(),
                                prev.plan.estimated_trials
                            ),
                            pal.running,
                        )
                    } else {
                        (
                            "Preflight blocked — review preflight checklist before starting."
                                .into(),
                            pal.error,
                        )
                    }
                } else {
                    (
                        "Preview a plan to verify preflight exclusivity before running.".into(),
                        pal.text_muted,
                    )
                };

                // Reserve right-side space for action buttons so long status text truncates cleanly.
                let reserve = if state.benchmarks.running {
                    132.0
                } else {
                    290.0
                };
                let left_w = (ui.available_width() - reserve).max(80.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(left_w, ui.available_height()),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&status_line).color(tone).size(12.0))
                                .truncate(),
                        )
                        .on_hover_text(&status_line);
                    },
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if state.benchmarks.running {
                        if widgets::action_button(
                            ui,
                            Icon::Stop,
                            "Cancel Run",
                            ButtonTone::Danger,
                            true,
                            pal,
                        )
                        .clicked()
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::CancelBenchmark));
                        }
                    } else {
                        let can_run = state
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
                            let spec = prev.spec.clone();
                            state.benchmarks.plan_modal_open = false;
                            actions.push(UiAction::Enqueue(WorkerCommand::StartBenchmark {
                                spec,
                                goal: state.benchmarks.rank_goal,
                            }));
                        }
                        if widgets::action_button(
                            ui,
                            Icon::Eye,
                            "Preview Plan",
                            ButtonTone::Default,
                            true,
                            pal,
                        )
                        .clicked()
                        {
                            match build_spec_from_ui(&state.benchmarks) {
                                Ok(spec) => {
                                    state.benchmarks.notice = None;
                                    actions.push(UiAction::Enqueue(
                                        WorkerCommand::PreviewBenchmark { spec },
                                    ));
                                }
                                Err(e) => {
                                    state.benchmarks.notice = Some((false, e));
                                }
                            }
                        }
                    }
                });
            }
            BenchmarksSectionTab::HistoryCompare => {
                let left_text = if state.benchmarks.runs.is_empty() {
                    "No saved benchmark runs yet.".to_owned()
                } else if let Some(cmp) = &state.benchmarks.compare_report {
                    format!(
                        "Comparing {} vs {} ({})",
                        cmp.baseline_run_id,
                        cmp.candidate_run_id,
                        if cmp.passed {
                            "within tolerance"
                        } else {
                            "regression flagged"
                        }
                    )
                } else {
                    format!(
                        "{} saved run(s) indexed under benchmarks/.",
                        state.benchmarks.runs.len()
                    )
                };
                let left_w = (ui.available_width() - 170.0).max(80.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(left_w, ui.available_height()),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&left_text).color(pal.text_muted).size(12.0),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&left_text);
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_cmp = !state.benchmarks.compare_baseline.trim().is_empty()
                        && !state.benchmarks.compare_candidate.trim().is_empty();
                    if widgets::action_button(
                        ui,
                        Icon::Benchmarks,
                        "Compare A vs B",
                        ButtonTone::Primary,
                        can_cmp,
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
            }
            BenchmarksSectionTab::Agentic => {
                let left_text = if let Some(prog) = &state.benchmarks.agentic_progress {
                    format!(
                        "Active agentic suite: {} · stage {}",
                        prog.run_id, prog.stage
                    )
                } else {
                    "Requires an active relay. Stages an isolated disposable Git workspace.".into()
                };
                let reserve = if state.benchmarks.running {
                    280.0
                } else {
                    190.0
                };
                let left_w = (ui.available_width() - reserve).max(80.0);
                ui.allocate_ui_with_layout(
                    egui::vec2(left_w, ui.available_height()),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&left_text).color(pal.text_muted).size(12.0),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&left_text);
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if state.benchmarks.running {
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
                    } else {
                        let can_start = !state.benchmarks.agentic_suite_path.trim().is_empty();
                        if widgets::action_button(
                            ui,
                            Icon::Play,
                            "Stage & Start Suite",
                            ButtonTone::Primary,
                            can_start,
                            pal,
                        )
                        .clicked()
                        {
                            let opts = AgenticRunOptions {
                                suite_path: PathBuf::from(
                                    state.benchmarks.agentic_suite_path.trim(),
                                ),
                                driver: state.benchmarks.agentic_driver,
                                keep_workspace: state.benchmarks.agentic_keep_workspace,
                                ..AgenticRunOptions::default()
                            };
                            actions.push(UiAction::Enqueue(WorkerCommand::StartAgenticBenchmark {
                                options: opts,
                            }));
                        }
                    }
                });
            }
        }
    });
}

fn render_run_sweep(ui: &mut Ui, state: &mut AppState, pal: &Palette) {
    // 1. Hardware & Discovery KPI Strip (matches Overview / Diagnostics card style).
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Host & Engine Capabilities")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let raw_supported = state
                    .benchmarks
                    .discovery
                    .as_ref()
                    .is_some_and(|d| d.backends.iter().any(|b| b.supports_raw_engine));
                let (lbl, col) = if state.benchmarks.discovery.is_none() {
                    ("Not probed", pal.stopped)
                } else if raw_supported {
                    ("Raw Engine Ready", pal.running)
                } else {
                    ("Lifecycle Only", pal.accent)
                };
                widgets::status_pill(ui, lbl, col, raw_supported, pal);
            });
        });
        ui.add_space(6.0);
        if let Some(disc) = &state.benchmarks.discovery {
            let gpu_val = disc
                .host
                .gpu_name
                .as_deref()
                .unwrap_or("CPU/RAM only")
                .to_owned();
            let vram_val = disc
                .host
                .gpu_vram_total_bytes
                .map(|b| format!("{:.0} MiB", b as f64 / (1024.0 * 1024.0)))
                .unwrap_or_else(|| "—".into());
            let rt_count: usize = disc
                .backends
                .iter()
                .filter_map(|b| b.raw_engine.as_ref())
                .map(|r| r.runtimes.len())
                .sum();
            let prof_count = disc.configured_profiles.len();
            ui.columns(4, |cols| {
                widgets::kpi_tile(&mut cols[0], "Accelerator", &gpu_val, pal.text_primary, pal);
                widgets::kpi_tile(&mut cols[1], "Total VRAM", &vram_val, pal.accent, pal);
                widgets::kpi_tile(
                    &mut cols[2],
                    "Engine Runtimes",
                    &rt_count.to_string(),
                    pal.running,
                    pal,
                );
                widgets::kpi_tile(
                    &mut cols[3],
                    "Profiles",
                    &prof_count.to_string(),
                    pal.text_primary,
                    pal,
                );
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "{} / {} · {} logical cores · driver {}",
                    disc.host.os,
                    disc.host.arch,
                    disc.host
                        .cpu_logical_cores
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "?".into()),
                    disc.host.gpu_driver.as_deref().unwrap_or("n/a")
                ))
                .color(pal.text_muted)
                .size(11.5),
            );
        } else {
            ui.label(
                RichText::new(
                    "Click Refresh in the header to probe host sensors, configured profiles, and backend runtimes.",
                )
                .color(pal.text_muted)
                .size(12.0),
            );
        }
    });

    // 2. Live Progress Telemetry Card (shown only while running).
    if state.benchmarks.running {
        ui.add_space(12.0);
        widgets::card(ui, pal, |ui| {
            widgets::header_row(ui, |ui| {
                ui.label(
                    RichText::new("Live Benchmark Progress")
                        .color(pal.text_primary)
                        .strong()
                        .size(14.5),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    widgets::status_pill(ui, "Active", pal.accent, true, pal);
                });
            });
            ui.add_space(6.0);
            if let Some(p) = &state.benchmarks.live_progress {
                let frac = if p.estimated_trials > 0 {
                    (p.completed_trials as f32 / p.estimated_trials as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                ui.columns(4, |cols| {
                    widgets::kpi_tile(
                        &mut cols[0],
                        "Trials",
                        &format!("{}/{}", p.completed_trials, p.estimated_trials),
                        pal.accent,
                        pal,
                    );
                    widgets::kpi_tile(
                        &mut cols[1],
                        "Candidate",
                        &format!("{}/{}", p.candidate_index, p.candidate_total),
                        pal.text_primary,
                        pal,
                    );
                    widgets::kpi_tile(
                        &mut cols[2],
                        "VRAM Used",
                        &p.vram_used_mib
                            .map(|v| format!("{v:.0} MiB"))
                            .unwrap_or_else(|| "—".into()),
                        pal.busy,
                        pal,
                    );
                    widgets::kpi_tile(
                        &mut cols[3],
                        "GPU Util",
                        &p.gpu_pct
                            .map(|u| format!("{u}%"))
                            .unwrap_or_else(|| "—".into()),
                        pal.running,
                        pal,
                    );
                });
                ui.add_space(8.0);
                ui.add(egui::ProgressBar::new(frac).show_percentage());
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("{}  ·  stage: {}", p.candidate_label, p.stage))
                        .monospace()
                        .color(pal.text_muted)
                        .size(11.5),
                );
            } else {
                ui.label(
                    RichText::new("Initializing benchmark session…")
                        .color(pal.text_muted)
                        .size(12.0),
                );
            }
        });
    }

    ui.add_space(12.0);

    // 3. Matrix Configuration Card (matches Settings's 2-column uppercase field_label + chip_tab style).
    let raw_available = state
        .benchmarks
        .discovery
        .as_ref()
        .is_some_and(|d| d.backends.iter().any(|b| b.supports_raw_engine));
    let configured_profiles: Vec<String> = state
        .benchmarks
        .discovery
        .as_ref()
        .map(|d| d.configured_profiles.clone())
        .unwrap_or_default();
    let discovered_runtimes: Vec<String> = state
        .benchmarks
        .discovery
        .as_ref()
        .map(|d| {
            d.backends
                .iter()
                .filter_map(|b| b.raw_engine.as_ref())
                .flat_map(|r| r.runtimes.iter().map(|rt| rt.id.clone()))
                .collect()
        })
        .unwrap_or_default();
    let discovered_models: Vec<String> = state
        .benchmarks
        .discovery
        .as_ref()
        .map(|d| {
            d.backends
                .iter()
                .filter_map(|b| b.raw_engine.as_ref())
                .flat_map(|r| r.models.iter().map(|m| m.id.clone()))
                .collect()
        })
        .unwrap_or_default();
    let sweepable_keys: Vec<String> = state
        .benchmarks
        .discovery
        .as_ref()
        .map(|d| {
            d.backends
                .iter()
                .filter_map(|b| b.raw_engine.as_ref())
                .flat_map(|r| r.sweepable_keys.iter().cloned())
                .collect()
        })
        .unwrap_or_default();

    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Benchmark Matrix")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Select a mode, execution engine, and optional parameter axes. Preview validates preflight before touching hardware.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(10.0);

        widgets::field_label(ui, "WORKFLOW MODE", pal);
        ui.horizontal_wrapped(|ui| {
            for (m, lbl) in [
                (BenchMode::Verify, "Verify Profiles"),
                (BenchMode::Sweep, "Parameter Sweep"),
                (BenchMode::Prefill, "Prefill Runtimes"),
                (BenchMode::Switch, "Profile Switch"),
            ] {
                if widgets::chip_tab(ui, lbl, state.benchmarks.mode == m, pal).clicked() {
                    state.benchmarks.mode = m;
                    if m == BenchMode::Prefill && raw_available {
                        state.benchmarks.engine = EngineMode::RawEngine;
                    } else if matches!(m, BenchMode::Verify | BenchMode::Switch) {
                        state.benchmarks.engine = EngineMode::BackendLifecycle;
                    }
                    state.benchmarks.preview = None;
                    state.benchmarks.plan_modal_open = false;
                }
            }
        });

        ui.add_space(10.0);
        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                widgets::field_label(ui, "EXECUTION ENGINE", pal);
                ui.horizontal_wrapped(|ui| {
                    if widgets::chip_tab(
                        ui,
                        "Backend Lifecycle",
                        state.benchmarks.engine == EngineMode::BackendLifecycle,
                        pal,
                    )
                    .clicked()
                    {
                        state.benchmarks.engine = EngineMode::BackendLifecycle;
                        state.benchmarks.preview = None;
                        state.benchmarks.plan_modal_open = false;
                    }
                    ui.add_enabled_ui(raw_available, |ui| {
                        if widgets::chip_tab(
                            ui,
                            "Raw Engine",
                            state.benchmarks.engine == EngineMode::RawEngine,
                            pal,
                        )
                        .clicked()
                        {
                            state.benchmarks.engine = EngineMode::RawEngine;
                            state.benchmarks.preview = None;
                            state.benchmarks.plan_modal_open = false;
                        }
                    });
                });
            });
            cols[1].vertical(|ui| {
                widgets::field_label(ui, "WORKLOAD SUITE", pal);
                ui.horizontal_wrapped(|ui| {
                    for (s, lbl) in [
                        (WorkloadSuite::Single, "Single"),
                        (WorkloadSuite::Quick, "Quick"),
                        (WorkloadSuite::Full, "Full"),
                        (WorkloadSuite::MultiTurnTrace, "Multi-Turn"),
                    ] {
                        if widgets::chip_tab(ui, lbl, state.benchmarks.suite == s, pal).clicked() {
                            state.benchmarks.suite = s;
                            state.benchmarks.preview = None;
                            state.benchmarks.plan_modal_open = false;
                        }
                    }
                });
            });
        });

        ui.add_space(12.0);
        ui.separator();
        ui.add_space(10.0);

        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                widgets::field_label(ui, "BASE PROFILE(S)", pal);
                ui.horizontal(|ui| {
                    let picker_w = if configured_profiles.is_empty() {
                        0.0
                    } else {
                        102.0
                    };
                    let input_w = (ui.available_width() - picker_w).clamp(90.0, 260.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.benchmarks.profiles_text)
                            .desired_width(input_w)
                            .hint_text("All configured (or comma-separated)"),
                    );
                    if !configured_profiles.is_empty() {
                        egui::ComboBox::from_id_salt("mr_bench_profile_quick")
                            .width(94.0)
                            .selected_text("Pick…")
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(false, "(all profiles)").clicked() {
                                    state.benchmarks.profiles_text.clear();
                                    state.benchmarks.preview = None;
                                    state.benchmarks.plan_modal_open = false;
                                }
                                for p in &configured_profiles {
                                    if ui.selectable_label(false, p).clicked() {
                                        state.benchmarks.profiles_text = p.clone();
                                        state.benchmarks.preview = None;
                                        state.benchmarks.plan_modal_open = false;
                                    }
                                }
                            });
                    }
                });
            });
            cols[1].vertical(|ui| {
                widgets::field_label(ui, "ROUNDS & OUTPUT TOKENS", pal);
                ui.horizontal(|ui| {
                    ui.add(egui::DragValue::new(&mut state.benchmarks.rounds).range(1..=10));
                    ui.label(RichText::new("round(s)").color(pal.text_muted).size(12.0));
                    ui.add_space(12.0);
                    ui.add(
                        egui::DragValue::new(&mut state.benchmarks.output_tokens)
                            .range(32..=4096)
                            .speed(32),
                    );
                    ui.label(RichText::new("tokens").color(pal.text_muted).size(12.0));
                });
            });
        });

        if state.benchmarks.engine == EngineMode::RawEngine {
            ui.add_space(10.0);
            ui.columns(2, |cols| {
                cols[0].vertical(|ui| {
                    widgets::field_label(ui, "ENGINE RUNTIME", pal);
                    egui::ComboBox::from_id_salt("mr_bench_runtime_combo")
                        .width(ui.available_width().min(320.0))
                        .selected_text(if state.benchmarks.selected_runtime.is_empty() {
                            "(auto / all for prefill)"
                        } else {
                            state.benchmarks.selected_runtime.as_str()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut state.benchmarks.selected_runtime,
                                String::new(),
                                "(auto / all for prefill)",
                            );
                            for rt in &discovered_runtimes {
                                ui.selectable_value(
                                    &mut state.benchmarks.selected_runtime,
                                    rt.clone(),
                                    rt,
                                );
                            }
                        });
                });
                cols[1].vertical(|ui| {
                    widgets::field_label(ui, "LOCAL MODEL", pal);
                    egui::ComboBox::from_id_salt("mr_bench_model_combo")
                        .width(ui.available_width().min(320.0))
                        .selected_text(if state.benchmarks.selected_model.is_empty() {
                            "(from base profile)"
                        } else {
                            state.benchmarks.selected_model.as_str()
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut state.benchmarks.selected_model,
                                String::new(),
                                "(from base profile)",
                            );
                            for m in &discovered_models {
                                ui.selectable_value(
                                    &mut state.benchmarks.selected_model,
                                    m.clone(),
                                    m,
                                );
                            }
                        });
                });
            });
        }

        if matches!(state.benchmarks.mode, BenchMode::Sweep) {
            ui.add_space(10.0);
            ui.columns(2, |cols| {
                cols[0].vertical(|ui| {
                    widgets::field_label(ui, "CONTEXT LENGTHS (OPTIONAL)", pal);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.benchmarks.contexts_text)
                            .desired_width(ui.available_width().min(320.0))
                            .hint_text("e.g. 131072, 196608, 262144"),
                    );
                });
                cols[1].vertical(|ui| {
                    widgets::field_label(ui, "PARALLEL SLOTS (OPTIONAL)", pal);
                    ui.add(
                        egui::TextEdit::singleline(&mut state.benchmarks.slots_text)
                            .desired_width(ui.available_width().min(320.0))
                            .hint_text("e.g. 1, 2"),
                    );
                });
            });

            ui.add_space(10.0);
            widgets::field_label(ui, "PARAMETER SWEEP AXES (ONE KEY=V1,V2 PER LINE)", pal);
            ui.add(
                egui::TextEdit::multiline(&mut state.benchmarks.axes_text)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .code_editor()
                    .hint_text("e.g. setting.key=false,true"),
            );
            if !sweepable_keys.is_empty() {
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new("Insert key:")
                            .color(pal.text_muted)
                            .size(11.0),
                    );
                    for k in sweepable_keys.iter().take(6) {
                        let short = k.rsplit('.').next().unwrap_or(k);
                        if widgets::action_button_sized(
                            ui,
                            Icon::Plus,
                            short,
                            ButtonTone::Subtle,
                            true,
                            None,
                            22.0,
                            pal,
                        )
                        .on_hover_text(k)
                        .clicked()
                        {
                            if !state.benchmarks.axes_text.is_empty()
                                && !state.benchmarks.axes_text.ends_with('\n')
                            {
                                state.benchmarks.axes_text.push('\n');
                            }
                            state.benchmarks.axes_text.push_str(&format!("{k}="));
                        }
                    }
                });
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
    // 1. Saved Benchmark Runs Table
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Saved Benchmark Runs")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                widgets::status_pill(
                    ui,
                    &format!("{} run(s)", state.benchmarks.runs.len()),
                    pal.text_secondary,
                    false,
                    pal,
                );
            });
        });
        ui.add_space(8.0);

        if state.benchmarks.runs.is_empty() {
            ui.label(
                RichText::new(
                    "No benchmark runs saved yet. Run a benchmark from Run & Sweep or via `modelrelay benchmark`.",
                )
                .color(pal.text_muted)
                .size(12.0),
            );
        } else {
            let runs = state.benchmarks.runs.clone();
            widgets::table_frame(ui, pal, |ui, full_w| {
                let weights = [0.35, 0.12, 0.10, 0.13, 0.30];
                widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                    let cols = widgets::table_column_widths(inner_w, 10.0, &weights);
                    for (idx, h) in ["Run ID", "Mode", "Runs", "State", "Actions"]
                        .iter()
                        .enumerate()
                    {
                        widgets::table_cell(ui, cols[idx], |ui| {
                            ui.label(RichText::new(*h).color(pal.text_muted).strong().size(12.0));
                        });
                    }
                });

                for (i, run) in runs.iter().enumerate() {
                    let selected = state.benchmarks.selected_run_id.as_deref() == Some(&run.run_id);
                    widgets::table_row_frame(
                        ui,
                        full_w,
                        false,
                        i % 2 == 1 || selected,
                        pal,
                        |ui, inner_w| {
                            let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                            widgets::table_cell_center(ui, cols[0], |ui| {
                                let label = if run.baseline_names.is_empty() {
                                    run.run_id.clone()
                                } else {
                                    format!("{} [{}]", run.run_id, run.baseline_names.join(","))
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&label)
                                            .monospace()
                                            .color(if selected {
                                                pal.accent
                                            } else {
                                                pal.text_primary
                                            })
                                            .size(11.5),
                                    )
                                    .truncate(),
                                )
                                .on_hover_text(&label);
                            });
                            widgets::table_cell_center(ui, cols[1], |ui| {
                                ui.label(
                                    RichText::new(format!("{:?}", run.mode))
                                        .color(pal.text_secondary)
                                        .size(11.5),
                                );
                            });
                            widgets::table_cell_center(ui, cols[2], |ui| {
                                ui.label(
                                    RichText::new(run.candidate_count.to_string())
                                        .monospace()
                                        .color(pal.text_secondary)
                                        .size(11.5),
                                );
                            });
                            widgets::table_cell_center(ui, cols[3], |ui| {
                                let (st, col) = if run.cancelled {
                                    ("Partial", pal.busy)
                                } else if run.completed {
                                    ("Done", pal.running)
                                } else {
                                    ("Incomplete", pal.error)
                                };
                                widgets::status_pill(ui, st, col, false, pal);
                            });
                            widgets::table_cell_right(ui, cols[4], |ui| {
                                if widgets::chip_tab(
                                    ui,
                                    "B",
                                    state.benchmarks.compare_candidate == run.run_id,
                                    pal,
                                )
                                .on_hover_text("Select as Candidate B for comparison")
                                .clicked()
                                {
                                    state.benchmarks.compare_candidate = run.run_id.clone();
                                }
                                if widgets::chip_tab(
                                    ui,
                                    "A",
                                    state.benchmarks.compare_baseline == run.run_id,
                                    pal,
                                )
                                .on_hover_text("Select as Baseline A for comparison")
                                .clicked()
                                {
                                    state.benchmarks.compare_baseline = run.run_id.clone();
                                }
                                if widgets::action_button_sized(
                                    ui,
                                    Icon::Eye,
                                    "Inspect",
                                    if selected {
                                        ButtonTone::Primary
                                    } else {
                                        ButtonTone::Default
                                    },
                                    true,
                                    None,
                                    24.0,
                                    pal,
                                )
                                .clicked()
                                {
                                    state.benchmarks.selected_run_id = Some(run.run_id.clone());
                                    if state
                                        .benchmarks
                                        .selected_summary
                                        .as_ref()
                                        .is_some_and(|s| s.run_id == run.run_id)
                                    {
                                        state.benchmarks.detail_modal_open = true;
                                        state.benchmarks.promote_preview = None;
                                    }
                                    actions.push(UiAction::Enqueue(
                                        WorkerCommand::LoadBenchmarkSummary {
                                            path: run.path.clone(),
                                        },
                                    ));
                                }
                            });
                        },
                    );
                }
            });
        }
    });

    // 2. Side-by-Side A/B Comparison Card
    ui.add_space(12.0);
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Side-by-Side A/B Comparison")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Pick two saved runs (or click A / B in the Saved Runs table above) and click Compare A vs B in the footer.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);
        let run_ids: Vec<String> = state
            .benchmarks
            .runs
            .iter()
            .map(|r| r.run_id.clone())
            .collect();
        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                widgets::field_label(ui, "BASELINE A", pal);
                egui::ComboBox::from_id_salt("mr_bench_cmp_base")
                    .width(ui.available_width().min(320.0))
                    .selected_text(if state.benchmarks.compare_baseline.is_empty() {
                        "Select baseline run…"
                    } else {
                        state.benchmarks.compare_baseline.as_str()
                    })
                    .show_ui(ui, |ui| {
                        for rid in &run_ids {
                            ui.selectable_value(
                                &mut state.benchmarks.compare_baseline,
                                rid.clone(),
                                rid,
                            );
                        }
                    });
            });
            cols[1].vertical(|ui| {
                widgets::field_label(ui, "CANDIDATE B", pal);
                egui::ComboBox::from_id_salt("mr_bench_cmp_cand")
                    .width(ui.available_width().min(320.0))
                    .selected_text(if state.benchmarks.compare_candidate.is_empty() {
                        "Select candidate run…"
                    } else {
                        state.benchmarks.compare_candidate.as_str()
                    })
                    .show_ui(ui, |ui| {
                        for rid in &run_ids {
                            ui.selectable_value(
                                &mut state.benchmarks.compare_candidate,
                                rid.clone(),
                                rid,
                            );
                        }
                    });
            });
        });

        if let Some(cmp) = &state.benchmarks.compare_report {
            ui.add_space(10.0);
            if !cmp.candidates.is_empty() {
                widgets::table_frame(ui, pal, |ui, full_w| {
                    let weights = [0.28, 0.14, 0.15, 0.15, 0.14, 0.14];
                    widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                        let cols = widgets::table_column_widths(inner_w, 10.0, &weights);
                        for (idx, h) in [
                            "Candidate",
                            "Load (s)",
                            "Prefill",
                            "Decode",
                            "Wall",
                            "Peak VRAM",
                        ]
                        .iter()
                        .enumerate()
                        {
                            widgets::table_cell(ui, cols[idx], |ui| {
                                ui.label(
                                    RichText::new(*h).color(pal.text_muted).strong().size(11.0),
                                );
                            });
                        }
                    });
                    for (i, row) in cmp.candidates.iter().enumerate() {
                        widgets::table_row_frame(
                            ui,
                            full_w,
                            false,
                            i % 2 == 1,
                            pal,
                            |ui, inner_w| {
                                let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                                widgets::table_cell_center(ui, cols[0], |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&row.label)
                                                .monospace()
                                                .color(pal.text_primary)
                                                .size(11.0),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(&row.label);
                                });
                                for (idx, (delta, higher_better)) in [
                                    (&row.load_s, false),
                                    (&row.prefill_tps, true),
                                    (&row.decode_tps, true),
                                    (&row.output_per_wall_s, true),
                                    (&row.peak_vram_mib, false),
                                ]
                                .into_iter()
                                .enumerate()
                                {
                                    widgets::table_cell_center(ui, cols[idx + 1], |ui| {
                                        render_delta_cell(ui, delta, higher_better, pal);
                                    });
                                }
                            },
                        );
                    }
                });
            }
            if !cmp.regressions.is_empty() {
                ui.add_space(8.0);
                error_callout(ui, &cmp.regressions.join("\n"), pal);
            }
        }
    });
}

fn render_delta_cell(ui: &mut Ui, d: &MetricDelta, higher_is_better: bool, pal: &Palette) {
    let (txt, col) = match (d.candidate, d.delta_pct) {
        (Some(c), Some(pct)) => {
            let improved = if higher_is_better {
                pct > 1.0
            } else {
                pct < -1.0
            };
            let regressed = if higher_is_better {
                pct < -1.0
            } else {
                pct > 1.0
            };
            let color = if improved {
                pal.running
            } else if regressed {
                pal.error
            } else {
                pal.text_secondary
            };
            (format!("{c:.1} ({pct:+.1}%)"), color)
        }
        (Some(c), None) => (format!("{c:.1}"), pal.text_secondary),
        _ => ("—".into(), pal.text_muted),
    };
    ui.label(RichText::new(txt).monospace().color(col).size(11.0));
}

fn render_agentic(ui: &mut Ui, state: &mut AppState, pal: &Palette, picker: &dyn FilePicker) {
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Declarative Agentic Benchmark Suite")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Stages an isolated disposable Git repository from `benchmark-suite.json`, installs project skills, records live relay diagnostics, and runs independent verification checks.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(10.0);

        widgets::field_label(ui, "SUITE DIRECTORY OR MANIFEST", pal);
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 108.0).max(160.0);
            ui.add(
                egui::TextEdit::singleline(&mut state.benchmarks.agentic_suite_path)
                    .desired_width(input_w)
                    .hint_text("Select a folder containing benchmark-suite.json"),
            );
            if widgets::action_button(ui, Icon::Folder, "Browse…", ButtonTone::Default, true, pal)
                .clicked()
                && let Some(dir) = picker.pick_folder("Select benchmark suite directory")
            {
                state.benchmarks.agentic_suite_path = dir.display().to_string();
            }
        });

        ui.add_space(10.0);
        widgets::field_label(ui, "EXECUTION DRIVER", pal);
        ui.horizontal_wrapped(|ui| {
            if widgets::chip_tab(
                ui,
                "Guided Host Session",
                state.benchmarks.agentic_driver == AgenticDriver::Guided,
                pal,
            )
            .on_hover_text(
                "Prints a copyable prompt and watches the external batch store until closed.",
            )
            .clicked()
            {
                state.benchmarks.agentic_driver = AgenticDriver::Guided;
            }
            if widgets::chip_tab(
                ui,
                "Unattended Agent CLI",
                state.benchmarks.agentic_driver == AgenticDriver::HeadlessCli,
                pal,
            )
            .on_hover_text("Runs the public agent CLI headlessly inside the disposable workspace.")
            .clicked()
            {
                state.benchmarks.agentic_driver = AgenticDriver::HeadlessCli;
            }
        });

        ui.add_space(8.0);
        ui.checkbox(
            &mut state.benchmarks.agentic_keep_workspace,
            "Keep disposable workspace after verification for manual inspection",
        );
    });

    if let Some(prog) = &state.benchmarks.agentic_progress {
        ui.add_space(12.0);
        widgets::card(ui, pal, |ui| {
            widgets::header_row(ui, |ui| {
                ui.label(
                    RichText::new("Staged Workspace & Prompt")
                        .color(pal.text_primary)
                        .strong()
                        .size(14.5),
                );
                ui.add_space(6.0);
                widgets::status_pill(ui, &prog.stage, pal.accent, true, pal);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::action_button(
                        ui,
                        Icon::Copy,
                        "Copy Prompt",
                        ButtonTone::Primary,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        ui.ctx().copy_text(prog.rendered_prompt.clone());
                    }
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("Workspace: {}", prog.workspace_dir.display()))
                    .monospace()
                    .color(pal.text_secondary)
                    .size(11.5),
            );
            ui.label(
                RichText::new(format!("Permit dir: {}", prog.permit_dir.display()))
                    .monospace()
                    .color(pal.text_muted)
                    .size(11.5),
            );
            ui.add_space(8.0);
            let mut prompt_view = prog.rendered_prompt.clone();
            ui.add(
                egui::TextEdit::multiline(&mut prompt_view)
                    .desired_rows(7)
                    .desired_width(f32::INFINITY)
                    .code_editor(),
            );
        });
    }
}

fn render_plan_preview_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    if !state.benchmarks.plan_modal_open {
        return;
    }
    let Some(prev) = state.benchmarks.preview.clone() else {
        state.benchmarks.plan_modal_open = false;
        return;
    };
    let tone = if prev.preflight.ok {
        ModalTone::Accent
    } else {
        ModalTone::Danger
    };
    let closed = widgets::modal_dialog(
        ctx,
        "mr_bench_plan_modal",
        ModalSize::Wide,
        tone,
        pal,
        |ui, layout, close| {
            widgets::modal_header(
                ui,
                "Plan Preview & Preflight Checklist",
                tone,
                pal,
                close,
                |ui| {
                    ui.add_space(6.0);
                    let (lbl, col) = if prev.preflight.ok {
                        ("Preflight OK", pal.running)
                    } else {
                        ("Blocked", pal.error)
                    };
                    widgets::status_pill(ui, lbl, col, false, pal);
                },
            );
            ui.label(
                RichText::new(format!(
                    "{} candidate(s) · {} estimated trial(s) · plan digest {}",
                    prev.plan.candidates.len(),
                    prev.plan.estimated_trials,
                    &prev.plan.plan_sha256[..16.min(prev.plan.plan_sha256.len())]
                ))
                .monospace()
                .color(pal.text_muted)
                .size(11.5),
            );
            ui.add_space(10.0);

            let max_h = layout.scroll_height(240.0, 180.0, 620.0);
            widgets::modal_scroll_body(ui, "mr_bench_plan_scroll", max_h, |ui| {
                for chk in &prev.preflight.checks {
                    ui.horizontal(|ui| {
                        widgets::status_pill(
                            ui,
                            if chk.ok { "OK" } else { "FAIL" },
                            if chk.ok { pal.running } else { pal.error },
                            false,
                            pal,
                        );
                        ui.add(
                            egui::Label::new(
                                RichText::new(&chk.detail)
                                    .color(if chk.ok {
                                        pal.text_secondary
                                    } else {
                                        pal.error
                                    })
                                    .size(12.0),
                            )
                            .wrap(),
                        );
                    });
                    ui.add_space(3.0);
                }

                ui.add_space(8.0);
                const MAX_VISIBLE_CANDIDATES: usize = 50;
                widgets::table_frame(ui, pal, |ui, full_w| {
                    let weights = [0.12, 0.44, 0.16, 0.10, 0.18];
                    widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                        let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                        for (idx, h) in ["ID", "Candidate", "Context", "Slots", "Runtime"]
                            .iter()
                            .enumerate()
                        {
                            widgets::table_cell(ui, cols[idx], |ui| {
                                ui.label(
                                    RichText::new(*h).color(pal.text_muted).strong().size(11.5),
                                );
                            });
                        }
                    });
                    for (i, c) in prev
                        .plan
                        .candidates
                        .iter()
                        .take(MAX_VISIBLE_CANDIDATES)
                        .enumerate()
                    {
                        widgets::table_row_frame(
                            ui,
                            full_w,
                            false,
                            i % 2 == 1,
                            pal,
                            |ui, inner_w| {
                                let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                                widgets::table_cell_center(ui, cols[0], |ui| {
                                    ui.label(
                                        RichText::new(&c.id)
                                            .monospace()
                                            .color(pal.text_muted)
                                            .size(11.5),
                                    );
                                });
                                widgets::table_cell(ui, cols[1], |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&c.label)
                                                .monospace()
                                                .color(pal.text_primary)
                                                .size(11.5),
                                        )
                                        .wrap(),
                                    );
                                });
                                widgets::table_cell_center(ui, cols[2], |ui| {
                                    ui.label(
                                        RichText::new(c.context.to_string())
                                            .monospace()
                                            .color(pal.text_secondary)
                                            .size(11.5),
                                    );
                                });
                                widgets::table_cell_center(ui, cols[3], |ui| {
                                    ui.label(
                                        RichText::new(c.max_parallel.to_string())
                                            .monospace()
                                            .color(pal.text_secondary)
                                            .size(11.5),
                                    );
                                });
                                widgets::table_cell(ui, cols[4], |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(
                                                c.runtime_id.as_deref().unwrap_or("lifecycle"),
                                            )
                                            .monospace()
                                            .color(pal.text_muted)
                                            .size(11.5),
                                        )
                                        .wrap(),
                                    );
                                });
                            },
                        );
                    }
                });
                if prev.plan.candidates.len() > MAX_VISIBLE_CANDIDATES {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Showing first {MAX_VISIBLE_CANDIDATES} of {} candidates.",
                            prev.plan.candidates.len()
                        ))
                        .color(pal.text_muted)
                        .size(11.5),
                    );
                }
            });

            widgets::modal_footer(
                ui,
                |ui| {
                    let (msg, col) = if prev.preflight.ok {
                        ("Preflight passed — ready to start.", pal.running)
                    } else {
                        ("Resolve preflight blockers before starting.", pal.error)
                    };
                    ui.label(RichText::new(msg).color(col).size(12.0));
                },
                |ui| {
                    let can_start = prev.preflight.ok && !state.benchmarks.running;
                    if widgets::action_button(
                        ui,
                        Icon::Play,
                        "Start Benchmark",
                        ButtonTone::Primary,
                        can_start,
                        pal,
                    )
                    .clicked()
                    {
                        *close = true;
                        actions.push(UiAction::Enqueue(WorkerCommand::StartBenchmark {
                            spec: prev.spec.clone(),
                            goal: state.benchmarks.rank_goal,
                        }));
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Close,
                        "Close",
                        ButtonTone::Default,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        *close = true;
                    }
                },
            );
        },
    );
    if closed {
        state.benchmarks.plan_modal_open = false;
    }
}

fn render_run_detail_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    if !state.benchmarks.detail_modal_open || state.benchmarks.promote_preview.is_some() {
        return;
    }
    let Some(mut summary) = state.benchmarks.selected_summary.clone() else {
        state.benchmarks.detail_modal_open = false;
        return;
    };
    classify_and_rank(
        &mut summary.candidates,
        &SpillPolicy::default(),
        state.benchmarks.rank_goal,
    );

    let closed = widgets::modal_dialog(
        ctx,
        "mr_bench_run_detail_modal",
        ModalSize::Wide,
        ModalTone::Default,
        pal,
        |ui, layout, close| {
            widgets::modal_header(
                ui,
                &format!("Run {}", summary.run_id),
                ModalTone::Default,
                pal,
                close,
                |ui| {
                    ui.add_space(6.0);
                    widgets::status_pill(
                        ui,
                        &format!("{:?} · {:.1}s", summary.mode, summary.duration_s),
                        pal.accent,
                        false,
                        pal,
                    );
                },
            );
            ui.add_space(8.0);

            let max_h = layout.scroll_height(240.0, 180.0, 620.0);
            widgets::modal_scroll_body(ui, "mr_bench_run_detail_scroll", max_h, |ui| {
                if !summary.candidates.is_empty() {
                    widgets::field_label(ui, "RANKING OBJECTIVE", pal);
                    ui.horizontal_wrapped(|ui| {
                        for (g, lbl) in [
                            (RankGoal::Balanced, "Balanced"),
                            (RankGoal::WallThroughput, "Wall Throughput"),
                            (RankGoal::Decode, "Decode"),
                            (RankGoal::Prefill, "Prefill"),
                            (RankGoal::LoadTime, "Load Time"),
                        ] {
                            if widgets::chip_tab(ui, lbl, state.benchmarks.rank_goal == g, pal)
                                .clicked()
                            {
                                state.benchmarks.rank_goal = g;
                            }
                        }
                    });
                    ui.add_space(8.0);

                    widgets::table_frame(ui, pal, |ui, full_w| {
                        let weights = [0.24, 0.13, 0.08, 0.09, 0.09, 0.09, 0.10, 0.18];
                        widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                            let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                            for (idx, (h, tip)) in [
                                ("Candidate", "Candidate configuration label"),
                                ("Status", "Spill & stability classification"),
                                ("Load", "Model load time in seconds"),
                                ("Prefill", "Median prompt prefill tokens/s"),
                                ("Decode", "Median decode tokens/s"),
                                ("Wall", "Median output tokens per wall second"),
                                ("Free", "Minimum free VRAM in MiB"),
                                ("Action", "Preview & promote winning candidate"),
                            ]
                            .iter()
                            .enumerate()
                            {
                                widgets::table_cell(ui, cols[idx], |ui| {
                                    ui.label(
                                        RichText::new(*h).color(pal.text_muted).strong().size(11.5),
                                    )
                                    .on_hover_text(*tip);
                                });
                            }
                        });
                        for (i, c) in summary.candidates.iter().enumerate() {
                            widgets::table_row_frame(
                                ui,
                                full_w,
                                false,
                                i % 2 == 1,
                                pal,
                                |ui, inner_w| {
                                    let cols =
                                        widgets::table_column_widths(inner_w, 12.0, &weights);
                                    let fmt = |v: Option<f64>| {
                                        v.map(|n| format!("{n:.1}")).unwrap_or_else(|| "—".into())
                                    };
                                    widgets::table_cell_center(ui, cols[0], |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&c.label)
                                                    .monospace()
                                                    .color(pal.text_primary)
                                                    .size(11.0),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(
                                            if c.status_reasons.is_empty() {
                                                c.label.clone()
                                            } else {
                                                format!(
                                                    "{}\n{}",
                                                    c.label,
                                                    c.status_reasons.join("; ")
                                                )
                                            },
                                        );
                                    });
                                    widgets::table_cell_center(ui, cols[1], |ui| {
                                        let (st_lbl, st_col) = match c.status {
                                            CandidateStatus::Pass => ("Pass", pal.running),
                                            CandidateStatus::SpillRisk => ("Spill Risk", pal.busy),
                                            CandidateStatus::Failed => ("Failed", pal.error),
                                        };
                                        widgets::status_pill(ui, st_lbl, st_col, false, pal);
                                    });
                                    widgets::table_cell_center(ui, cols[2], |ui| {
                                        ui.label(
                                            RichText::new(fmt(c
                                                .load_ms
                                                .map(|m| m as f64 / 1000.0)))
                                            .monospace()
                                            .color(pal.text_secondary)
                                            .size(11.5),
                                        );
                                    });
                                    widgets::table_cell_center(ui, cols[3], |ui| {
                                        ui.label(
                                            RichText::new(fmt(c.median_prefill_tps))
                                                .monospace()
                                                .color(pal.text_secondary)
                                                .size(11.5),
                                        );
                                    });
                                    widgets::table_cell_center(ui, cols[4], |ui| {
                                        ui.label(
                                            RichText::new(fmt(c.median_decode_tps))
                                                .monospace()
                                                .color(pal.text_primary)
                                                .size(11.5),
                                        );
                                    });
                                    widgets::table_cell_center(ui, cols[5], |ui| {
                                        ui.label(
                                            RichText::new(fmt(c.median_output_per_wall_s))
                                                .monospace()
                                                .color(pal.text_secondary)
                                                .size(11.5),
                                        );
                                    });
                                    widgets::table_cell_center(ui, cols[6], |ui| {
                                        ui.label(
                                            RichText::new(fmt(c.hardware.min_free_vram_mib))
                                                .monospace()
                                                .color(pal.text_secondary)
                                                .size(11.5),
                                        );
                                    });
                                    widgets::table_cell_right(ui, cols[7], |ui| {
                                        let promotable = c.status == CandidateStatus::Pass;
                                        if widgets::action_button_sized(
                                            ui,
                                            Icon::Update,
                                            "Promote",
                                            if promotable {
                                                ButtonTone::Primary
                                            } else {
                                                ButtonTone::Default
                                            },
                                            promotable,
                                            None,
                                            24.0,
                                            pal,
                                        )
                                        .clicked()
                                        {
                                            let target =
                                                c.base_profile.clone().unwrap_or_else(|| {
                                                    state.benchmarks.promote_target_profile.clone()
                                                });
                                            state.benchmarks.promote_target_profile =
                                                target.clone();
                                            state.benchmarks.promote_candidate_id =
                                                Some(c.id.clone());
                                            actions.push(UiAction::Enqueue(
                                                WorkerCommand::PlanBenchmarkPromote {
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
                                                },
                                            ));
                                        }
                                    });
                                },
                            );
                        }
                    });
                }

                if let Some(ag) = &summary.agentic {
                    if !summary.candidates.is_empty() {
                        ui.add_space(10.0);
                    }
                    ui.columns(4, |cols| {
                        widgets::kpi_tile(
                            &mut cols[0],
                            "Result",
                            if ag.passed { "PASS" } else { "FAIL" },
                            if ag.passed { pal.running } else { pal.error },
                            pal,
                        );
                        widgets::kpi_tile(
                            &mut cols[1],
                            "Duration",
                            &format!("{:.1}s", ag.duration_s),
                            pal.text_primary,
                            pal,
                        );
                        widgets::kpi_tile(
                            &mut cols[2],
                            "Commits",
                            &format!("+{}", ag.commits_added),
                            pal.accent,
                            pal,
                        );
                        widgets::kpi_tile(
                            &mut cols[3],
                            "Batch",
                            ag.batch_state.as_deref().unwrap_or("—"),
                            pal.text_secondary,
                            pal,
                        );
                    });
                }
            });

            widgets::modal_footer(
                ui,
                |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.benchmarks.baseline_name_input)
                            .desired_width(150.0)
                            .hint_text("baseline-name"),
                    );
                    if widgets::action_button_sized(
                        ui,
                        Icon::Plus,
                        "Tag Baseline",
                        ButtonTone::Default,
                        !state.benchmarks.baseline_name_input.trim().is_empty(),
                        None,
                        28.0,
                        pal,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::SetBenchmarkBaseline {
                            name: state.benchmarks.baseline_name_input.trim().to_owned(),
                            run_ref: summary.run_id.clone(),
                        }));
                    }
                },
                |ui| {
                    if widgets::action_button(
                        ui,
                        Icon::Close,
                        "Close",
                        ButtonTone::Default,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        *close = true;
                    }
                },
            );
        },
    );
    if closed {
        state.benchmarks.detail_modal_open = false;
    }
}

fn render_promote_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let Some(promote) = state.benchmarks.promote_preview.clone() else {
        return;
    };
    let configured_profiles: Vec<String> = state
        .benchmarks
        .discovery
        .as_ref()
        .map(|d| d.configured_profiles.clone())
        .unwrap_or_default();

    let closed = widgets::modal_dialog(
        ctx,
        "mr_bench_promote_modal",
        ModalSize::Medium,
        ModalTone::Accent,
        pal,
        |ui, layout, close| {
            widgets::modal_header(
                ui,
                "Promote Benchmark Winner",
                ModalTone::Accent,
                pal,
                close,
                |ui| {
                    ui.add_space(6.0);
                    widgets::status_pill(
                        ui,
                        if promote.is_noop {
                            "No changes"
                        } else {
                            "Transactional"
                        },
                        if promote.is_noop {
                            pal.text_muted
                        } else {
                            pal.running
                        },
                        false,
                        pal,
                    );
                },
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "Candidate `{}` -> profile `{}`",
                    promote.candidate_label, promote.target_profile
                ))
                .monospace()
                .color(pal.text_secondary)
                .size(12.0),
            );
            ui.add_space(8.0);

            let max_h = layout.scroll_height(240.0, 180.0, 560.0);
            widgets::modal_scroll_body(ui, "mr_bench_promote_scroll", max_h, |ui| {
                // Optional target profile & linked route limit overrides with Re-Preview.
                ui.columns(3, |cols| {
                    cols[0].vertical(|ui| {
                        widgets::field_label(ui, "TARGET PROFILE", pal);
                        egui::ComboBox::from_id_salt("mr_promote_profile_pick")
                            .width(ui.available_width())
                            .selected_text(&state.benchmarks.promote_target_profile)
                            .show_ui(ui, |ui| {
                                for p in &configured_profiles {
                                    ui.selectable_value(
                                        &mut state.benchmarks.promote_target_profile,
                                        p.clone(),
                                        p,
                                    );
                                }
                            });
                    });
                    cols[1].vertical(|ui| {
                        widgets::field_label(ui, "ROUTE INPUT LIMIT", pal);
                        ui.add(
                            egui::TextEdit::singleline(&mut state.benchmarks.promote_input_limit)
                                .desired_width(ui.available_width())
                                .hint_text("(keep current)"),
                        );
                    });
                    cols[2].vertical(|ui| {
                        widgets::field_label(ui, "ROUTE OUTPUT CAP", pal);
                        ui.add(
                            egui::TextEdit::singleline(&mut state.benchmarks.promote_output_cap)
                                .desired_width(ui.available_width())
                                .hint_text("(keep current)"),
                        );
                    });
                });

                ui.add_space(8.0);
                for line in &promote.diff_summary {
                    ui.label(
                        RichText::new(format!("• {line}"))
                            .color(pal.text_primary)
                            .size(12.0),
                    );
                }

                if promote.previous_relay_json.is_some() || promote.proposed_relay_json.is_some() {
                    let counts = widgets::diff_counts(
                        promote.previous_relay_json.as_deref(),
                        promote.proposed_relay_json.as_deref(),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        widgets::field_label(ui, "RELAY.JSON DIFF", pal);
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("+{}", counts.added))
                                .monospace()
                                .color(pal.running)
                                .size(11.0),
                        );
                        ui.label(
                            RichText::new(format!("-{}", counts.removed))
                                .monospace()
                                .color(pal.error)
                                .size(11.0),
                        );
                    });
                    widgets::text_diff_view(
                        ui,
                        promote.previous_relay_json.as_deref(),
                        promote.proposed_relay_json.as_deref(),
                        pal,
                    );
                }

                for adv in &promote.advisories {
                    ui.add_space(8.0);
                    Frame::new()
                        .fill(pal.tint(pal.busy, 16))
                        .stroke(Stroke::new(1.0_f32, pal.busy))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new("Provider Sync Advisory")
                                    .strong()
                                    .color(pal.busy)
                                    .size(12.0),
                            );
                            ui.label(
                                RichText::new(&adv.message)
                                    .color(pal.text_secondary)
                                    .size(11.5),
                            );
                        });
                }
            });

            let can_apply = matches!(state.config_apply_mode(), ConfigApplyMode::DirectStopped)
                && !promote.is_noop;
            widgets::modal_footer(
                ui,
                |ui| {
                    let hint = if promote.is_noop {
                        "Configuration already matches this candidate."
                    } else if can_apply {
                        "Relay stopped · creates timestamped backup for 1-step rollback."
                    } else {
                        "Stop the relay first before promoting config changes."
                    };
                    ui.label(
                        RichText::new(hint)
                            .color(if can_apply { pal.text_muted } else { pal.busy })
                            .size(11.5),
                    );
                },
                |ui| {
                    if widgets::action_button(
                        ui,
                        Icon::Check,
                        "Confirm Backup & Promote",
                        ButtonTone::Primary,
                        can_apply,
                        pal,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::ApplyBenchmarkPromote {
                            run_ref: promote.run_id.clone(),
                            options: promote.options.clone(),
                        }));
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Refresh,
                        "Re-Preview",
                        ButtonTone::Default,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        let next_opts = PromoteOptions {
                            target_profile: state.benchmarks.promote_target_profile.clone(),
                            candidate_id: promote.options.candidate_id.clone(),
                            goal: promote.options.goal,
                            route_input_limit: parse_opt_u32(&state.benchmarks.promote_input_limit),
                            route_output_cap: parse_opt_u32(&state.benchmarks.promote_output_cap),
                            allow_spill_risk: promote.options.allow_spill_risk,
                        };
                        actions.push(UiAction::Enqueue(WorkerCommand::PlanBenchmarkPromote {
                            run_ref: promote.run_id.clone(),
                            options: next_opts,
                        }));
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Close,
                        "Cancel",
                        ButtonTone::Subtle,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        *close = true;
                    }
                },
            );
        },
    );

    if closed {
        state.benchmarks.promote_preview = None;
    }
}

fn error_callout(ui: &mut Ui, msg: &str, pal: &Palette) {
    Frame::new()
        .fill(pal.tint(pal.error, 14))
        .stroke(Stroke::new(1.0_f32, pal.error))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(msg).color(pal.error).size(12.0));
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

    let runtimes = if b.engine == EngineMode::RawEngine && !b.selected_runtime.trim().is_empty() {
        vec![b.selected_runtime.trim().to_owned()]
    } else {
        Vec::new()
    };
    let model = if b.engine == EngineMode::RawEngine && !b.selected_model.trim().is_empty() {
        Some(b.selected_model.trim().to_owned())
    } else {
        None
    };

    Ok(BenchSpec {
        mode: b.mode,
        engine: b.engine,
        profiles,
        runtimes,
        model,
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

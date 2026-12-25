//! Tab 4 — `Diagnostics`: live capture controls, inline offline report viewer
//! (`modelrelay-ops::diagnostics_report`), and read-only structured JSONL operator log
//! viewer (`modelrelay-ops::logs`).
use crate::{
    state::{AppState, RelaySnapshot, UiAction, WorkerCommand},
    theme::Palette,
};
use egui::{CornerRadius, Frame, Grid, Margin, RichText, Stroke, Ui};
use modelrelay_core::{control::Diagnostics as DiagOp, logging::LogLevel};
use modelrelay_ops::logs::LogQuery;
use modelrelay_tray_platform::FilePicker;

pub fn render_diagnostics(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    ui.heading("Diagnostics");
    ui.add_space(8.0);

    // 1. Live Capture Controls
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let diag_text = match &state.snapshot {
                RelaySnapshot::Running(s) if !s.diagnostics.is_empty() => s.diagnostics.as_str(),
                RelaySnapshot::Running(_) => "unavailable",
                _ => "relay not running",
            };
            ui.horizontal(|ui| {
                ui.label(RichText::new("Live Capture:").strong());
                ui.label(diag_text);
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(
                        state.can_start_diagnostics(),
                        egui::Button::new("Start Standard"),
                    )
                    .clicked()
                {
                    actions.push(UiAction::Diagnostics(DiagOp::Standard));
                }
                if ui
                    .add_enabled(
                        state.can_start_diagnostics(),
                        egui::Button::new("Start Detailed"),
                    )
                    .clicked()
                {
                    actions.push(UiAction::Diagnostics(DiagOp::Detailed));
                }
                if ui
                    .add_enabled(
                        state.can_stop_diagnostics(),
                        egui::Button::new("Stop Capture"),
                    )
                    .clicked()
                {
                    actions.push(UiAction::Diagnostics(DiagOp::Stop));
                }
                if ui
                    .add_enabled(state.can_export_diagnostics(), egui::Button::new("Export"))
                    .clicked()
                {
                    actions.push(UiAction::Diagnostics(DiagOp::Export));
                }
            });
        });

    ui.add_space(12.0);

    // 2. Inline Offline Diagnostics Report Viewer
    ui.horizontal(|ui| {
        ui.label(RichText::new("Offline Capture Report").strong().size(14.0));
        if ui.small_button("Open .jsonl…").clicked()
            && let Some(file) = picker.pick_file("Open diagnostics JSONL", "JSONL", &["jsonl"])
        {
            actions.push(UiAction::Enqueue(WorkerCommand::LoadDiagnosticsReport {
                path: Some(file),
            }));
        }
        if ui.small_button("Load Latest").clicked() {
            actions.push(UiAction::Enqueue(WorkerCommand::LoadDiagnosticsReport {
                path: None,
            }));
        }
    });
    ui.add_space(4.0);

    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(ref err) = state.diagnostics.report_error {
                ui.label(RichText::new(err).color(pal.error));
            } else if let Some(ref rep) = state.diagnostics.report {
                if let Some(ref p) = state.diagnostics.report_path {
                    ui.label(
                        RichText::new(format!("File: {}", p.display()))
                            .color(pal.text_muted)
                            .size(11.5),
                    );
                }
                ui.label(format!(
                    "Requests: {} (completed {}, canceled {}, incomplete {}) | Duration: {} | Detailed: {} | Sealed: {}",
                    rep.requests,
                    rep.completed,
                    rep.canceled,
                    rep.incomplete,
                    rep.duration_ms
                        .map(|ms| format!("{:.1}s", ms / 1000.0))
                        .unwrap_or_else(|| "-".into()),
                    rep.detailed,
                    rep.sealed
                ));
                ui.label(
                    RichText::new(format!(
                        "Lifecycle — startup: {} · transitions: {} · reloads: {} · reuse: {} · short switches: {}",
                        rep.lifecycle.startup,
                        rep.lifecycle.transition,
                        rep.lifecycle.reload,
                        rep.lifecycle.reuse,
                        rep.lifecycle.short_residency_switches
                    ))
                    .color(pal.text_muted)
                    .size(11.5),
                );
                if !rep.profiles.is_empty() {
                    ui.add_space(6.0);
                    Grid::new("diag_profiles_grid")
                        .num_columns(6)
                        .striped(true)
                        .spacing([12.0, 4.0])
                        .show(ui, |ui| {
                            for h in [
                                "Profile #",
                                "Context",
                                "Completed",
                                "Med TTFT (ms)",
                                "Med Gen (ms)",
                                "Med Gen tok/s",
                            ] {
                                ui.label(RichText::new(h).strong());
                            }
                            ui.end_row();
                            for p in &rep.profiles {
                                ui.label(p.profile.to_string());
                                ui.label(p.context.to_string());
                                ui.label(format!("{}/{}", p.completed, p.requests));
                                ui.label(opt_f64(p.median_ttft_ms));
                                ui.label(opt_f64(p.median_generation_ms));
                                ui.label(opt_f64(
                                    p.median_engine_generation_tps
                                        .or(p.median_estimated_generation_tps),
                                ));
                                ui.end_row();
                            }
                        });
                }
                if let Some(ref hw) = rep.hardware {
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(format!(
                            "Hardware ({} samples) — GPU util med/max: {}% / {}% | VRAM peak: {} / {} MiB | Power mean/max: {} / {} W | Temp max: {} C | CPU mean: {}%",
                            hw.samples,
                            opt_f64(hw.gpu_util_median_pct),
                            hw.gpu_util_max_pct
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| "-".into()),
                            opt_f64(hw.vram_peak_mib),
                            opt_f64(hw.vram_total_mib),
                            opt_f64(hw.power_mean_w),
                            opt_f64(hw.power_max_w),
                            hw.temp_max_c
                                .map(|v| v.to_string())
                                .unwrap_or_else(|| "-".into()),
                            opt_f64(hw.cpu_mean_pct),
                        ))
                        .size(11.5),
                    );
                }
            } else {
                ui.label(
                    RichText::new("No diagnostics JSONL capture loaded. Click 'Open .jsonl…' or export a live capture.")
                        .color(pal.text_muted),
                );
            }
        });

    ui.add_space(12.0);

    // 3. Read-Only Structured Operator Logs Viewer (`logs/operator-*.jsonl`)
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Structured Operator Logs (Read-Only)")
                .strong()
                .size(14.0),
        );
        if ui.small_button("Reload Logs").clicked() {
            actions.push(UiAction::Enqueue(WorkerCommand::LoadLogs {
                query: build_log_query(state),
            }));
        }
    });
    ui.add_space(4.0);

    ui.horizontal(|ui| {
        ui.label("Min level:");
        let cur_lbl = state
            .diagnostics
            .logs_level
            .map(LogLevel::as_str)
            .unwrap_or("all");
        egui::ComboBox::from_id_salt("diag_logs_level")
            .selected_text(cur_lbl)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut state.diagnostics.logs_level, None, "all");
                for lvl in [
                    LogLevel::Debug,
                    LogLevel::Info,
                    LogLevel::Warn,
                    LogLevel::Error,
                ] {
                    ui.selectable_value(&mut state.diagnostics.logs_level, Some(lvl), lvl.as_str());
                }
            });
        ui.label("Component:");
        ui.add(
            egui::TextEdit::singleline(&mut state.diagnostics.logs_component)
                .desired_width(110.0)
                .hint_text("operator"),
        );
        ui.label("Run:");
        ui.add(
            egui::TextEdit::singleline(&mut state.diagnostics.logs_run)
                .desired_width(120.0)
                .hint_text("optional run ID"),
        );
        if ui.small_button("Apply Filter").clicked() {
            actions.push(UiAction::Enqueue(WorkerCommand::LoadLogs {
                query: build_log_query(state),
            }));
        }
    });

    ui.add_space(4.0);
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(ref err) = state.diagnostics.logs_error {
                ui.label(RichText::new(err).color(pal.error));
            } else if let Some(ref logs) = state.diagnostics.logs_result {
                if let Some(ref f) = logs.file {
                    ui.label(
                        RichText::new(format!(
                            "Log: {f} ({} shown / {} matched / {} parsed, {} malformed skipped)",
                            logs.entries.len(),
                            logs.matched,
                            logs.total_parsed,
                            logs.malformed_lines
                        ))
                        .color(pal.text_muted)
                        .size(11.0),
                    );
                }
                if logs.entries.is_empty() {
                    ui.label(
                        RichText::new("No matching operator log entries.").color(pal.text_muted),
                    );
                } else {
                    Grid::new("diag_logs_grid")
                        .num_columns(5)
                        .striped(true)
                        .spacing([10.0, 4.0])
                        .show(ui, |ui| {
                            for h in ["UTC Time", "Level", "Component", "Event", "Reason / Detail"]
                            {
                                ui.label(RichText::new(h).strong());
                            }
                            ui.end_row();
                            for rec in &logs.entries {
                                let lvl_col = match rec.level {
                                    LogLevel::Error => pal.error,
                                    LogLevel::Warn => pal.pending,
                                    LogLevel::Info => pal.running,
                                    LogLevel::Debug => pal.text_muted,
                                };
                                ui.label(RichText::new(&rec.ts).size(11.0));
                                ui.label(
                                    RichText::new(rec.level.as_str().to_ascii_uppercase())
                                        .color(lvl_col)
                                        .strong()
                                        .size(11.0),
                                );
                                ui.label(RichText::new(&rec.component).size(11.5));
                                ui.label(RichText::new(&rec.event).size(11.5));
                                let info = match (&rec.reason, &rec.detail) {
                                    (Some(r), Some(d)) => format!("{r}: {d}"),
                                    (Some(r), None) => r.clone(),
                                    (None, Some(d)) => d.clone(),
                                    (None, None) => String::new(),
                                };
                                ui.label(RichText::new(info).size(11.0));
                                ui.end_row();
                            }
                        });
                }
            } else {
                ui.label(
                    RichText::new("Click 'Reload Logs' to inspect logs/operator-*.jsonl.")
                        .color(pal.text_muted),
                );
            }
        });
}

fn build_log_query(state: &AppState) -> LogQuery {
    LogQuery {
        tail: state.diagnostics.logs_tail,
        min_level: state.diagnostics.logs_level,
        component: (!state.diagnostics.logs_component.trim().is_empty())
            .then(|| state.diagnostics.logs_component.trim().to_owned()),
        run_id: (!state.diagnostics.logs_run.trim().is_empty())
            .then(|| state.diagnostics.logs_run.trim().to_owned()),
        file: None,
    }
}

fn opt_f64(v: Option<f64>) -> String {
    v.map(|x| format!("{x:.1}")).unwrap_or_else(|| "-".into())
}

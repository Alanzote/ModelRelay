//! Tab 4 — `Diagnostics`: two full-width icon underline sub-tabs (`Capture & Report` and
//! `Operator Logs`) with content-free performance summaries and read-only log filtering.
use crate::{
    icons::Icon,
    state::{AppState, DiagnosticsSectionTab, RelaySnapshot, UiAction, WorkerCommand},
    theme::Palette,
    widgets::{self, ButtonTone},
};
use egui::{Align, Frame, Layout, Margin, RichText, Stroke, Ui};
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
    // 1. Pinned Top Header with underline sub-tabs (matching Settings & Benchmarks).
    egui::TopBottomPanel::top("mr_diagnostics_header")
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
                    RichText::new("Diagnostics")
                        .color(pal.text_primary)
                        .strong()
                        .size(18.0),
                );
            });
            ui.label(
                RichText::new(
                    "Record performance captures or inspect recent relay logs. Captures never include prompts or responses.",
                )
                .color(pal.text_muted)
                .size(12.0),
            );
            ui.add_space(10.0);

            // Sub-tab underline bar
            ui.horizontal(|ui| {
                if widgets::underline_tab(
                    ui,
                    Icon::Diagnostics,
                    DiagnosticsSectionTab::CaptureReport.label(),
                    state.diagnostics.section == DiagnosticsSectionTab::CaptureReport,
                    pal,
                )
                .clicked()
                {
                    state.diagnostics.section = DiagnosticsSectionTab::CaptureReport;
                }
                if widgets::underline_tab(
                    ui,
                    Icon::Terminal,
                    DiagnosticsSectionTab::OperatorLogs.label(),
                    state.diagnostics.section == DiagnosticsSectionTab::OperatorLogs,
                    pal,
                )
                .clicked()
                {
                    state.diagnostics.section = DiagnosticsSectionTab::OperatorLogs;
                    if state.diagnostics.logs_result.is_none() {
                        actions.push(UiAction::Enqueue(WorkerCommand::LoadLogs {
                            query: build_log_query(state),
                        }));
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

    // 2. Scrollable Middle Content Canvas.
    egui::CentralPanel::default()
        .frame(Frame::new().fill(pal.bg_canvas))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("mr_diagnostics_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    Frame::new()
                        .inner_margin(Margin {
                            left: 20,
                            right: 20,
                            top: 14,
                            bottom: 16,
                        })
                        .show(ui, |ui| match state.diagnostics.section {
                            DiagnosticsSectionTab::CaptureReport => {
                                render_capture_and_report(ui, state, pal, picker, actions);
                            }
                            DiagnosticsSectionTab::OperatorLogs => {
                                render_operator_logs(ui, state, pal, actions);
                            }
                        });
                });
        });
}

fn render_capture_and_report(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    // Live Capture Card
    widgets::card(ui, pal, |ui| {
        let (pill_label, pill_col, pill_dot, diag_detail) = match &state.snapshot {
            RelaySnapshot::Running(s) if !s.diagnostics.is_empty() => {
                let raw = s.diagnostics.trim();
                let lower = raw.to_ascii_lowercase();
                if lower.starts_with("recording detailed") {
                    ("Recording (detailed)", pal.accent, true, Some(raw))
                } else if lower.starts_with("recording") {
                    ("Recording (standard)", pal.accent, true, Some(raw))
                } else if lower == "off" || lower == "idle" {
                    ("Idle", pal.running, false, None)
                } else if lower.starts_with("exported") {
                    ("Exported", pal.running, false, Some(raw))
                } else if lower.starts_with("stopped") || lower.starts_with("sealed") {
                    ("Stopped", pal.text_secondary, false, Some(raw))
                } else if lower.starts_with("error") || lower.starts_with("failed") {
                    ("Capture issue", pal.error, false, Some(raw))
                } else {
                    ("Active", pal.accent, true, Some(raw))
                }
            }
            RelaySnapshot::Running(_) => ("Unavailable", pal.stopped, false, None),
            _ => ("Relay stopped", pal.stopped, false, None),
        };
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Live Performance Capture")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.0),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                widgets::status_pill(ui, pill_label, pill_col, pill_dot, pal);
            });
        });
        ui.label(
            RichText::new(
                "Measure request latency, token speed, profile switches, and hardware utilization while running.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        if let Some(detail) = diag_detail {
            ui.add_space(6.0);
            ui.label(
                RichText::new(detail)
                    .monospace()
                    .color(pal.text_secondary)
                    .size(11.5),
            );
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if widgets::action_button(
                ui,
                Icon::Play,
                "Start Standard",
                if state.can_start_diagnostics() {
                    ButtonTone::Primary
                } else {
                    ButtonTone::Default
                },
                state.can_start_diagnostics(),
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::Diagnostics(DiagOp::Standard));
            }
            if widgets::action_button(
                ui,
                Icon::Play,
                "Start Detailed",
                ButtonTone::Default,
                state.can_start_diagnostics(),
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::Diagnostics(DiagOp::Detailed));
            }
            if widgets::action_button(
                ui,
                Icon::Stop,
                "Stop Capture",
                ButtonTone::Default,
                state.can_stop_diagnostics(),
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::Diagnostics(DiagOp::Stop));
            }
            if widgets::action_button(
                ui,
                Icon::Export,
                "Export",
                ButtonTone::Default,
                state.can_export_diagnostics(),
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::Diagnostics(DiagOp::Export));
            }
        });
    });

    ui.add_space(12.0);

    // Offline Report Card
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Capture Summary Report")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.0),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::action_button(
                    ui,
                    Icon::Refresh,
                    "Load Latest",
                    ButtonTone::Default,
                    true,
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::LoadDiagnosticsReport {
                        path: None,
                    }));
                }
                if widgets::action_button(
                    ui,
                    Icon::Folder,
                    "Open .jsonl…",
                    ButtonTone::Default,
                    true,
                    pal,
                )
                .clicked()
                    && let Some(file) =
                        picker.pick_file("Open diagnostics JSONL", "JSONL", &["jsonl"])
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::LoadDiagnosticsReport {
                        path: Some(file),
                    }));
                }
            });
        });
        ui.label(
            RichText::new("Open an exported capture file to inspect timings and hardware metrics.")
                .color(pal.text_muted)
                .size(12.0),
        );

        ui.add_space(8.0);
        if let Some(ref err) = state.diagnostics.report_error {
            ui.label(RichText::new(err).color(pal.error));
        } else if let Some(ref rep) = state.diagnostics.report {
            if let Some(ref p) = state.diagnostics.report_path {
                ui.label(
                    RichText::new(format!("File: {}", p.display()))
                        .monospace()
                        .color(pal.text_muted)
                        .size(11.5),
                );
                ui.add_space(6.0);
            }
            ui.columns(4, |cols| {
                widgets::kpi_tile(
                    &mut cols[0],
                    "Completed",
                    &format!("{}/{}", rep.completed, rep.requests),
                    pal.running,
                    pal,
                );
                widgets::kpi_tile(
                    &mut cols[1],
                    "Duration",
                    &rep.duration_ms
                        .map(|ms| format!("{:.1}s", ms / 1000.0))
                        .unwrap_or_else(|| "-".into()),
                    pal.text_primary,
                    pal,
                );
                widgets::kpi_tile(
                    &mut cols[2],
                    "Transitions",
                    &rep.lifecycle.transition.to_string(),
                    pal.accent,
                    pal,
                );
                widgets::kpi_tile(
                    &mut cols[3],
                    "Canceled",
                    &rep.canceled.to_string(),
                    if rep.canceled > 0 {
                        pal.pending
                    } else {
                        pal.text_primary
                    },
                    pal,
                );
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!(
                    "Startup loads: {}  ·  Reloads: {}  ·  Reused: {}  ·  Quick switches: {}",
                    rep.lifecycle.startup,
                    rep.lifecycle.reload,
                    rep.lifecycle.reuse,
                    rep.lifecycle.short_residency_switches
                ))
                .color(pal.text_muted)
                .size(12.0),
            );
            if !rep.profiles.is_empty() {
                ui.add_space(8.0);
                widgets::table_frame(ui, pal, |ui, full_w| {
                    let weights = [0.14, 0.18, 0.17, 0.17, 0.17, 0.17];
                    widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                        let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                        for (idx, h) in [
                            "Profile #",
                            "Context",
                            "Completed",
                            "Med TTFT (ms)",
                            "Med Gen (ms)",
                            "Med Gen tok/s",
                        ]
                        .iter()
                        .enumerate()
                        {
                            widgets::table_cell(ui, cols[idx], |ui| {
                                ui.label(
                                    RichText::new(*h).color(pal.text_muted).strong().size(12.0),
                                );
                            });
                        }
                    });
                    for (row_idx, p) in rep.profiles.iter().enumerate() {
                        widgets::table_row_frame(
                            ui,
                            full_w,
                            false,
                            row_idx % 2 == 1,
                            pal,
                            |ui, inner_w| {
                                let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                                widgets::table_cell(ui, cols[0], |ui| {
                                    ui.label(
                                        RichText::new(p.profile.to_string()).monospace().size(12.5),
                                    );
                                });
                                widgets::table_cell(ui, cols[1], |ui| {
                                    ui.label(
                                        RichText::new(p.context.to_string()).monospace().size(12.5),
                                    );
                                });
                                widgets::table_cell(ui, cols[2], |ui| {
                                    ui.label(
                                        RichText::new(format!("{}/{}", p.completed, p.requests))
                                            .monospace()
                                            .size(12.5),
                                    );
                                });
                                widgets::table_cell(ui, cols[3], |ui| {
                                    ui.label(
                                        RichText::new(opt_f64(p.median_ttft_ms))
                                            .monospace()
                                            .size(12.5),
                                    );
                                });
                                widgets::table_cell(ui, cols[4], |ui| {
                                    ui.label(
                                        RichText::new(opt_f64(p.median_generation_ms))
                                            .monospace()
                                            .size(12.5),
                                    );
                                });
                                widgets::table_cell(ui, cols[5], |ui| {
                                    ui.label(
                                        RichText::new(opt_f64(
                                            p.median_engine_generation_tps
                                                .or(p.median_estimated_generation_tps),
                                        ))
                                        .monospace()
                                        .size(12.5),
                                    );
                                });
                            },
                        );
                    }
                });
            }
            if let Some(ref hw) = rep.hardware {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "Hardware ({} samples) — GPU med/max: {}% / {}%  ·  VRAM peak: {} / {} MiB  ·  Power mean/max: {} / {} W  ·  Temp max: {} C  ·  CPU mean: {}%",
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
                    .monospace()
                    .color(pal.text_secondary)
                    .size(11.5),
                );
            }
        } else {
            ui.label(
                RichText::new("No capture report loaded yet. Click Load Latest or Open .jsonl… to inspect a saved run.")
                    .color(pal.text_muted)
                    .size(12.5),
            );
        }
    });
}

fn render_operator_logs(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    widgets::card(ui, pal, |ui| {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Operator Logs")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.0),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, Icon::Refresh, "Reload logs", true, 28.0, pal).clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::LoadLogs {
                        query: build_log_query(state),
                    }));
                }
            });
        });
        ui.label(
            RichText::new("Recent lifecycle, scheduler, and error events recorded by ModelRelay.")
                .color(pal.text_muted)
                .size(12.0),
        );

        ui.add_space(8.0);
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
                        ui.selectable_value(
                            &mut state.diagnostics.logs_level,
                            Some(lvl),
                            lvl.as_str(),
                        );
                    }
                });
            ui.add_space(6.0);
            ui.label("Component:");
            ui.add(
                egui::TextEdit::singleline(&mut state.diagnostics.logs_component)
                    .desired_width(120.0)
                    .hint_text("all"),
            );
            ui.add_space(6.0);
            ui.label("Run ID:");
            ui.add(
                egui::TextEdit::singleline(&mut state.diagnostics.logs_run)
                    .desired_width(130.0)
                    .hint_text("optional"),
            );
            if widgets::action_button(ui, Icon::Search, "Filter", ButtonTone::Primary, true, pal)
                .clicked()
            {
                actions.push(UiAction::Enqueue(WorkerCommand::LoadLogs {
                    query: build_log_query(state),
                }));
            }
        });

        ui.add_space(8.0);
        if let Some(ref err) = state.diagnostics.logs_error {
            ui.label(RichText::new(err).color(pal.error));
        } else if let Some(ref logs) = state.diagnostics.logs_result {
            if let Some(ref f) = logs.file {
                ui.label(
                    RichText::new(format!(
                        "{f}  ·  showing {} of {} matching events",
                        logs.entries.len(),
                        logs.matched,
                    ))
                    .monospace()
                    .color(pal.text_muted)
                    .size(11.5),
                );
                ui.add_space(6.0);
            }
            if logs.entries.is_empty() {
                ui.label(
                    RichText::new("No matching log entries found.")
                        .color(pal.text_muted)
                        .size(12.5),
                );
            } else {
                widgets::table_frame(ui, pal, |ui, full_w| {
                    let weights = [0.22, 0.09, 0.14, 0.22, 0.33];
                    widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                        let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                        for (idx, h) in ["UTC Time", "Level", "Component", "Event", "Detail"]
                            .iter()
                            .enumerate()
                        {
                            widgets::table_cell(ui, cols[idx], |ui| {
                                ui.label(
                                    RichText::new(*h).color(pal.text_muted).strong().size(12.0),
                                );
                            });
                        }
                    });
                    for (row_idx, rec) in logs.entries.iter().enumerate() {
                        widgets::table_row_frame(
                            ui,
                            full_w,
                            false,
                            row_idx % 2 == 1,
                            pal,
                            |ui, inner_w| {
                                let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                                let lvl_col = match rec.level {
                                    LogLevel::Error => pal.error,
                                    LogLevel::Warn => pal.pending,
                                    LogLevel::Info => pal.running,
                                    LogLevel::Debug => pal.text_muted,
                                };
                                widgets::table_cell(ui, cols[0], |ui| {
                                    ui.label(RichText::new(&rec.ts).monospace().size(11.5));
                                });
                                widgets::table_cell(ui, cols[1], |ui| {
                                    ui.label(
                                        RichText::new(rec.level.as_str().to_ascii_uppercase())
                                            .monospace()
                                            .color(lvl_col)
                                            .strong()
                                            .size(11.5),
                                    );
                                });
                                widgets::table_cell(ui, cols[2], |ui| {
                                    ui.label(RichText::new(&rec.component).monospace().size(12.0));
                                });
                                widgets::table_cell(ui, cols[3], |ui| {
                                    ui.label(RichText::new(&rec.event).monospace().size(12.0));
                                });
                                let info = match (&rec.reason, &rec.detail) {
                                    (Some(r), Some(d)) => format!("{r}: {d}"),
                                    (Some(r), None) => r.clone(),
                                    (None, Some(d)) => d.clone(),
                                    (None, None) => String::new(),
                                };
                                widgets::table_cell(ui, cols[4], |ui| {
                                    ui.label(
                                        RichText::new(info).color(pal.text_secondary).size(12.0),
                                    );
                                });
                            },
                        );
                    }
                });
            }
        } else {
            ui.label(
                RichText::new("Click Refresh to load recent operator logs.")
                    .color(pal.text_muted)
                    .size(12.5),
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

//! Tab 1 — `Overview`: relay status summary, 4-tile KPI strip, routes & capacity table,
//! structured blocked details panel with content-free Copy, and header Doctor check.
use crate::{
    icons::Icon,
    state::{AppState, RelaySnapshot, UiAction},
    theme::Palette,
    widgets::{self, ButtonTone},
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, ProgressBar, RichText, Stroke, Ui};
use modelrelay_core::control;

pub fn render_overview(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    // View header: single-line title + actions row, full-width subtitle below (never overlaps).
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Overview")
                .color(pal.text_primary)
                .strong()
                .size(18.0),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::action_button(
                ui,
                Icon::Check,
                "Run Doctor",
                ButtonTone::Default,
                state.pending.is_none(),
                pal,
            )
            .on_hover_text("Check configuration, plugins, and local setup health")
            .clicked()
            {
                actions.push(UiAction::RunDoctor);
            }
            if let Some((ok, _)) = state.doctor_result {
                let chip = if ok { "Doctor OK" } else { "Doctor Issue" };
                let col = if ok { pal.running } else { pal.error };
                ui.add_space(4.0);
                widgets::status_pill(ui, chip, col, false, pal);
            }
        });
    });
    ui.label(
        RichText::new("Live relay status, active requests, and configured routes.")
            .color(pal.text_muted)
            .size(12.0),
    );
    if let Some((ok, ref msg)) = state.doctor_result {
        ui.add_space(4.0);
        ui.label(
            RichText::new(msg)
                .color(if ok { pal.running } else { pal.error })
                .size(12.0),
        );
    }

    ui.add_space(12.0);

    // Hero status card
    widgets::card(ui, pal, |ui| match &state.snapshot {
        RelaySnapshot::Checking => {
            ui.label(
                RichText::new("Checking relay status...")
                    .color(pal.text_muted)
                    .size(13.5),
            );
        }
        RelaySnapshot::Unconfigured => {
            ui.label(
                RichText::new("Welcome to ModelRelay")
                    .color(pal.text_primary)
                    .strong()
                    .size(15.5),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "ModelRelay needs a quick one-time setup to connect your backend and create starter profiles before you can start the relay.",
                )
                .color(pal.text_secondary)
                .size(13.0),
            );
            ui.add_space(10.0);
            if widgets::action_button(
                ui,
                Icon::Wand,
                "Start Initial Setup",
                ButtonTone::Primary,
                true,
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::OpenSetupWizard);
            }
        }
        RelaySnapshot::Stopped => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Relay is stopped")
                        .color(pal.text_primary)
                        .strong()
                        .size(15.0),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("127.0.0.1:{}", state.port))
                            .monospace()
                            .color(pal.text_muted)
                            .size(12.0),
                    );
                });
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Click Start in the top bar when you are ready to accept local requests. Starting checks that your backend is idle before serving.",
                )
                .color(pal.text_secondary)
                .size(12.5),
            );
        }
        RelaySnapshot::RecoveryRequired => {
            ui.label(
                RichText::new("Recovery required")
                    .color(pal.error)
                    .strong()
                    .size(15.0),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "The previous relay session ended unexpectedly. Make sure your backend is idle with no models busy, review Diagnostics → Operator Logs if needed, then click Recover & Start in the top bar.",
                )
                .color(pal.text_secondary)
                .size(12.5),
            );
        }
        RelaySnapshot::Unknown(err) => {
            ui.label(
                RichText::new(format!("Unable to verify relay status ({err:?})"))
                    .color(pal.error)
                    .strong()
                    .size(14.5),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Status updates automatically, or run `modelrelay status` from a terminal.",
                )
                .color(pal.text_muted)
                .size(12.5),
            );
        }
        RelaySnapshot::Running(s) => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Active Relay Session")
                        .color(pal.text_primary)
                        .strong()
                        .size(14.5),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} · PID {}", s.run_id, s.pid))
                            .monospace()
                            .color(pal.text_muted)
                            .size(11.5),
                    );
                });
            });

            ui.add_space(8.0);
            let remote = !s.backend.ip().is_loopback();
            let backend_mode = if remote {
                "Remote (unencrypted LAN/VPN)"
            } else if s.desktop_close {
                "Managed local app"
            } else {
                "External backend"
            };
            let backend_tip = if remote {
                "Backend traffic is unencrypted HTTP/WebSocket. Use only over a trusted LAN or private VPN."
            } else if s.desktop_close {
                "ModelRelay can launch and gracefully close this local backend app when idle."
            } else {
                "Your backend runs independently and stays open when ModelRelay stops."
            };

            ui.columns(3, |cols| {
                cols[0].label(RichText::new("LISTENER").color(pal.text_muted).size(10.5));
                cols[0].label(
                    RichText::new(format!("http://{}", s.listener))
                        .monospace()
                        .color(pal.text_primary)
                        .size(12.5),
                );

                cols[1].label(RichText::new("BACKEND").color(pal.text_muted).size(10.5));
                cols[1]
                    .label(
                        RichText::new(format!("{} ({backend_mode})", s.backend))
                            .monospace()
                            .color(if remote {
                                pal.pending
                            } else {
                                pal.text_primary
                            })
                            .size(12.5),
                    )
                    .on_hover_text(backend_tip);

                cols[2].label(
                    RichText::new("LAST PROFILE")
                        .color(pal.text_muted)
                        .size(10.5),
                );
                cols[2]
                    .label(
                        RichText::new(s.last_verified_profile.as_deref().unwrap_or("none"))
                            .monospace()
                            .color(pal.text_primary)
                            .size(12.5),
                    )
                    .on_hover_text("Most recent profile verified by ModelRelay");
            });

            ui.add_space(10.0);
            ui.columns(4, |cols| {
                widgets::kpi_tile(
                    &mut cols[0],
                    "Active",
                    &s.active.to_string(),
                    if s.active > 0 {
                        pal.accent
                    } else {
                        pal.text_primary
                    },
                    pal,
                );
                widgets::kpi_tile(
                    &mut cols[1],
                    "Queued",
                    &s.queued.to_string(),
                    if s.queued > 0 {
                        pal.pending
                    } else {
                        pal.text_primary
                    },
                    pal,
                );
                widgets::kpi_tile(
                    &mut cols[2],
                    "Draining",
                    if s.draining { "yes" } else { "no" },
                    if s.draining {
                        pal.pending
                    } else {
                        pal.text_primary
                    },
                    pal,
                );
                widgets::kpi_tile(
                    &mut cols[3],
                    "Quick Switches",
                    &s.short_residency_switches.to_string(),
                    if s.short_residency_switches > 0 {
                        pal.pending
                    } else {
                        pal.text_primary
                    },
                    pal,
                );
            });

            if let Some(p) = control::format_phase(
                s.phase,
                s.active_profile.as_deref(),
                s.load_progress,
                s.phase_chunks,
                s.phase_elapsed_ms,
                s.active,
            ) {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Activity:").color(pal.text_muted).size(12.5));
                    ui.label(RichText::new(p).color(pal.accent).size(12.5));
                });
                if s.phase == control::Phase::Loading
                    && let Some(pct) = s.load_progress
                {
                    ui.add_space(4.0);
                    ui.add(
                        ProgressBar::new((pct.min(100) as f32) / 100.0)
                            .desired_height(7.0)
                            .fill(pal.accent),
                    );
                }
            }

            if s.blocked {
                ui.add_space(10.0);
                let details =
                    control::format_blocked_details(s.blocked_reason, s.blocked_detail.as_deref());
                Frame::new()
                    .fill(pal.tint(pal.error, 16))
                    .stroke(Stroke::new(1.0, pal.error))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new("Action required")
                                .color(pal.error)
                                .strong()
                                .size(13.0),
                        );
                        ui.add_space(4.0);
                        ui.label(RichText::new(&details).color(pal.text_primary).size(12.5));
                        ui.add_space(8.0);
                        if widgets::action_button(
                            ui,
                            Icon::Copy,
                            "Copy details",
                            ButtonTone::Danger,
                            true,
                            pal,
                        )
                        .clicked()
                        {
                            ctx.copy_text(details.clone());
                        }
                    });
            }
        }
    });

    // Per-route capacity table from loaded operator config
    if let Some(ref loaded) = state.settings.loaded
        && !loaded.relay.routes.is_empty()
    {
        ui.add_space(12.0);
        widgets::card(ui, pal, |ui| {
            ui.label(
                RichText::new("Configured Routes & Capacity")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.label(
                RichText::new(
                    "Routes map incoming model names to hardware profiles and control context and concurrency limits.",
                )
                .color(pal.text_muted)
                .size(12.0),
            );
            ui.add_space(8.0);
            widgets::table_frame(ui, pal, |ui, full_w| {
                let weights = [0.20, 0.20, 0.14, 0.16, 0.15, 0.15];
                widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                    let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                    for (idx, hdr) in [
                        "Route",
                        "Profile",
                        "Max Parallel",
                        "Context",
                        "Input Limit",
                        "Output Cap",
                    ]
                    .iter()
                    .enumerate()
                    {
                        widgets::table_cell(ui, cols[idx], |ui| {
                            ui.label(
                                RichText::new(*hdr)
                                    .color(pal.text_muted)
                                    .strong()
                                    .size(12.0),
                            );
                        });
                    }
                });
                for (row_idx, route) in loaded.relay.routes.iter().enumerate() {
                    let prof = loaded.relay.profiles.iter().find(|p| p.id == route.profile);
                    widgets::table_row_frame(
                        ui,
                        full_w,
                        false,
                        row_idx % 2 == 1,
                        pal,
                        |ui, inner_w| {
                            let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                            widgets::table_cell(ui, cols[0], |ui| {
                                ui.label(RichText::new(&route.id).monospace().strong().size(12.5));
                            });
                            widgets::table_cell(ui, cols[1], |ui| {
                                ui.label(RichText::new(&route.profile).monospace().size(12.5));
                            });
                            widgets::table_cell(ui, cols[2], |ui| {
                                ui.label(
                                    RichText::new(
                                        prof.map(|p| p.max_parallel.to_string())
                                            .unwrap_or_else(|| "-".into()),
                                    )
                                    .monospace()
                                    .size(12.5),
                                );
                            });
                            widgets::table_cell(ui, cols[3], |ui| {
                                ui.label(
                                    RichText::new(
                                        prof.map(|p| p.context.to_string())
                                            .unwrap_or_else(|| "-".into()),
                                    )
                                    .monospace()
                                    .size(12.5),
                                );
                            });
                            widgets::table_cell(ui, cols[4], |ui| {
                                ui.label(
                                    RichText::new(
                                        route
                                            .input_limit
                                            .map(|v| v.to_string())
                                            .unwrap_or_else(|| "default".into()),
                                    )
                                    .monospace()
                                    .color(pal.text_secondary)
                                    .size(12.5),
                                );
                            });
                            widgets::table_cell(ui, cols[5], |ui| {
                                ui.label(
                                    RichText::new(route.output_cap.to_string())
                                        .monospace()
                                        .size(12.5),
                                );
                            });
                        },
                    );
                }
            });
        });
    }

    if let Some(ref err) = state.last_error {
        ui.add_space(10.0);
        ui.label(RichText::new(err).color(pal.error).size(12.5));
    } else if let Some(ref notice) = state.last_notice {
        ui.add_space(10.0);
        ui.label(RichText::new(notice).color(pal.text_muted).size(12.5));
    }
}

//! Tab 1 — `Overview`: verified status hero card, per-route capacity table,
//! structured `Blocked details` panel with content-free Copy, and offline Doctor check.
use crate::{
    state::{AppState, RelaySnapshot, UiAction},
    theme::Palette,
};
use egui::{CornerRadius, Frame, Grid, Margin, ProgressBar, RichText, Stroke, Ui};
use modelrelay_core::control;

pub fn render_overview(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    ui.heading("Overview");
    ui.add_space(8.0);

    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            match &state.snapshot {
                RelaySnapshot::Checking => {
                    ui.label("Inspecting verified relay state...");
                }
                RelaySnapshot::Unconfigured => {
                    ui.label(RichText::new("Initial setup required").strong().size(15.0));
                    ui.label(
                        "config/relay.json or config/pins.json is missing. Launch the guided wizard to review plugins, configure your backend, and write reviewed pins.",
                    );
                    ui.add_space(6.0);
                    if ui.button("Run Initial Setup Wizard…").clicked() {
                        actions.push(UiAction::OpenSetupWizard);
                    }
                }
                RelaySnapshot::Stopped => {
                    ui.label(RichText::new("Relay stopped").strong().size(15.0));
                    ui.label(
                        RichText::new(
                            "External backend residency is unknown until Start verifies an idle, empty backend.",
                        )
                        .color(pal.text_muted),
                    );
                    ui.label(format!("Configured listener port: 127.0.0.1:{}", state.port));
                }
                RelaySnapshot::RecoveryRequired => {
                    ui.label(
                        RichText::new("Recovery required")
                            .color(pal.error)
                            .strong()
                            .size(15.0),
                    );
                    ui.label(
                        "An operator run has no completion receipt under runs/. Inspect logs/operator-*.jsonl (or open Diagnostics → Operator Logs), ensure the backend is idle and empty, then click Recover & Start.",
                    );
                }
                RelaySnapshot::Unknown(err) => {
                    ui.label(
                        RichText::new(format!("Status unverified ({err:?})"))
                            .color(pal.error)
                            .strong(),
                    );
                    ui.label("Verify with `modelrelay status` using the same executable.");
                }
                RelaySnapshot::Running(s) => {
                    ui.label(
                        RichText::new(format!("Run {} (PID {})", s.run_id, s.pid))
                            .strong()
                            .size(14.5),
                    );
                    ui.add_space(4.0);
                    ui.label(format!("Listener: http://{}", s.listener));
                    let remote = !s.backend.ip().is_loopback();
                    ui.label(
                        RichText::new(format!(
                            "Backend: http://{} {}",
                            s.backend,
                            if remote {
                                "[remote backend (unencrypted) — trusted LAN/VPN only]"
                            } else if s.desktop_close {
                                "[owned desktop stops if idle]"
                            } else {
                                "[external backend stays open]"
                            }
                        ))
                        .color(if remote {
                            pal.pending
                        } else {
                            ui.visuals().text_color()
                        }),
                    );
                    ui.label(format!(
                        "Last verified profile: {} (current residency unknown)",
                        s.last_verified_profile.as_deref().unwrap_or("none")
                    ));
                    ui.label(format!(
                        "Active: {}  ·  Queued: {}  ·  Draining: {}  ·  Short residency switches: {}",
                        s.active, s.queued, s.draining, s.short_residency_switches
                    ));
                    if let Some(p) = control::format_phase(
                        s.phase,
                        s.active_profile.as_deref(),
                        s.load_progress,
                        s.phase_chunks,
                        s.phase_elapsed_ms,
                        s.active,
                    ) {
                        ui.add_space(4.0);
                        ui.label(format!("Activity: {p}"));
                        if s.phase == control::Phase::Loading
                            && let Some(pct) = s.load_progress
                        {
                            ui.add(
                                ProgressBar::new((pct.min(100) as f32) / 100.0)
                                    .desired_height(8.0),
                            );
                        }
                    }
                    if s.blocked {
                        ui.add_space(8.0);
                        let details = control::format_blocked_details(
                            s.blocked_reason,
                            s.blocked_detail.as_deref(),
                        );
                        Frame::new()
                            .stroke(Stroke::new(1.0, pal.error))
                            .corner_radius(CornerRadius::same(6))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(RichText::new(&details).color(pal.error));
                                ui.add_space(4.0);
                                if ui.button("Copy diagnostics summary").clicked() {
                                    ctx.copy_text(details.clone());
                                }
                            });
                    }
                }
            }
        });

    // Per-route capacity table from loaded operator config (augmented with live status if running).
    if let Some(ref loaded) = state.settings.loaded
        && !loaded.relay.routes.is_empty()
    {
        ui.add_space(12.0);
        ui.label(
            RichText::new("Configured Routes & Capacity")
                .strong()
                .size(14.0),
        );
        ui.add_space(4.0);
        Frame::new()
            .fill(pal.bg_card)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                Grid::new("overview_routes_grid")
                    .num_columns(6)
                    .striped(true)
                    .spacing([14.0, 6.0])
                    .show(ui, |ui| {
                        for hdr in [
                            "Route",
                            "Profile",
                            "Max Parallel",
                            "Context",
                            "Input Limit",
                            "Output Cap",
                        ] {
                            ui.label(RichText::new(hdr).strong());
                        }
                        ui.end_row();
                        for route in &loaded.relay.routes {
                            let prof = loaded.relay.profiles.iter().find(|p| p.id == route.profile);
                            ui.label(&route.id);
                            ui.label(&route.profile);
                            ui.label(
                                prof.map(|p| p.max_parallel.to_string())
                                    .unwrap_or_else(|| "-".into()),
                            );
                            ui.label(
                                prof.map(|p| p.context.to_string())
                                    .unwrap_or_else(|| "-".into()),
                            );
                            ui.label(
                                route
                                    .input_limit
                                    .map(|v| v.to_string())
                                    .unwrap_or_else(|| "default".into()),
                            );
                            ui.label(route.output_cap.to_string());
                            ui.end_row();
                        }
                    });
            });
    }

    if let Some(ref err) = state.last_error {
        ui.add_space(8.0);
        ui.label(RichText::new(err).color(pal.error));
    } else if let Some(ref notice) = state.last_notice {
        ui.add_space(8.0);
        ui.label(RichText::new(notice).color(pal.text_muted));
    }

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                state.pending.is_none(),
                egui::Button::new("Run Doctor Check"),
            )
            .clicked()
        {
            actions.push(UiAction::RunDoctor);
        }
        if let Some((ok, ref msg)) = state.doctor_result {
            ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
        }
    });
}

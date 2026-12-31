//! Tab 1 — `Overview`: unified `Relay Status` card (showing live values when running and `—`
//! when stopped), Host & GPU telemetry, configured routes table, recent operator activity feed,
//! and structured Doctor health report modal.
use crate::{
    icons::Icon,
    state::{AppState, DiagnosticsSectionTab, RelaySnapshot, UiAction, WorkerCommand},
    theme::Palette,
    widgets::{self, ButtonTone, ModalSize, ModalTone},
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, ProgressBar, RichText, Stroke, Ui};
use modelrelay_core::{
    DesktopVerifyMode,
    control::{self, Diagnostics as DiagOp},
    logging::LogLevel,
};
use modelrelay_ops::doctor::DoctorSeverity;

pub fn render_overview(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    // 1. View Header: title + Doctor controls (opens structured Doctor modal).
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
            .on_hover_text(
                "Run full configuration, plugin, desktop, login companion, and port checks",
            )
            .clicked()
            {
                actions.push(UiAction::RunDoctor);
            }
            if let Some((ok, _)) = state.doctor_result {
                let chip = if ok { "Doctor OK" } else { "Doctor Issue" };
                let col = if ok { pal.running } else { pal.error };
                ui.add_space(4.0);
                let resp = ui
                    .add(
                        egui::Button::new(RichText::new(chip).color(col).strong().size(11.5))
                            .fill(pal.tint(col, if pal.dark { 22 } else { 16 }))
                            .stroke(Stroke::new(1.0_f32, pal.tint(col, 95)))
                            .corner_radius(CornerRadius::same(3)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Click to view the full Doctor health report");
                if resp.clicked() && state.doctor_report.is_some() {
                    state.doctor_modal_open = true;
                }
            }
        });
    });
    ui.label(
        RichText::new("Relay status, hardware headroom, configured routes, and recent activity.")
            .color(pal.text_muted)
            .size(12.0),
    );

    ui.add_space(12.0);
    crate::views::updates::render_overview_banners(ui, state, pal, actions);

    // 2. Unified Relay Status Card
    render_relay_status_card(ctx, ui, state, pal, actions);

    if let RelaySnapshot::Running(s) = &state.snapshot
        && !s.available_presets.is_empty()
    {
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Active Preset");
            ui.add_enabled_ui(state.can_switch_preset(), |ui| {
                egui::ComboBox::from_id_salt("active_route_preset")
                    .selected_text(s.active_preset.as_deref().unwrap_or("Top-level routes"))
                    .show_ui(ui, |ui| {
                        for id in &s.available_presets {
                            if ui
                                .selectable_label(s.active_preset.as_ref() == Some(id), id)
                                .clicked()
                            {
                                actions.push(UiAction::SetPreset(Some(id.clone())));
                            }
                        }
                    });
                if ui.button("Reset").clicked() {
                    actions.push(UiAction::SetPreset(None));
                }
            });
            ui.label(format!(
                "Default  {}",
                s.default_preset.as_deref().unwrap_or("Top-level routes")
            ));
        });
        if let Some(message) = &state.preset_advisory {
            ui.label(RichText::new(message).color(pal.text_muted).size(12.0));
        }
    }

    // 3. Live Host & GPU Telemetry Card
    if state.host_info.is_some() || state.hw_sample.is_some() {
        ui.add_space(12.0);
        render_telemetry_card(ui, state, pal, actions);
    }

    // 4. Configured Routes & Capacity Table
    if let Some(ref loaded) = state.settings.loaded
        && !loaded.relay.routes.is_empty()
    {
        ui.add_space(12.0);
        let routes = match &state.snapshot {
            RelaySnapshot::Running(s) if s.active_preset.is_some() => loaded
                .relay
                .presets
                .iter()
                .find(|p| Some(&p.id) == s.active_preset.as_ref())
                .map(|p| &p.routes),
            _ => Some(&loaded.relay.routes),
        };
        if let Some(routes) = routes {
            render_routes_card(ui, loaded, routes, pal);
        }
    }

    // 5. Recent Operator Activity Mini-Feed
    ui.add_space(12.0);
    render_recent_activity_card(ui, state, pal, actions);

    if let Some(ref err) = state.last_error {
        ui.add_space(10.0);
        ui.label(RichText::new(err).color(pal.error).size(12.5));
    }

    // 6. Full Structured Doctor Health Report Modal
    render_doctor_modal(ctx, state, pal, actions);
}

fn render_relay_status_card(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    widgets::card(ui, pal, |ui| match &state.snapshot {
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
        _ => {
            let running = match &state.snapshot {
                RelaySnapshot::Running(s) => Some(s.as_ref()),
                _ => None,
            };

            // Determine cohesive supervision / mode pill for the header.
            let (mode_pill_lbl, mode_pill_col, mode_pill_tip) = if let Some(s) = running {
                if !s.backend.ip().is_loopback() {
                    (
                        "Remote LAN/VPN",
                        pal.pending,
                        "Backend traffic is unencrypted HTTP/WebSocket. Use only over a trusted LAN or private VPN.",
                    )
                } else if s.desktop_close {
                    (
                        "Managed Backend",
                        pal.accent,
                        "ModelRelay launched this local backend app and can stop it gracefully when idle.",
                    )
                } else {
                    (
                        "External Backend",
                        pal.text_secondary,
                        "Backend runs independently and stays open when ModelRelay stops.",
                    )
                }
            } else if let Some(ref loaded) = state.settings.loaded {
                if loaded.pins.allow_remote_backend {
                    (
                        "Remote LAN/VPN",
                        pal.pending,
                        "Configured for a non-loopback backend over a trusted LAN or private VPN.",
                    )
                } else if let Some(ref d) = loaded.pins.desktop {
                    match d.verify {
                        DesktopVerifyMode::Authenticode => (
                            "Managed · Authenticode",
                            pal.accent,
                            "Local backend app supervision enabled with Windows Authenticode verification.",
                        ),
                        DesktopVerifyMode::Sha256 => (
                            "Managed · SHA-256",
                            pal.accent,
                            "Local backend app supervision enabled with strict SHA-256 digest pinning.",
                        ),
                    }
                } else {
                    (
                        "External Backend",
                        pal.text_secondary,
                        "Attaches to an already-running backend and leaves it open on Stop.",
                    )
                }
            } else {
                ("Local Loopback", pal.text_muted, "Loopback relay proxy.")
            };

            // Header row: Relay Status + mode pill on left; run ID / PID (or configured port) on right.
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Relay Status")
                        .color(pal.text_primary)
                        .strong()
                        .size(14.5),
                );
                ui.add_space(6.0);
                widgets::status_pill(ui, mode_pill_lbl, mode_pill_col, false, pal);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let right_meta = match running {
                        Some(s) => format!("{} · PID {}", s.run_id, s.pid),
                        None => match &state.snapshot {
                            RelaySnapshot::Checking => "Checking…".to_owned(),
                            RelaySnapshot::RecoveryRequired => "Recovery required".to_owned(),
                            RelaySnapshot::Unknown(err) => format!("Unverified ({err:?})"),
                            _ => format!("127.0.0.1:{}", state.port),
                        },
                    };
                    let right_col = match &state.snapshot {
                        RelaySnapshot::RecoveryRequired | RelaySnapshot::Unknown(_) => pal.error,
                        _ => pal.text_muted,
                    };
                    ui.label(
                        RichText::new(right_meta)
                            .monospace()
                            .color(right_col)
                            .size(11.5),
                    );
                });
            });

            if matches!(state.snapshot, RelaySnapshot::RecoveryRequired) {
                ui.add_space(6.0);
                Frame::new()
                    .fill(pal.tint(pal.error, 16))
                    .stroke(Stroke::new(1.0_f32, pal.error))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(
                                "Previous relay session ended unexpectedly. Confirm your backend is idle, inspect Operator Logs if needed, then click Recover & Start in the top bar.",
                            )
                            .color(pal.text_primary)
                            .size(12.0),
                        );
                    });
            }

            ui.add_space(8.0);

            // Cohesive 3-column metadata strip (displays `—` when unavailable/stopped).
            let listener_val = running
                .map(|s| format!("http://{}", s.listener))
                .unwrap_or_else(|| "—".to_owned());
            let (backend_val, backend_col) = if let Some(s) = running {
                (
                    s.backend.to_string(),
                    if !s.backend.ip().is_loopback() {
                        pal.pending
                    } else {
                        pal.text_primary
                    },
                )
            } else if let Some(b) = state
                .settings
                .loaded
                .as_ref()
                .and_then(|l| l.relay.backends.first())
            {
                (format!("{} ({})", b.endpoint, b.plugin), pal.text_secondary)
            } else {
                ("—".to_owned(), pal.text_muted)
            };
            let resident_val = running
                .and_then(|s| {
                    s.active_profile
                        .as_deref()
                        .or(s.last_verified_profile.as_deref())
                })
                .unwrap_or("—");

            ui.columns(3, |cols| {
                cols[0].label(RichText::new("LISTENER").color(pal.text_muted).size(10.5));
                cols[0].label(
                    RichText::new(&listener_val)
                        .monospace()
                        .color(if running.is_some() {
                            pal.text_primary
                        } else {
                            pal.text_muted
                        })
                        .size(12.5),
                );

                cols[1].label(RichText::new("BACKEND").color(pal.text_muted).size(10.5));
                cols[1]
                    .label(
                        RichText::new(&backend_val)
                            .monospace()
                            .color(backend_col)
                            .size(12.5),
                    )
                    .on_hover_text(mode_pill_tip);

                cols[2].label(
                    RichText::new("RESIDENT PROFILE")
                        .color(pal.text_muted)
                        .size(10.5),
                );
                cols[2]
                    .label(
                        RichText::new(resident_val)
                            .monospace()
                            .color(if resident_val == "—" {
                                pal.text_muted
                            } else {
                                pal.text_primary
                            })
                            .size(12.5),
                    )
                    .on_hover_text("Active or most recently verified hardware profile");
            });

            ui.add_space(10.0);

            // 4 KPI tiles (uniformly display `—` when relay is not running).
            let (active_str, active_col) = match running {
                Some(s) => (
                    s.active.to_string(),
                    if s.active > 0 {
                        pal.accent
                    } else {
                        pal.text_primary
                    },
                ),
                None => ("—".to_owned(), pal.text_muted),
            };
            let (queued_str, queued_col) = match running {
                Some(s) => (
                    s.queued.to_string(),
                    if s.queued > 0 {
                        pal.pending
                    } else {
                        pal.text_primary
                    },
                ),
                None => ("—".to_owned(), pal.text_muted),
            };
            let (drain_str, drain_col) = match running {
                Some(s) => (
                    if s.draining { "yes" } else { "no" },
                    if s.draining {
                        pal.pending
                    } else {
                        pal.text_primary
                    },
                ),
                None => ("—", pal.text_muted),
            };
            let (switches_str, switches_col) = match running {
                Some(s) => (
                    s.short_residency_switches.to_string(),
                    if s.short_residency_switches > 0 {
                        pal.pending
                    } else {
                        pal.text_primary
                    },
                ),
                None => ("—".to_owned(), pal.text_muted),
            };

            ui.columns(4, |cols| {
                widgets::kpi_tile(&mut cols[0], "Active", &active_str, active_col, pal);
                widgets::kpi_tile(&mut cols[1], "Queued", &queued_str, queued_col, pal);
                widgets::kpi_tile(&mut cols[2], "Draining", drain_str, drain_col, pal);
                widgets::kpi_tile(
                    &mut cols[3],
                    "Quick Switches",
                    &switches_str,
                    switches_col,
                    pal,
                );
            });

            // Live activity bar (only when active phase / model load is running).
            if let Some(s) = running
                && let Some(p) = control::format_phase(
                    s.phase,
                    s.active_profile.as_deref(),
                    s.load_progress,
                    s.phase_chunks,
                    s.phase_elapsed_ms,
                    s.active,
                )
            {
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Activity:").color(pal.text_muted).size(12.0));
                    ui.label(RichText::new(p).color(pal.accent).size(12.0));
                });
                if s.phase == control::Phase::Loading
                    && let Some(pct) = s.load_progress
                {
                    ui.add_space(4.0);
                    ui.add(
                        ProgressBar::new((pct.min(100) as f32) / 100.0)
                            .desired_height(6.0)
                            .fill(pal.accent),
                    );
                }
            }

            // Compact Diagnostics Capture Bar (always present; buttons disabled when relay is stopped).
            ui.add_space(10.0);
            Frame::new()
                .fill(pal.bg_inset)
                .stroke(Stroke::new(1.0_f32, pal.border_soft))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (diag_lbl, diag_col) = match running {
                            Some(s) => {
                                let d_lower = s.diagnostics.to_ascii_lowercase();
                                if d_lower.contains("recording") {
                                    (format!("Diagnostics: {}", s.diagnostics), pal.running)
                                } else if d_lower.contains("exported") {
                                    ("Diagnostics: Exported".to_owned(), pal.accent)
                                } else if d_lower.contains("stopped") {
                                    ("Diagnostics: Stopped".to_owned(), pal.text_secondary)
                                } else {
                                    ("Diagnostics: Off".to_owned(), pal.text_secondary)
                                }
                            }
                            None => ("Diagnostics: Off".to_owned(), pal.text_muted),
                        };
                        ui.label(RichText::new(diag_lbl).color(diag_col).strong().size(11.5));

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let can_export = state.can_export_diagnostics();
                            let can_stop = state.can_stop_diagnostics();
                            let can_start = state.can_start_diagnostics();
                            if widgets::action_button(
                                ui,
                                Icon::Export,
                                "Export",
                                ButtonTone::Default,
                                can_export,
                                pal,
                            )
                            .clicked()
                            {
                                actions.push(UiAction::Diagnostics(DiagOp::Export));
                            }
                            if widgets::action_button(
                                ui,
                                Icon::Stop,
                                "Stop",
                                ButtonTone::Default,
                                can_stop,
                                pal,
                            )
                            .clicked()
                            {
                                actions.push(UiAction::Diagnostics(DiagOp::Stop));
                            }
                            if widgets::action_button(
                                ui,
                                Icon::Play,
                                "Detailed",
                                ButtonTone::Default,
                                can_start,
                                pal,
                            )
                            .on_hover_text("Start detailed diagnostics capture with GPU telemetry")
                            .clicked()
                            {
                                actions.push(UiAction::Diagnostics(DiagOp::Detailed));
                            }
                            if widgets::action_button(
                                ui,
                                Icon::Play,
                                "Standard",
                                ButtonTone::Default,
                                can_start,
                                pal,
                            )
                            .on_hover_text("Start standard request-timing diagnostics capture")
                            .clicked()
                            {
                                actions.push(UiAction::Diagnostics(DiagOp::Standard));
                            }
                        });
                    });
                });

            // Blocked action callout (if running & blocked)
            if let Some(s) = running
                && s.blocked
            {
                ui.add_space(10.0);
                let details =
                    control::format_blocked_details(s.blocked_reason, s.blocked_detail.as_deref());
                Frame::new()
                    .fill(pal.tint(pal.error, 16))
                    .stroke(Stroke::new(1.0_f32, pal.error))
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
}

fn render_telemetry_card(
    ui: &mut Ui,
    state: &AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Host & GPU Telemetry")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            if let Some(ref host) = state.host_info
                && let Some(ref gpu) = host.gpu_name
            {
                ui.add_space(6.0);
                let driver = host
                    .gpu_driver
                    .as_deref()
                    .map(|d| format!(" · driver {d}"))
                    .unwrap_or_default();
                widgets::status_pill(ui, &format!("{gpu}{driver}"), pal.accent, false, pal);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(
                    ui,
                    Icon::Refresh,
                    "Refresh hardware telemetry and activity",
                    true,
                    24.0,
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::LoadOverviewExtras));
                }
            });
        });

        let sample = state.hw_sample.as_ref();
        let host = state.host_info.as_ref();

        let vram_used_mib = sample
            .and_then(|s| s.gpu_memory_used_bytes)
            .map(|b| (b / (1024 * 1024)) as u32);
        let vram_total_mib = sample
            .and_then(|s| s.gpu_memory_total_bytes)
            .or_else(|| host.and_then(|h| h.gpu_vram_total_bytes))
            .map(|b| (b / (1024 * 1024)) as u32);

        if let (Some(used), Some(total)) = (vram_used_mib, vram_total_mib)
            && total > 0
        {
            let free = total.saturating_sub(used);
            let frac = (used as f32 / total as f32).clamp(0.0, 1.0);
            let bar_col = if free < 512 {
                pal.error
            } else if free < 1024 {
                pal.pending
            } else {
                pal.accent
            };
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("VRAM: {used} / {total} MiB ({:.0}%)", frac * 100.0))
                        .monospace()
                        .color(pal.text_primary)
                        .size(12.0),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let free_text = if free < 1024 {
                        format!("{free} MiB free (low headroom — spill risk)")
                    } else {
                        format!("{free} MiB free")
                    };
                    ui.label(
                        RichText::new(free_text)
                            .monospace()
                            .color(if free < 1024 { bar_col } else { pal.text_muted })
                            .size(11.5),
                    );
                });
            });
            ui.add_space(4.0);
            ui.add(ProgressBar::new(frac).desired_height(7.0).fill(bar_col));
        }

        ui.add_space(8.0);
        let gpu_util = sample
            .and_then(|s| s.gpu_pct)
            .map(|v| format!("{v}%"))
            .unwrap_or_else(|| "—".into());
        let temp_str = sample
            .and_then(|s| s.temperature_c)
            .map(|v| format!("{v}°C"))
            .unwrap_or_else(|| "—".into());
        let power_str = sample
            .and_then(|s| s.power_mw)
            .map(|mw| format!("{:.0} W", mw as f64 / 1000.0))
            .unwrap_or_else(|| "—".into());
        let ram_total_b = sample
            .and_then(|s| s.ram_total_bytes)
            .or_else(|| host.and_then(|h| h.ram_total_bytes));
        let ram_avail_b = sample.and_then(|s| s.ram_available_bytes);
        let ram_str = match (ram_total_b, ram_avail_b) {
            (Some(t), Some(a)) if t > 0 => {
                let used = t.saturating_sub(a);
                let gib = 1024.0 * 1024.0 * 1024.0;
                format!("{:.1} / {:.0} GiB", used as f64 / gib, t as f64 / gib)
            }
            (Some(t), None) if t > 0 => {
                format!("{:.0} GiB total", t as f64 / (1024.0 * 1024.0 * 1024.0))
            }
            _ => "—".into(),
        };

        ui.columns(4, |cols| {
            widgets::kpi_tile(&mut cols[0], "GPU Util", &gpu_util, pal.text_primary, pal);
            widgets::kpi_tile(
                &mut cols[1],
                "GPU Temp",
                &temp_str,
                if sample
                    .and_then(|s| s.temperature_c)
                    .is_some_and(|t| t >= 80)
                {
                    pal.pending
                } else {
                    pal.text_primary
                },
                pal,
            );
            widgets::kpi_tile(&mut cols[2], "GPU Power", &power_str, pal.text_primary, pal);
            widgets::kpi_tile(&mut cols[3], "System RAM", &ram_str, pal.text_primary, pal);
        });
    });
}

fn render_routes_card(
    ui: &mut Ui,
    loaded: &modelrelay_ops::config_mgr::LoadedOperatorConfig,
    routes: &[modelrelay_core::Route],
    pal: &Palette,
) {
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
            for (row_idx, route) in routes.iter().enumerate() {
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

fn render_recent_activity_card(
    ui: &mut Ui,
    state: &AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Recent Operator Activity")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::action_button(
                    ui,
                    Icon::ChevronRight,
                    "View all logs",
                    ButtonTone::Subtle,
                    true,
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::OpenDiagnosticsSection(
                        DiagnosticsSectionTab::OperatorLogs,
                    ));
                }
            });
        });

        if state.recent_logs.is_empty() {
            ui.label(
                RichText::new("No operator log events recorded yet.")
                    .color(pal.text_muted)
                    .size(12.0),
            );
        } else {
            ui.add_space(6.0);
            for (idx, entry) in state.recent_logs.iter().rev().take(5).enumerate() {
                if idx > 0 {
                    ui.add_space(4.0);
                }
                let (lvl_lbl, lvl_col) = match entry.level {
                    LogLevel::Error => ("ERROR", pal.error),
                    LogLevel::Warn => ("WARN ", pal.pending),
                    LogLevel::Info => ("INFO ", pal.accent),
                    LogLevel::Debug => ("DEBUG", pal.text_muted),
                };
                let short_ts = entry
                    .ts
                    .split('T')
                    .nth(1)
                    .map(|t| t.trim_end_matches('Z'))
                    .unwrap_or(&entry.ts);
                let mut job = egui::text::LayoutJob::default();
                let font = egui::FontId::monospace(11.0);
                job.append(
                    &format!("{short_ts} "),
                    0.0,
                    egui::TextFormat::simple(font.clone(), pal.text_muted),
                );
                job.append(
                    &format!("[{lvl_lbl}] "),
                    0.0,
                    egui::TextFormat::simple(font.clone(), lvl_col),
                );
                job.append(
                    &format!("{}:{} ", entry.component, entry.event),
                    0.0,
                    egui::TextFormat::simple(font.clone(), pal.text_primary),
                );
                if let Some(detail) = entry.detail.as_deref().or(entry.reason.as_deref()) {
                    job.append(
                        detail,
                        0.0,
                        egui::TextFormat::simple(font, pal.text_secondary),
                    );
                }
                ui.add(egui::Label::new(job).truncate());
            }
        }
    });
}

fn render_doctor_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    if !state.doctor_modal_open {
        return;
    }
    let Some(report) = state.doctor_report.clone() else {
        state.doctor_modal_open = false;
        return;
    };
    let tone = if report.overall_ok {
        ModalTone::Accent
    } else {
        ModalTone::Danger
    };
    let should_close = widgets::modal_dialog(
        ctx,
        "overview_doctor_modal",
        ModalSize::Medium,
        tone,
        pal,
        |ui, layout, close| {
            widgets::modal_header(ui, "Doctor Health Report", tone, pal, close, |ui| {
                ui.add_space(6.0);
                let (lbl, col) = if report.overall_ok {
                    ("PASS", pal.running)
                } else {
                    ("ISSUES FOUND", pal.error)
                };
                widgets::status_pill(ui, lbl, col, true, pal);
                ui.add_space(4.0);
                widgets::status_pill(
                    ui,
                    &format!("Port {}", report.port),
                    pal.text_secondary,
                    false,
                    pal,
                );
            });
            ui.add_space(6.0);

            let banner_col = if report.overall_ok {
                pal.running
            } else {
                pal.error
            };
            Frame::new()
                .fill(pal.tint(banner_col, 16))
                .stroke(Stroke::new(1.0_f32, pal.tint(banner_col, 90)))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(&report.headline)
                            .color(pal.text_primary)
                            .strong()
                            .size(12.5),
                    );
                });

            ui.add_space(8.0);
            let body_h = layout.scroll_height(230.0, 180.0, 420.0);
            widgets::modal_scroll_body(ui, "doctor_report_checks_scroll", body_h, |ui| {
                for (idx, chk) in report.checks.iter().enumerate() {
                    if idx > 0 {
                        ui.add_space(6.0);
                    }
                    let (tag, col) = match chk.status {
                        DoctorSeverity::Pass => ("PASS", pal.running),
                        DoctorSeverity::Warn => ("WARN", pal.pending),
                        DoctorSeverity::Fail => ("FAIL", pal.error),
                    };
                    Frame::new()
                        .fill(pal.bg_canvas)
                        .stroke(Stroke::new(1.0_f32, pal.border))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                widgets::status_pill(ui, tag, col, false, pal);
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new(&chk.name)
                                        .color(pal.text_primary)
                                        .strong()
                                        .size(12.5),
                                );
                            });
                            ui.add_space(3.0);
                            ui.label(
                                RichText::new(&chk.summary)
                                    .color(pal.text_secondary)
                                    .size(12.0),
                            );
                            if let Some(ref detail) = chk.detail {
                                ui.add_space(2.0);
                                ui.label(
                                    RichText::new(detail)
                                        .monospace()
                                        .color(pal.text_muted)
                                        .size(11.0),
                                );
                            }
                            if let Some(ref rem) = chk.remediation {
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(format!("Action: {rem}"))
                                        .color(if chk.status == DoctorSeverity::Fail {
                                            pal.error
                                        } else {
                                            pal.pending
                                        })
                                        .size(11.5),
                                );
                            }
                        });
                }
            });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if widgets::action_button(
                    ui,
                    Icon::Copy,
                    "Copy Report",
                    ButtonTone::Default,
                    true,
                    pal,
                )
                .clicked()
                {
                    ctx.copy_text(report.to_plain_text());
                    state.last_notice = Some("Copied Doctor report to clipboard.".into());
                }
                if widgets::action_button(
                    ui,
                    Icon::Refresh,
                    "Re-run",
                    ButtonTone::Default,
                    state.pending.is_none(),
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::RunDoctor);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::action_button(
                        ui,
                        Icon::Close,
                        "Close",
                        ButtonTone::Primary,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        *close = true;
                    }
                });
            });
        },
    );
    if should_close {
        state.doctor_modal_open = false;
    }
}

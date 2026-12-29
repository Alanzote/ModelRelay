//! Tab 1 — `Overview`: live relay control hero with 1-click diagnostics, GPU & host VRAM
//! telemetry, 4-tile clickable System Status strip, configured routes table, recent operator
//! activity feed, and full structured Doctor report modal.
use crate::{
    icons::Icon,
    state::{
        AppState, DiagnosticsSectionTab, RelaySnapshot, SettingsSectionTab, Tab, UiAction,
        WorkerCommand,
    },
    theme::Palette,
    widgets::{self, ButtonTone, ModalSize, ModalTone},
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, ProgressBar, RichText, Stroke, Ui};
use modelrelay_core::{
    CancelMode, DesktopVerifyMode,
    control::{self, Diagnostics as DiagOp},
    logging::LogLevel,
};
use modelrelay_ops::{
    autostart::{AutostartStatusKind, OsApprovalState},
    doctor::DoctorSeverity,
    plugins::PluginPinStatus,
};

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
                            .stroke(Stroke::new(1.0, pal.tint(col, 95)))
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
        RichText::new(
            "Live relay status, hardware headroom, integrations, recent activity, and configured routes.",
        )
        .color(pal.text_muted)
        .size(12.0),
    );

    ui.add_space(12.0);

    // 2. Hero Status Card
    render_hero_card(ctx, ui, state, pal, actions);

    // 3. Live Host & GPU Telemetry Card (when monitor info or samples are available)
    if state.host_info.is_some() || state.hw_sample.is_some() {
        ui.add_space(12.0);
        render_telemetry_card(ui, state, pal, actions);
    }

    // 4. 4-Tile Clickable System Status Strip
    ui.add_space(12.0);
    render_system_status_strip(ui, state, pal, actions);

    // 5. Configured Routes & Capacity Table
    if let Some(ref loaded) = state.settings.loaded
        && !loaded.relay.routes.is_empty()
    {
        ui.add_space(12.0);
        render_routes_card(ui, loaded, pal);
    }

    // 6. Recent Operator Activity Mini-Feed
    ui.add_space(12.0);
    render_recent_activity_card(ui, state, pal, actions);

    if let Some(ref err) = state.last_error {
        ui.add_space(10.0);
        ui.label(RichText::new(err).color(pal.error).size(12.5));
    } else if let Some(ref notice) = state.last_notice {
        ui.add_space(10.0);
        ui.label(RichText::new(notice).color(pal.text_muted).size(12.5));
    }

    // 7. Full Structured Doctor Health Report Modal
    render_doctor_modal(ctx, state, pal, actions);
}

fn render_hero_card(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let cancel_mode_lbl = match state
        .settings
        .loaded
        .as_ref()
        .map(|l| l.pins.cancel_mode)
        .unwrap_or(state.settings.cancel_mode)
    {
        CancelMode::Abort => "Cancel: Abort",
        CancelMode::Drain => "Cancel: Drain",
    };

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
                ui.add_space(6.0);
                widgets::status_pill(ui, cancel_mode_lbl, pal.text_secondary, false, pal);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("127.0.0.1:{}", state.port))
                            .monospace()
                            .color(pal.text_muted)
                            .size(12.0),
                    );
                });
            });
            ui.add_space(6.0);
            if let Some(ref loaded) = state.settings.loaded {
                let backend_str = loaded
                    .relay
                    .backends
                    .first()
                    .map(|b| format!("{} ({})", b.plugin, b.endpoint))
                    .unwrap_or_else(|| "none".into());
                let supervision_str = match &loaded.pins.desktop {
                    Some(d) => match d.verify {
                        DesktopVerifyMode::Authenticode => "Managed app (Authenticode)",
                        DesktopVerifyMode::Sha256 => "Managed app (SHA-256)",
                    },
                    None => "External backend",
                };
                ui.columns(3, |cols| {
                    cols[0].label(RichText::new("BACKEND").color(pal.text_muted).size(10.5));
                    cols[0].label(
                        RichText::new(&backend_str)
                            .monospace()
                            .color(pal.text_primary)
                            .size(12.0),
                    );
                    cols[1].label(
                        RichText::new("SUPERVISION")
                            .color(pal.text_muted)
                            .size(10.5),
                    );
                    cols[1].label(
                        RichText::new(supervision_str)
                            .color(pal.text_primary)
                            .size(12.0),
                    );
                    cols[2].label(RichText::new("PROFILES").color(pal.text_muted).size(10.5));
                    cols[2].label(
                        RichText::new(format!(
                            "{} profile(s) · {} route(s)",
                            loaded.relay.profiles.len(),
                            loaded.relay.routes.len()
                        ))
                        .color(pal.text_primary)
                        .size(12.0),
                    );
                });
                ui.add_space(10.0);
            }
            ui.horizontal_wrapped(|ui| {
                if widgets::action_button(
                    ui,
                    Icon::Play,
                    "Start Relay",
                    ButtonTone::Primary,
                    state.can_start(),
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::Start);
                }
                if widgets::action_button(
                    ui,
                    Icon::Benchmarks,
                    "Open Benchmarks",
                    ButtonTone::Default,
                    true,
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::OpenTab(Tab::Benchmarks));
                }
                if widgets::action_button(
                    ui,
                    Icon::Settings,
                    "Edit Settings",
                    ButtonTone::Default,
                    true,
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::OpenSettingsSection(
                        SettingsSectionTab::RelayProfiles,
                    ));
                }
            });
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
                    "The previous relay session ended unexpectedly. Verify your backend is idle with no models busy, inspect Operator Logs if needed, then click Recover & Start.",
                )
                .color(pal.text_secondary)
                .size(12.5),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if widgets::action_button(
                    ui,
                    Icon::Play,
                    "Recover & Start",
                    ButtonTone::Primary,
                    state.can_start(),
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::Start);
                }
                if widgets::action_button(
                    ui,
                    Icon::Diagnostics,
                    "View Operator Logs",
                    ButtonTone::Default,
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
                ui.add_space(6.0);
                widgets::status_pill(ui, cancel_mode_lbl, pal.accent, false, pal);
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

            // 1-click inline Diagnostics toggle bar
            ui.add_space(10.0);
            Frame::new()
                .fill(pal.bg_inset)
                .stroke(Stroke::new(1.0, pal.border_soft))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let d_lower = s.diagnostics.to_ascii_lowercase();
                        let (diag_lbl, diag_col) = if d_lower.contains("recording") {
                            (format!("Diagnostics: {}", s.diagnostics), pal.running)
                        } else if d_lower.contains("exported") {
                            ("Diagnostics: Exported".to_owned(), pal.accent)
                        } else if d_lower.contains("stopped") {
                            ("Diagnostics: Stopped".to_owned(), pal.text_secondary)
                        } else {
                            ("Diagnostics: Off".to_owned(), pal.text_secondary)
                        };
                        ui.label(RichText::new(diag_lbl).color(diag_col).strong().size(12.0));
                        ui.add_space(8.0);
                        if state.can_start_diagnostics() {
                            if widgets::action_button(
                                ui,
                                Icon::Play,
                                "Standard",
                                ButtonTone::Default,
                                true,
                                pal,
                            )
                            .clicked()
                            {
                                actions.push(UiAction::Diagnostics(DiagOp::Standard));
                            }
                            if widgets::action_button(
                                ui,
                                Icon::Play,
                                "Detailed (GPU)",
                                ButtonTone::Default,
                                true,
                                pal,
                            )
                            .clicked()
                            {
                                actions.push(UiAction::Diagnostics(DiagOp::Detailed));
                            }
                        }
                        if state.can_stop_diagnostics()
                            && widgets::action_button(
                                ui,
                                Icon::Stop,
                                "Stop Capture",
                                ButtonTone::Default,
                                true,
                                pal,
                            )
                            .clicked()
                        {
                            actions.push(UiAction::Diagnostics(DiagOp::Stop));
                        }
                        if state.can_export_diagnostics()
                            && widgets::action_button(
                                ui,
                                Icon::Export,
                                "Export",
                                ButtonTone::Default,
                                true,
                                pal,
                            )
                            .clicked()
                        {
                            actions.push(UiAction::Diagnostics(DiagOp::Export));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::action_button(
                                ui,
                                Icon::Diagnostics,
                                "Open Diagnostics",
                                ButtonTone::Subtle,
                                true,
                                pal,
                            )
                            .clicked()
                            {
                                actions.push(UiAction::OpenTab(Tab::Diagnostics));
                            }
                        });
                    });
                });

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

fn render_system_status_strip(
    ui: &mut Ui,
    state: &AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let plugins_total = state.settings.discovered_plugins.len();
    let plugins_ok = state
        .settings
        .discovered_plugins
        .iter()
        .filter(|p| p.status == PluginPinStatus::PinnedAndVerified)
        .count();
    let plugins_pending = plugins_total.saturating_sub(plugins_ok);
    let plugins_val = if plugins_total == 0 {
        "None scanned".to_owned()
    } else if plugins_pending == 0 {
        format!("{plugins_ok} approved")
    } else {
        format!("{plugins_ok}/{plugins_total} ({plugins_pending} pending)")
    };
    let plugins_col = if plugins_pending > 0 {
        pal.pending
    } else {
        pal.running
    };

    let int_val = if state.integration_statuses.is_empty() {
        "Configure in Settings".to_owned()
    } else {
        state
            .integration_statuses
            .iter()
            .take(2)
            .map(|(_, name, st)| {
                let short = name.split_whitespace().next().unwrap_or(name);
                format!("{short}: {st}")
            })
            .collect::<Vec<_>>()
            .join(" · ")
    };

    let proj = &state.projects_badge;
    let proj_val = if proj.total == 0 {
        "No managed projects".to_owned()
    } else if proj.active_batches > 0 {
        format!("{} proj · {} active batch", proj.total, proj.active_batches)
    } else if proj.updates > 0 {
        format!("{} proj · {} update(s)", proj.total, proj.updates)
    } else {
        format!("{} proj · up to date", proj.total)
    };
    let proj_col = if proj.active_batches > 0 || proj.drift_or_error > 0 {
        pal.pending
    } else if proj.total > 0 {
        pal.running
    } else {
        pal.text_secondary
    };

    let (login_val, login_col): (&'static str, egui::Color32) =
        match state.settings.autostart.preview.as_ref() {
            Some(prev) => match prev.status {
                AutostartStatusKind::Installed => match prev.approval {
                    OsApprovalState::DisabledByOs => ("Disabled in Windows", pal.pending),
                    _ => {
                        let mode = prev
                            .current_spec
                            .as_ref()
                            .map(|s| {
                                if s.start_relay {
                                    "Tray + auto-start"
                                } else {
                                    "Tray only"
                                }
                            })
                            .unwrap_or("Enabled");
                        (mode, pal.running)
                    }
                },
                AutostartStatusKind::NotInstalled => ("Not installed", pal.text_secondary),
                AutostartStatusKind::ConflictExternal | AutostartStatusKind::RemovedExternally => {
                    ("Needs attention", pal.pending)
                }
                AutostartStatusKind::UnsupportedPlatform => ("Unsupported OS", pal.text_muted),
            },
            None => ("Checking…", pal.text_muted),
        };

    ui.columns(4, |cols| {
        if status_jump_tile(&mut cols[0], "PLUGINS", &plugins_val, plugins_col, pal) {
            actions.push(UiAction::OpenSettingsSection(
                SettingsSectionTab::PluginsPins,
            ));
        }
        if status_jump_tile(
            &mut cols[1],
            "INTEGRATIONS",
            &int_val,
            pal.text_primary,
            pal,
        ) {
            actions.push(UiAction::OpenSettingsSection(
                SettingsSectionTab::Integrations,
            ));
        }
        if status_jump_tile(&mut cols[2], "PROJECTS & SKILLS", &proj_val, proj_col, pal) {
            actions.push(UiAction::OpenTab(Tab::Projects));
        }
        if status_jump_tile(&mut cols[3], "LOGIN COMPANION", login_val, login_col, pal) {
            actions.push(UiAction::OpenSettingsSection(
                SettingsSectionTab::BackendDesktop,
            ));
        }
    });
}

fn status_jump_tile(
    ui: &mut Ui,
    label: &str,
    value: &str,
    value_col: egui::Color32,
    pal: &Palette,
) -> bool {
    let resp = Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(label).color(pal.text_muted).size(10.0));
            ui.add_space(2.0);
            ui.add(
                egui::Label::new(RichText::new(value).color(value_col).strong().size(12.0))
                    .truncate(),
            );
        })
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.clicked()
}

fn render_routes_card(
    ui: &mut Ui,
    loaded: &modelrelay_ops::config_mgr::LoadedOperatorConfig,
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
                .stroke(Stroke::new(1.0, pal.tint(banner_col, 90)))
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
                        .stroke(Stroke::new(1.0, pal.border))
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

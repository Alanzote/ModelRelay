//! Borderless always-on-top `egui` tray popover view.
use crate::{
    state::{AppState, RelaySnapshot, Tab, UiAction},
    theme,
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, ProgressBar, RichText, Stroke, Ui};
use modelrelay_core::control::{self, Diagnostics as DiagOp};

pub const POPOVER_WIDTH: f32 = 316.0;
pub const POPOVER_ESTIMATED_HEIGHT: f32 = 430.0;

pub fn render_popover(ctx: &egui::Context, state: &AppState, dark: bool) -> Option<UiAction> {
    let mut action = None;
    let pal = theme::palette(dark);
    let summary = state.tray_summary();
    let pill_color = theme::state_color(summary.icon, dark);

    egui::CentralPanel::default()
        .frame(
            Frame::central_panel(&ctx.style())
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(8)),
        )
        .show(ctx, |ui| {
            // Header row: Brand badge, actual state pill, Refresh, Open Window.
            ui.horizontal(|ui| {
                ui.label(RichText::new("ModelRelay").strong().size(15.0));
                ui.add_space(4.0);
                ui.label(RichText::new("●").color(pill_color).size(12.0));
                ui.label(
                    RichText::new(short_pill_label(&summary.label))
                        .color(pill_color)
                        .strong()
                        .size(12.5),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .small_button("↗")
                        .on_hover_text("Open companion window")
                        .clicked()
                    {
                        action = Some(UiAction::OpenTab(Tab::Overview));
                    }
                    if ui
                        .add_enabled(state.pending.is_none(), egui::Button::new("↻").small())
                        .on_hover_text("Refresh verified status")
                        .clicked()
                    {
                        action = Some(UiAction::Refresh);
                    }
                });
            });

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(6.0);

            // Actual Verified Status Card.
            Frame::new()
                .fill(pal.bg_card)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    render_status_card(ui, state, &pal, &mut action);
                });

            if let Some(ref err) = state.last_error {
                ui.add_space(6.0);
                ui.label(RichText::new(err).color(pal.error).size(11.5));
            } else if let Some(ref notice) = state.last_notice {
                ui.add_space(6.0);
                ui.label(RichText::new(notice).color(pal.text_muted).size(11.5));
            }

            ui.add_space(8.0);

            // Primary relay controls (locked while pending).
            let start_label = if matches!(state.snapshot, RelaySnapshot::RecoveryRequired) {
                "Recover & Start"
            } else {
                "Start"
            };
            ui.columns(3, |cols| {
                if cols[0]
                    .add_enabled(
                        state.can_start(),
                        egui::Button::new(start_label)
                            .min_size(egui::vec2(cols[0].available_width(), 28.0)),
                    )
                    .clicked()
                {
                    action = Some(UiAction::Start);
                }
                if cols[1]
                    .add_enabled(
                        state.can_stop(),
                        egui::Button::new("Stop")
                            .min_size(egui::vec2(cols[1].available_width(), 28.0)),
                    )
                    .clicked()
                {
                    action = Some(UiAction::Stop);
                }
                if cols[2]
                    .add_enabled(
                        state.can_restart(),
                        egui::Button::new("Restart")
                            .min_size(egui::vec2(cols[2].available_width(), 28.0)),
                    )
                    .clicked()
                {
                    action = Some(UiAction::Restart);
                }
            });

            // Contextual Diagnostics Strip (running & not draining only).
            if let RelaySnapshot::Running(ref s) = state.snapshot
                && !s.draining
                && !s.diagnostics.is_empty()
            {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Diagnostics: {}", s.diagnostics))
                            .color(pal.text_muted)
                            .size(11.5),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.small_button("Open tab ↗").clicked() {
                            action = Some(UiAction::OpenTab(Tab::Diagnostics));
                        }
                    });
                });
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if state.can_start_diagnostics() {
                        if ui.small_button("Standard").clicked() {
                            action = Some(UiAction::Diagnostics(DiagOp::Standard));
                        }
                        if ui.small_button("Detailed").clicked() {
                            action = Some(UiAction::Diagnostics(DiagOp::Detailed));
                        }
                    }
                    if state.can_stop_diagnostics() && ui.small_button("Stop capture").clicked() {
                        action = Some(UiAction::Diagnostics(DiagOp::Stop));
                    }
                    if state.can_export_diagnostics() && ui.small_button("Export").clicked() {
                        action = Some(UiAction::Diagnostics(DiagOp::Export));
                    }
                });
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);

            // Navigation rows into the tabbed companion window.
            nav_row(ui, "Overview", None, &pal, &mut action, Tab::Overview);
            let badge_chip = state.projects_badge.summary_chip();
            nav_row(
                ui,
                "Projects",
                badge_chip.as_deref(),
                &pal,
                &mut action,
                Tab::Projects,
            );
            nav_row(ui, "Settings", None, &pal, &mut action, Tab::Settings);

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);

            // Footer: Quit tray (explicitly leaves relay running, disabled while mutating).
            if ui
                .add_enabled(
                    state.can_quit(),
                    egui::Button::new("Quit tray (leaves relay running)")
                        .frame(false)
                        .min_size(egui::vec2(ui.available_width(), 24.0)),
                )
                .clicked()
            {
                action = Some(UiAction::QuitTray);
            }
        });

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return Some(UiAction::ClosePopover);
    }

    action
}

fn short_pill_label(label: &str) -> &str {
    if label.starts_with("Busy") {
        "Busy"
    } else {
        label
    }
}

fn render_status_card(
    ui: &mut Ui,
    state: &AppState,
    pal: &theme::Palette,
    action: &mut Option<UiAction>,
) {
    match &state.snapshot {
        RelaySnapshot::Checking => {
            ui.label(RichText::new("Checking verified relay state...").color(pal.text_muted));
        }
        RelaySnapshot::Unconfigured => {
            ui.label(RichText::new("Initial setup required").strong());
            ui.label(
                RichText::new("config/relay.json or config/pins.json is missing.")
                    .color(pal.text_muted)
                    .size(11.5),
            );
            ui.add_space(4.0);
            if ui.button("Run Initial Setup…").clicked() {
                *action = Some(UiAction::OpenTab(Tab::Settings));
            }
        }
        RelaySnapshot::Stopped => {
            ui.label(
                RichText::new("Relay stopped · External backend residency unknown.")
                    .color(pal.text_muted)
                    .size(12.0),
            );
            ui.label(
                RichText::new(format!("Next start port: 127.0.0.1:{}", state.port))
                    .color(pal.text_muted)
                    .size(11.5),
            );
        }
        RelaySnapshot::RecoveryRequired => {
            ui.label(RichText::new("Recovery required").color(pal.error).strong());
            ui.label(
                RichText::new(
                    "An operator run ended without a receipt. Ensure the backend is idle and empty, then use Recover & Start.",
                )
                .size(11.5),
            );
            ui.add_space(4.0);
            if ui.button("Inspect & Recover…").clicked() {
                *action = Some(UiAction::OpenTab(Tab::Overview));
            }
        }
        RelaySnapshot::Unknown(err) => {
            ui.label(
                RichText::new(format!("Status unverified ({err:?})"))
                    .color(pal.error)
                    .strong(),
            );
            ui.label(
                RichText::new("Check modelrelay status with the same executable.")
                    .color(pal.text_muted)
                    .size(11.5),
            );
        }
        RelaySnapshot::Running(s) => {
            let backend_kind = if !s.backend.ip().is_loopback() {
                "(remote - unencrypted)"
            } else if s.desktop_close {
                "(owned desktop)"
            } else {
                "(external)"
            };
            ui.label(format!("Listener  {}", s.listener));
            ui.label(
                RichText::new(format!("Backend  {} {backend_kind}", s.backend)).color(
                    if !s.backend.ip().is_loopback() {
                        pal.pending
                    } else {
                        ui.visuals().text_color()
                    },
                ),
            );
            if s.blocked {
                ui.add_space(4.0);
                let reason = s
                    .blocked_reason
                    .map_or("Blocked (unspecified)", |r| r.label());
                ui.label(
                    RichText::new(format!("Blocked: {reason}"))
                        .color(pal.error)
                        .strong(),
                );
                if let Some(ref detail) = s.blocked_detail {
                    ui.label(
                        RichText::new(control::truncate_utf16(detail, 96))
                            .color(pal.error)
                            .size(11.5),
                    );
                }
                ui.add_space(4.0);
                if ui.button("Inspect & Recover…").clicked() {
                    *action = Some(UiAction::OpenTab(Tab::Overview));
                }
            } else {
                let phase = control::format_phase(
                    s.phase,
                    s.active_profile.as_deref(),
                    s.load_progress,
                    s.phase_chunks,
                    s.phase_elapsed_ms,
                    s.active,
                );
                if let Some(p) = phase {
                    ui.label(RichText::new(format!("Activity  {p}")).size(12.0));
                    if s.phase == control::Phase::Loading
                        && let Some(pct) = s.load_progress
                    {
                        ui.add(ProgressBar::new((pct.min(100) as f32) / 100.0).desired_height(6.0));
                    }
                }
                ui.label(
                    RichText::new(format!("Slots  {} active · {} queued", s.active, s.queued))
                        .color(pal.text_muted)
                        .size(11.5),
                );
                ui.label(
                    RichText::new(format!(
                        "Last verified: {}",
                        s.last_verified_profile.as_deref().unwrap_or("none")
                    ))
                    .color(pal.text_muted)
                    .size(11.5),
                );
                if s.short_residency_switches > 0 {
                    ui.label(
                        RichText::new(format!(
                            "Short residency switches: {}",
                            s.short_residency_switches
                        ))
                        .color(pal.pending)
                        .size(11.0),
                    );
                }
            }
        }
    }
}

fn nav_row(
    ui: &mut Ui,
    label: &str,
    chip: Option<&str>,
    pal: &theme::Palette,
    action: &mut Option<UiAction>,
    tab: Tab,
) {
    let text = match chip {
        Some(c) => format!("{label}   [{c}]"),
        None => label.to_owned(),
    };
    ui.horizontal(|ui| {
        if ui
            .add(
                egui::Button::new(text)
                    .frame(false)
                    .min_size(egui::vec2(ui.available_width() - 18.0, 22.0)),
            )
            .clicked()
        {
            *action = Some(UiAction::OpenTab(tab));
        }
        ui.label(RichText::new("›").color(pal.text_muted));
    });
}

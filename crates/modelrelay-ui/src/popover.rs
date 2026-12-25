//! Compact borderless always-on-top `egui` tray popover view (Terminal OLED).
use crate::{
    icons::Icon,
    state::{AppState, RelaySnapshot, Tab, UiAction},
    theme,
    widgets::{self, ButtonTone},
};
use egui::{
    Align, CornerRadius, Frame, Id, LayerId, Layout, Margin, Order, ProgressBar, RichText, Stroke,
    StrokeKind, Ui,
};
use modelrelay_core::control::{self, Diagnostics as DiagOp};

pub const POPOVER_WIDTH: f32 = 300.0;
pub const POPOVER_ESTIMATED_HEIGHT: f32 = 340.0;
pub const POPOVER_MIN_HEIGHT: f32 = 260.0;
pub const POPOVER_MAX_HEIGHT: f32 = 620.0;

pub struct PopoverOutput {
    pub action: Option<UiAction>,
    pub desired_height: f32,
}

pub fn render_popover(ctx: &egui::Context, state: &AppState, dark: bool) -> PopoverOutput {
    let mut action = None;
    let mut content_height = POPOVER_ESTIMATED_HEIGHT - 20.0;
    let pal = theme::palette(dark);
    let summary = state.tray_summary();
    let pill_color = theme::state_color(summary.icon, dark);

    egui::CentralPanel::default()
        .frame(Frame::new().fill(pal.bg_canvas).inner_margin(Margin {
            left: 11,
            right: 11,
            top: 10,
            bottom: 10,
        }))
        .show(ctx, |ui| {
            let inner = ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 4.0;

                // Header row: Brand, status pill, and Refresh.
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("ModelRelay")
                            .color(pal.text_primary)
                            .strong()
                            .size(14.5),
                    );
                    ui.add_space(4.0);
                    widgets::status_pill(
                        ui,
                        short_pill_label(&summary.label),
                        pill_color,
                        true,
                        &pal,
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::icon_button(
                            ui,
                            Icon::Refresh,
                            "Refresh status",
                            state.pending.is_none(),
                            24.0,
                            &pal,
                        )
                        .clicked()
                        {
                            action = Some(UiAction::Refresh);
                        }
                    });
                });

                ui.add_space(2.0);

                // Status card
                Frame::new()
                    .fill(pal.bg_card)
                    .stroke(Stroke::new(1.0, pal.border))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(9))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 3.0;
                        render_status_card(ui, state, &pal, &mut action);
                    });

                if let Some(ref err) = state.last_error {
                    ui.label(RichText::new(err).color(pal.error).size(11.0));
                } else if let Some(ref notice) = state.last_notice {
                    ui.label(RichText::new(notice).color(pal.text_muted).size(11.0));
                }

                ui.add_space(2.0);

                // Primary relay controls
                let recovering = matches!(state.snapshot, RelaySnapshot::RecoveryRequired);
                let start_label = if recovering { "Recover" } else { "Start" };
                ui.columns(3, |cols| {
                    let start_tone = if state.can_start() {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Default
                    };
                    let w0 = cols[0].available_width();
                    if widgets::action_button_sized(
                        &mut cols[0],
                        Icon::Play,
                        start_label,
                        start_tone,
                        state.can_start(),
                        Some(w0),
                        26.0,
                        &pal,
                    )
                    .clicked()
                    {
                        action = Some(UiAction::Start);
                    }
                    let w1 = cols[1].available_width();
                    if widgets::action_button_sized(
                        &mut cols[1],
                        Icon::Stop,
                        "Stop",
                        ButtonTone::Default,
                        state.can_stop(),
                        Some(w1),
                        26.0,
                        &pal,
                    )
                    .clicked()
                    {
                        action = Some(UiAction::Stop);
                    }
                    let w2 = cols[2].available_width();
                    if widgets::action_button_sized(
                        &mut cols[2],
                        Icon::Restart,
                        "Restart",
                        ButtonTone::Default,
                        state.can_restart(),
                        Some(w2),
                        26.0,
                        &pal,
                    )
                    .clicked()
                    {
                        action = Some(UiAction::Restart);
                    }
                });

                // Contextual Diagnostics Strip (running & not draining only)
                if let RelaySnapshot::Running(ref s) = state.snapshot
                    && !s.draining
                    && !s.diagnostics.is_empty()
                {
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Capture: {}", s.diagnostics))
                                .color(pal.text_muted)
                                .size(11.0),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if state.can_export_diagnostics()
                                && widgets::icon_button(
                                    ui,
                                    Icon::Export,
                                    "Export capture",
                                    true,
                                    22.0,
                                    &pal,
                                )
                                .clicked()
                            {
                                action = Some(UiAction::Diagnostics(DiagOp::Export));
                            }
                            if state.can_stop_diagnostics()
                                && widgets::icon_button(
                                    ui,
                                    Icon::Stop,
                                    "Stop capture",
                                    true,
                                    22.0,
                                    &pal,
                                )
                                .clicked()
                            {
                                action = Some(UiAction::Diagnostics(DiagOp::Stop));
                            }
                            if state.can_start_diagnostics() {
                                if ui.small_button("Detailed").clicked() {
                                    action = Some(UiAction::Diagnostics(DiagOp::Detailed));
                                }
                                if ui.small_button("Std").clicked() {
                                    action = Some(UiAction::Diagnostics(DiagOp::Standard));
                                }
                            }
                        });
                    });
                }

                ui.separator();

                // Navigation rows into the companion window (no scroll area)
                if widgets::popover_nav_row(ui, Icon::Overview, "Overview", None, &pal).clicked() {
                    action = Some(UiAction::OpenTab(Tab::Overview));
                }
                let badge_chip = state.projects_badge.summary_chip();
                if widgets::popover_nav_row(
                    ui,
                    Icon::Projects,
                    "Projects",
                    badge_chip.as_deref(),
                    &pal,
                )
                .clicked()
                {
                    action = Some(UiAction::OpenTab(Tab::Projects));
                }
                if widgets::popover_nav_row(ui, Icon::Settings, "Settings", None, &pal).clicked() {
                    action = Some(UiAction::OpenTab(Tab::Settings));
                }
                if widgets::popover_nav_row(ui, Icon::Diagnostics, "Diagnostics", None, &pal)
                    .clicked()
                {
                    action = Some(UiAction::OpenTab(Tab::Diagnostics));
                }

                ui.separator();

                let quit_w = ui.available_width();
                if widgets::action_button_sized(
                    ui,
                    Icon::Power,
                    "Quit tray",
                    ButtonTone::Subtle,
                    state.can_quit(),
                    Some(quit_w),
                    26.0,
                    &pal,
                )
                .on_hover_text("Closes the tray app while leaving any running relay active")
                .clicked()
                {
                    action = Some(UiAction::QuitTray);
                }
            });
            content_height = inner.response.rect.height();
        });

    // Crisp rounded 1px border inset inside all 4 sides of the popover viewport.
    let screen = ctx.content_rect().shrink(0.5);
    ctx.layer_painter(LayerId::new(
        Order::Foreground,
        Id::new("mr_popover_border"),
    ))
    .rect_stroke(
        screen,
        CornerRadius::same(6),
        Stroke::new(1.0, pal.border),
        StrokeKind::Inside,
    );

    let desired_height = (content_height + 22.0)
        .ceil()
        .clamp(POPOVER_MIN_HEIGHT, POPOVER_MAX_HEIGHT);

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return PopoverOutput {
            action: Some(UiAction::ClosePopover),
            desired_height,
        };
    }

    PopoverOutput {
        action,
        desired_height,
    }
}

fn short_pill_label(label: &str) -> &str {
    if label.starts_with("Busy") {
        "Busy"
    } else {
        label
    }
}

fn kv_row(ui: &mut Ui, key: &str, val: &str, val_color: egui::Color32, pal: &theme::Palette) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(key).color(pal.text_muted).size(11.5));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(val).monospace().color(val_color).size(11.5));
        });
    });
}

fn render_status_card(
    ui: &mut Ui,
    state: &AppState,
    pal: &theme::Palette,
    action: &mut Option<UiAction>,
) {
    match &state.snapshot {
        RelaySnapshot::Checking => {
            ui.label(
                RichText::new("Checking relay status...")
                    .color(pal.text_muted)
                    .size(12.0),
            );
        }
        RelaySnapshot::Unconfigured => {
            ui.label(
                RichText::new("Setup required")
                    .color(pal.text_primary)
                    .strong()
                    .size(12.5),
            );
            ui.label(
                RichText::new("Connect a backend and choose starter profiles to begin.")
                    .color(pal.text_muted)
                    .size(11.5),
            );
            ui.add_space(4.0);
            let w = ui.available_width();
            if widgets::action_button_sized(
                ui,
                Icon::Wand,
                "Run Initial Setup",
                ButtonTone::Primary,
                true,
                Some(w),
                26.0,
                pal,
            )
            .clicked()
            {
                *action = Some(UiAction::OpenSetupWizard);
            }
        }
        RelaySnapshot::Stopped => {
            ui.label(
                RichText::new("Relay is stopped")
                    .color(pal.text_primary)
                    .strong()
                    .size(12.5),
            );
            kv_row(
                ui,
                "Next listener",
                &format!("127.0.0.1:{}", state.port),
                pal.text_secondary,
                pal,
            );
        }
        RelaySnapshot::RecoveryRequired => {
            ui.label(
                RichText::new("Recovery needed")
                    .color(pal.error)
                    .strong()
                    .size(12.5),
            );
            ui.label(
                RichText::new(
                    "The previous run did not finish cleanly. Ensure the backend is idle, then recover.",
                )
                .color(pal.text_secondary)
                .size(11.5),
            );
            ui.add_space(4.0);
            let w = ui.available_width();
            if widgets::action_button_sized(
                ui,
                Icon::Overview,
                "Inspect & Recover",
                ButtonTone::Danger,
                true,
                Some(w),
                26.0,
                pal,
            )
            .clicked()
            {
                *action = Some(UiAction::OpenTab(Tab::Overview));
            }
        }
        RelaySnapshot::Unknown(err) => {
            ui.label(
                RichText::new(format!("Status unavailable ({err:?})"))
                    .color(pal.error)
                    .strong()
                    .size(12.0),
            );
            ui.label(
                RichText::new("Click Refresh or check `modelrelay status`.")
                    .color(pal.text_muted)
                    .size(11.5),
            );
        }
        RelaySnapshot::Running(s) => {
            let remote = !s.backend.ip().is_loopback();
            let backend_val = if remote {
                format!("{} (remote)", s.backend)
            } else {
                s.backend.to_string()
            };
            kv_row(
                ui,
                "Listener",
                &s.listener.to_string(),
                pal.text_primary,
                pal,
            );
            kv_row(
                ui,
                "Backend",
                &backend_val,
                if remote {
                    pal.pending
                } else {
                    pal.text_primary
                },
                pal,
            );

            if s.blocked {
                let reason = s.blocked_reason.map_or("Action required", |r| r.label());
                ui.label(
                    RichText::new(format!("Blocked: {reason}"))
                        .color(pal.error)
                        .strong()
                        .size(11.5),
                );
                if let Some(ref detail) = s.blocked_detail {
                    ui.label(
                        RichText::new(control::truncate_utf16(detail, 84))
                            .color(pal.error)
                            .size(11.0),
                    );
                }
                let w = ui.available_width();
                if widgets::action_button_sized(
                    ui,
                    Icon::Overview,
                    "Inspect & Recover",
                    ButtonTone::Danger,
                    true,
                    Some(w),
                    24.0,
                    pal,
                )
                .clicked()
                {
                    *action = Some(UiAction::OpenTab(Tab::Overview));
                }
            } else {
                kv_row(
                    ui,
                    "Requests",
                    &format!("{} active · {} queued", s.active, s.queued),
                    pal.text_secondary,
                    pal,
                );
                kv_row(
                    ui,
                    "Last profile",
                    s.last_verified_profile.as_deref().unwrap_or("none"),
                    pal.text_secondary,
                    pal,
                );
                if let Some(p) = control::format_phase(
                    s.phase,
                    s.active_profile.as_deref(),
                    s.load_progress,
                    s.phase_chunks,
                    s.phase_elapsed_ms,
                    s.active,
                ) {
                    ui.label(RichText::new(p).color(pal.accent).size(11.0));
                    if s.phase == control::Phase::Loading
                        && let Some(pct) = s.load_progress
                    {
                        ui.add(
                            ProgressBar::new((pct.min(100) as f32) / 100.0)
                                .desired_height(5.0)
                                .fill(pal.accent),
                        );
                    }
                }
            }
        }
    }
}

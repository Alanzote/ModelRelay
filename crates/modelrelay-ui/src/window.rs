//! Main tabbed companion window hosting `Overview`, `Projects`, `Settings`, `Diagnostics`,
//! and the contextual 4-step `Initial Setup` wizard.
use crate::{
    icons::Icon,
    prefs::ThemePreference,
    state::{AppState, RelaySnapshot, Tab, UiAction},
    theme,
    views::{diagnostics, overview, projects, settings, setup},
    widgets::{self, ButtonTone},
};
use egui::{Align, Frame, Layout, Margin, RichText, Stroke};
use modelrelay_tray_platform::FilePicker;

const RAIL_EXPANDED_WIDTH: f32 = 164.0;
const RAIL_COLLAPSED_WIDTH: f32 = 54.0;

pub struct WindowRenderOutput {
    pub actions: Vec<UiAction>,
    pub theme_changed: Option<ThemePreference>,
    pub port_changed: Option<u16>,
    pub rail_collapsed_changed: Option<bool>,
}

pub fn render_main_window(
    ctx: &egui::Context,
    state: &mut AppState,
    dark: bool,
    picker: &dyn FilePicker,
) -> WindowRenderOutput {
    let mut out = WindowRenderOutput {
        actions: Vec::new(),
        theme_changed: None,
        port_changed: None,
        rail_collapsed_changed: None,
    };
    let pal = theme::palette(dark);
    let summary = state.tray_summary();
    let pill_color = theme::state_color(summary.icon, dark);

    egui::TopBottomPanel::top("mr_top_bar")
        .frame(
            Frame::new()
                .fill(pal.bg_chrome)
                .inner_margin(Margin::symmetric(16, 10))
                .stroke(Stroke::new(1.0, pal.border)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("ModelRelay")
                        .color(pal.text_primary)
                        .strong()
                        .size(16.0),
                );
                ui.add_space(6.0);
                widgets::status_pill(ui, &summary.label, pill_color, true, &pal);

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(
                        ui,
                        Icon::Refresh,
                        "Refresh status",
                        state.pending.is_none(),
                        28.0,
                        &pal,
                    )
                    .clicked()
                    {
                        out.actions.push(UiAction::Refresh);
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Restart,
                        "Restart",
                        ButtonTone::Default,
                        state.can_restart(),
                        &pal,
                    )
                    .clicked()
                    {
                        out.actions.push(UiAction::Restart);
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Stop,
                        "Stop",
                        ButtonTone::Default,
                        state.can_stop(),
                        &pal,
                    )
                    .clicked()
                    {
                        out.actions.push(UiAction::Stop);
                    }
                    let recovering = matches!(state.snapshot, RelaySnapshot::RecoveryRequired);
                    let start_lbl = if recovering {
                        "Recover & Start"
                    } else {
                        "Start"
                    };
                    let start_tone = if state.can_start() {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Default
                    };
                    if widgets::action_button(
                        ui,
                        Icon::Play,
                        start_lbl,
                        start_tone,
                        state.can_start(),
                        &pal,
                    )
                    .clicked()
                    {
                        out.actions.push(UiAction::Start);
                    }
                });
            });
        });

    // Show the collapsible navigation rail whenever we are not inside the focused Setup Wizard.
    if !state.setup.active {
        let collapsed = state.prefs.rail_collapsed;
        let rail_width = if collapsed {
            RAIL_COLLAPSED_WIDTH
        } else {
            RAIL_EXPANDED_WIDTH
        };

        egui::SidePanel::left("mr_nav_rail")
            .resizable(false)
            .exact_width(rail_width)
            .frame(
                Frame::new()
                    .fill(pal.bg_rail)
                    .inner_margin(Margin::symmetric(0, 10))
                    .stroke(Stroke::new(1.0, pal.border)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                // Rail header + collapse toggle
                if collapsed {
                    ui.vertical_centered(|ui| {
                        if widgets::icon_button(
                            ui,
                            Icon::ChevronRight,
                            "Expand navigation rail",
                            true,
                            24.0,
                            &pal,
                        )
                        .clicked()
                        {
                            state.prefs.rail_collapsed = false;
                            out.rail_collapsed_changed = Some(false);
                        }
                    });
                } else {
                    Frame::new()
                        .inner_margin(Margin::symmetric(12, 2))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("NAVIGATE")
                                        .color(pal.text_muted)
                                        .size(10.5),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if widgets::icon_button(
                                        ui,
                                        Icon::ChevronLeft,
                                        "Collapse navigation rail",
                                        true,
                                        22.0,
                                        &pal,
                                    )
                                    .clicked()
                                    {
                                        state.prefs.rail_collapsed = true;
                                        out.rail_collapsed_changed = Some(true);
                                    }
                                });
                            });
                        });
                }

                ui.add_space(6.0);

                let nav_items = [
                    (Tab::Overview, Icon::Overview),
                    (Tab::Projects, Icon::Projects),
                    (Tab::Settings, Icon::Settings),
                    (Tab::Diagnostics, Icon::Diagnostics),
                ];
                let proj_badge = compact_projects_badge(&state.projects_badge);

                for (tab, icon) in nav_items {
                    let selected = state.active_tab == tab;
                    let badge = if tab == Tab::Projects {
                        proj_badge.as_deref()
                    } else {
                        None
                    };
                    if widgets::nav_rail_item(
                        ui,
                        icon,
                        tab.label(),
                        badge,
                        selected,
                        collapsed,
                        &pal,
                    )
                    .clicked()
                    {
                        out.actions.push(UiAction::OpenTab(tab));
                    }
                }

                // Bottom utility footer: version & Quit tray
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    let build_ver = modelrelay_core::version::BUILD_VERSION;
                    let short_ver = format!("v{}", modelrelay_core::version::VERSION);
                    if collapsed {
                        ui.label(
                            RichText::new(&short_ver)
                                .monospace()
                                .color(pal.text_muted)
                                .size(10.0),
                        )
                        .on_hover_text(format!("ModelRelay {build_ver}"));
                    } else {
                        Frame::new()
                            .inner_margin(Margin::symmetric(10, 0))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(build_ver)
                                        .monospace()
                                        .color(pal.text_muted)
                                        .size(10.5),
                                )
                                .on_hover_text(format!("ModelRelay {build_ver}"));
                            });
                    }
                    ui.add_space(4.0);
                    let tip = "Quit the tray app (any running relay stays active). Closing this window hides it back to the tray.";
                    if collapsed {
                        if widgets::icon_button(
                            ui,
                            Icon::Power,
                            tip,
                            state.can_quit(),
                            30.0,
                            &pal,
                        )
                        .clicked()
                        {
                            out.actions.push(UiAction::QuitTray);
                        }
                    } else {
                        Frame::new()
                            .inner_margin(Margin::symmetric(10, 2))
                            .show(ui, |ui| {
                                let w = ui.available_width();
                                if widgets::action_button_sized(
                                    ui,
                                    Icon::Power,
                                    "Quit tray",
                                    ButtonTone::Subtle,
                                    state.can_quit(),
                                    Some(w),
                                    30.0,
                                    &pal,
                                )
                                .on_hover_text(tip)
                                .clicked()
                                {
                                    out.actions.push(UiAction::QuitTray);
                                }
                            });
                    }
                    ui.add_space(4.0);
                    ui.separator();
                });
            });
    }

    let is_settings_tab = !state.setup.active && state.active_tab == Tab::Settings;
    let central_margin = if is_settings_tab {
        Margin::ZERO
    } else {
        Margin::symmetric(20, 16)
    };

    egui::CentralPanel::default()
        .frame(
            Frame::new()
                .fill(pal.bg_canvas)
                .inner_margin(central_margin),
        )
        .show(ctx, |ui| {
            if is_settings_tab {
                let s_out =
                    settings::render_settings(ctx, ui, state, &pal, picker, &mut out.actions);
                out.theme_changed = s_out.theme_changed;
                out.port_changed = s_out.port_changed;
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                if state.setup.active {
                    setup::render_setup_wizard(ctx, ui, state, &pal, picker, &mut out.actions);
                    return;
                }
                match state.active_tab {
                    Tab::Overview => {
                        overview::render_overview(ctx, ui, state, &pal, &mut out.actions);
                    }
                    Tab::Projects => {
                        projects::render_projects(ui, state, &pal, picker, &mut out.actions);
                    }
                    Tab::Settings => unreachable!(),
                    Tab::Diagnostics => {
                        diagnostics::render_diagnostics(ui, state, &pal, picker, &mut out.actions);
                    }
                }
            });
        });

    out
}

fn compact_projects_badge(badge: &crate::state::ProjectsBadge) -> Option<String> {
    if badge.active_batches > 0 {
        Some(format!("{}!", badge.active_batches))
    } else if badge.drift_or_error > 0 {
        Some(format!("{}!", badge.drift_or_error))
    } else if badge.updates > 0 {
        Some(badge.updates.to_string())
    } else {
        None
    }
}

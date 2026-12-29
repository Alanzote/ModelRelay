//! Main tabbed companion window hosting `Overview`, `Projects`, `Settings`, `Diagnostics`,
//! and the contextual 4-step `Initial Setup` wizard.
use crate::{
    icons::Icon,
    prefs::ThemePreference,
    state::{AppState, RelaySnapshot, Tab, UiAction},
    theme,
    views::{benchmarks, diagnostics, overview, projects, settings, setup},
    widgets::{self, ButtonTone},
};
use egui::{Align, Frame, Layout, Margin, RichText, Stroke};
use modelrelay_tray_platform::FilePicker;

const RAIL_EXPANDED_WIDTH: f32 = 164.0;
const RAIL_COLLAPSED_WIDTH: f32 = 54.0;
pub(crate) const MAIN_FOOTER_HEIGHT: f32 = 68.0;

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
                .stroke(Stroke::new(1.0_f32, pal.border)),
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
                    if state.setup.active {
                        widgets::status_pill(ui, "Setup Mode", pal.accent, false, &pal);
                        return;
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
            .show_separator_line(false)
            .frame(Frame::new().fill(pal.bg_rail).inner_margin(Margin::ZERO))
            .show(ctx, |ui| {
                let rail_rect = ui.max_rect();
                // Pinned bottom utility footer matching `MAIN_FOOTER_HEIGHT` so its top divider
                // aligns pixel-for-pixel with the Settings/Benchmarks footers across the window.
                egui::TopBottomPanel::bottom("mr_rail_footer")
                    .resizable(false)
                    .exact_height(MAIN_FOOTER_HEIGHT)
                    .show_separator_line(false)
                    .frame(
                        Frame::new()
                            .fill(pal.bg_chrome)
                            .inner_margin(Margin::symmetric(if collapsed { 4 } else { 10 }, 10)),
                    )
                    .show_inside(ui, |ui| {
                        let pad_x = if collapsed { 4.0 } else { 10.0 };
                        let panel_rect = ui.max_rect();
                        ui.painter().hline(
                            (panel_rect.left() - pad_x)..=(panel_rect.right() + pad_x),
                            panel_rect.top() - 10.0,
                            Stroke::new(1.0_f32, pal.border),
                        );
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let tip = "Quit the tray app (any running relay stays active). Closing this window hides it back to the tray.";
                        let build_ver = modelrelay_core::version::BUILD_VERSION;
                        let short_ver = format!("v{}", modelrelay_core::version::VERSION);
                        ui.vertical_centered(|ui| {
                            if collapsed {
                                if widgets::icon_button(
                                    ui,
                                    Icon::Power,
                                    tip,
                                    state.can_quit(),
                                    28.0,
                                    &pal,
                                )
                                .clicked()
                                {
                                    out.actions.push(UiAction::QuitTray);
                                }
                                ui.label(
                                    RichText::new(&short_ver)
                                        .monospace()
                                        .color(pal.text_muted)
                                        .size(10.0),
                                )
                                .on_hover_text(format!("ModelRelay {build_ver}"));
                            } else {
                                let w = ui.available_width();
                                if widgets::action_button_sized(
                                    ui,
                                    Icon::Power,
                                    "Quit tray",
                                    ButtonTone::Subtle,
                                    state.can_quit(),
                                    Some(w),
                                    28.0,
                                    &pal,
                                )
                                .on_hover_text(tip)
                                .clicked()
                                {
                                    out.actions.push(UiAction::QuitTray);
                                }
                                ui.label(
                                    RichText::new(build_ver)
                                        .monospace()
                                        .color(pal.text_muted)
                                        .size(10.5),
                                )
                                .on_hover_text(format!("ModelRelay {build_ver}"));
                            }
                        });
                    });

                // Top navigation items above the pinned footer
                egui::CentralPanel::default()
                    .frame(
                        Frame::new()
                            .fill(pal.bg_rail)
                            .inner_margin(Margin {
                                left: 0,
                                right: 0,
                                top: 10,
                                bottom: 6,
                            }),
                    )
                    .show_inside(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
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
                            (Tab::Benchmarks, Icon::Benchmarks),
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
                    });

                // Paint a single crisp 1px right border without shrinking the rail's bottom edge.
                ui.painter().vline(
                    rail_rect.right() - 0.5,
                    rail_rect.y_range(),
                    Stroke::new(1.0_f32, pal.border),
                );
            });
    }

    let is_chrome_tab = state.setup.active
        || matches!(
            state.active_tab,
            Tab::Projects | Tab::Settings | Tab::Benchmarks | Tab::Diagnostics
        );
    let central_margin = if is_chrome_tab {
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
            if state.setup.active {
                setup::render_setup_wizard(ctx, ui, state, &pal, picker, &mut out.actions);
                return;
            }
            if is_chrome_tab {
                match state.active_tab {
                    Tab::Projects => {
                        projects::render_projects(ctx, ui, state, &pal, picker, &mut out.actions);
                    }
                    Tab::Settings => {
                        let s_out = settings::render_settings(
                            ctx,
                            ui,
                            state,
                            &pal,
                            picker,
                            &mut out.actions,
                        );
                        out.theme_changed = s_out.theme_changed;
                        out.port_changed = s_out.port_changed;
                    }
                    Tab::Benchmarks => {
                        benchmarks::render_benchmarks(
                            ctx,
                            ui,
                            state,
                            &pal,
                            picker,
                            &mut out.actions,
                        );
                    }
                    Tab::Diagnostics => {
                        diagnostics::render_diagnostics(ui, state, &pal, picker, &mut out.actions);
                    }
                    Tab::Overview => unreachable!(),
                }
                return;
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                overview::render_overview(ctx, ui, state, &pal, &mut out.actions);
            });
        });

    crate::views::updates::render_update_modals(ctx, state, &pal, &mut out.actions);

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

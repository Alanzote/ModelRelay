//! Main tabbed companion window hosting `Overview`, `Projects`, `Settings`, `Diagnostics`,
//! and the guided 4-step `Initial Setup` wizard.
use crate::{
    prefs::ThemePreference,
    state::{AppState, RelaySnapshot, Tab, UiAction},
    theme,
    views::{diagnostics, overview, projects, settings, setup},
};
use egui::{Align, Frame, Layout, Margin, RichText, Stroke};
use modelrelay_tray_platform::FilePicker;

pub struct WindowRenderOutput {
    pub actions: Vec<UiAction>,
    pub theme_changed: Option<ThemePreference>,
    pub port_changed: Option<u16>,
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
    };
    let pal = theme::palette(dark);
    let summary = state.tray_summary();
    let pill_color = theme::state_color(summary.icon, dark);

    egui::TopBottomPanel::top("mr_top_bar")
        .frame(
            Frame::side_top_panel(&ctx.style())
                .inner_margin(Margin::symmetric(16, 10))
                .stroke(Stroke::new(1.0, pal.border)),
        )
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("ModelRelay").strong().size(17.0));
                ui.add_space(10.0);
                ui.label(RichText::new("●").color(pill_color));
                ui.label(RichText::new(&summary.label).color(pill_color).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(state.pending.is_none(), egui::Button::new("Refresh"))
                        .clicked()
                    {
                        out.actions.push(UiAction::Refresh);
                    }
                    if ui
                        .add_enabled(state.can_restart(), egui::Button::new("Restart"))
                        .clicked()
                    {
                        out.actions.push(UiAction::Restart);
                    }
                    if ui
                        .add_enabled(state.can_stop(), egui::Button::new("Stop"))
                        .clicked()
                    {
                        out.actions.push(UiAction::Stop);
                    }
                    let start_lbl = if matches!(state.snapshot, RelaySnapshot::RecoveryRequired) {
                        "Recover & Start"
                    } else {
                        "Start"
                    };
                    if ui
                        .add_enabled(state.can_start(), egui::Button::new(start_lbl))
                        .clicked()
                    {
                        out.actions.push(UiAction::Start);
                    }
                });
            });
        });

    egui::SidePanel::left("mr_nav_rail")
        .resizable(false)
        .exact_width(172.0)
        .frame(
            Frame::side_top_panel(&ctx.style())
                .inner_margin(Margin::same(12))
                .stroke(Stroke::new(1.0, pal.border)),
        )
        .show(ctx, |ui| {
            for tab in [
                Tab::Overview,
                Tab::Projects,
                Tab::Settings,
                Tab::Diagnostics,
            ] {
                let selected = !state.setup.active && state.active_tab == tab;
                let mut label = tab.label().to_owned();
                if tab == Tab::Projects
                    && let Some(chip) = state.projects_badge.summary_chip()
                {
                    label.push_str(&format!(" ({chip})"));
                }
                if ui
                    .selectable_label(selected, RichText::new(label).size(13.5))
                    .clicked()
                {
                    out.actions.push(UiAction::OpenTab(tab));
                }
                ui.add_space(4.0);
            }
            ui.add_space(8.0);
            if ui
                .selectable_label(
                    state.setup.active,
                    RichText::new("Initial Setup").size(13.0),
                )
                .clicked()
            {
                out.actions.push(UiAction::OpenSetupWizard);
            }
            ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
                if ui
                    .add_enabled(
                        state.can_quit(),
                        egui::Button::new("Quit tray").min_size(egui::vec2(148.0, 26.0)),
                    )
                    .on_hover_text("Exits the tray companion and leaves any running relay active")
                    .clicked()
                {
                    out.actions.push(UiAction::QuitTray);
                }
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Closing this window hides it back to the tray.")
                        .color(pal.text_muted)
                        .size(11.0),
                );
            });
        });

    egui::CentralPanel::default()
        .frame(Frame::central_panel(&ctx.style()).inner_margin(Margin::same(18)))
        .show(ctx, |ui| {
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
                    Tab::Diagnostics => {
                        diagnostics::render_diagnostics(ui, state, &pal, picker, &mut out.actions);
                    }
                }
            });
        });

    out
}

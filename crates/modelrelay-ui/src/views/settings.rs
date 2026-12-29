//! Tab 3 — `Settings`: 4 icon underline sub-tabs (`Relay & Profiles`, `Backend & Desktop`,
//! `Integrations`, `Plugins & Pins`), streamlined Model -> Profile -> Route -> Role editing
//! with dropdown pickers, profile deletion, plugin-driven endpoint defaults, and safe apply/rollback.
use crate::{
    icons::Icon,
    prefs::ThemePreference,
    state::{
        AppState, ConfigApplyMode, HashTarget, ProfileDraft, SettingsSectionTab, UiAction,
        WorkerCommand,
    },
    theme::Palette,
    views::schema_form,
    widgets::{self, ButtonTone, ModalSize, ModalTone},
};
use egui::{Align, CornerRadius, Frame, Grid, Layout, Margin, RichText, Stroke, Ui};
use modelrelay_ops::{
    autostart::{
        Action as AutostartAction, AutostartStatusKind, MAX_DELAY_SECS,
        Options as AutostartOptions, OsApprovalState,
    },
    config_mgr::{ModelDoc, RoleDoc, RouteDoc},
    fs_safe::strip_verbatim,
    plugins::PluginPinStatus,
    provider::{
        Action as ProviderAction, IntegrationDelivery, Options as ProviderOptions,
        Target as ProviderTarget,
    },
};
use modelrelay_plugin_sdk::provider::McpDeliveryMode;
use modelrelay_tray_platform::FilePicker;
use std::{net::SocketAddr, path::PathBuf};

pub struct SettingsOutput {
    pub theme_changed: Option<ThemePreference>,
    pub port_changed: Option<u16>,
}

pub fn render_settings(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) -> SettingsOutput {
    let mut out = SettingsOutput {
        theme_changed: None,
        port_changed: None,
    };

    // 1. Static Header: title, subtitle, quick actions, and sub-tab bar (pinned at top).
    egui::TopBottomPanel::top("mr_settings_header")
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
                    RichText::new("Settings")
                        .color(pal.text_primary)
                        .strong()
                        .size(18.0),
                );
                if state.settings.dirty {
                    ui.add_space(6.0);
                    widgets::status_pill(ui, "Unsaved changes", pal.pending, false, pal);
                } else if let Some((true, ref msg)) = state.settings.config_msg {
                    ui.add_space(6.0);
                    let pill_lbl = if msg.to_ascii_lowercase().contains("rolled back") {
                        "Rolled back"
                    } else {
                        "Saved"
                    };
                    ui.scope(|ui| {
                        widgets::status_pill(ui, pill_lbl, pal.running, false, pal);
                    })
                    .response
                    .on_hover_text(msg);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(ui, Icon::Refresh, "Reload settings", true, 28.0, pal)
                        .clicked()
                    {
                        state.settings.dirty = false;
                        state.settings.autostart.synced_from_os = false;
                        actions.push(UiAction::Enqueue(WorkerCommand::LoadSettingsData));
                        actions.push(UiAction::Enqueue(WorkerCommand::LoadAutostartStatus));
                        actions.push(UiAction::Enqueue(WorkerCommand::LoadUpdateStatus));
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Wand,
                        "Setup Wizard",
                        ButtonTone::Default,
                        true,
                        pal,
                    )
                    .on_hover_text("Re-run the guided 5-step initial setup wizard")
                    .clicked()
                    {
                        actions.push(UiAction::OpenSetupWizard);
                    }
                });
            });
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Manage appearance, hardware profiles, backend connection, integrations, plugins, and app updates.",
                    )
                    .color(pal.text_muted)
                    .size(12.0),
                )
                .wrap(),
            );

            ui.add_space(10.0);

            ui.horizontal(|ui| {
                for (sec, icon) in [
                    (SettingsSectionTab::RelayProfiles, Icon::Sliders),
                    (SettingsSectionTab::BackendDesktop, Icon::Server),
                    (SettingsSectionTab::Integrations, Icon::Plug),
                    (SettingsSectionTab::PluginsPins, Icon::Shield),
                    (SettingsSectionTab::AppUpdates, Icon::Update),
                ] {
                    if widgets::underline_tab(
                        ui,
                        icon,
                        sec.label(),
                        state.settings.section == sec,
                        pal,
                    )
                    .clicked()
                    {
                        state.settings.section = sec;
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

    // 2. Static Footer: action buttons pinned at bottom across all Settings sub-tabs,
    // locked to `MAIN_FOOTER_HEIGHT` so its divider aligns seamlessly with the nav rail footer.
    egui::TopBottomPanel::bottom("mr_settings_footer")
        .resizable(false)
        .exact_height(crate::window::MAIN_FOOTER_HEIGHT)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(pal.bg_chrome)
                .inner_margin(Margin::symmetric(20, 10)),
        )
        .show_inside(ui, |ui| {
            let panel_rect = ui.max_rect();
            ui.painter().hline(
                (panel_rect.left() - 20.0)..=(panel_rect.right() + 20.0),
                panel_rect.top() - 10.0,
                Stroke::new(1.0_f32, pal.border),
            );
            render_config_apply_footer(ui, state, pal, actions);
        });

    // 3. Scrollable Middle: active sub-tab options only.
    egui::CentralPanel::default()
        .frame(Frame::new().fill(pal.bg_canvas))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("mr_settings_options_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    Frame::new()
                        .inner_margin(Margin {
                            left: 20,
                            right: 20,
                            top: 14,
                            bottom: 16,
                        })
                        .show(ui, |ui| {
                            if let Some((false, ref msg)) = state.settings.config_msg {
                                Frame::new()
                                    .fill(pal.tint(pal.error, 14))
                                    .stroke(Stroke::new(1.0_f32, pal.error))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.label(RichText::new(msg).color(pal.error).size(12.0));
                                    });
                                ui.add_space(10.0);
                            }
                            match state.settings.section {
                                SettingsSectionTab::RelayProfiles => {
                                    render_relay_profiles(ui, state, pal, &mut out, actions);
                                }
                                SettingsSectionTab::BackendDesktop => {
                                    render_backend_desktop(ui, state, pal, picker, actions);
                                }
                                SettingsSectionTab::Integrations => {
                                    render_integrations(ui, state, pal, picker, actions);
                                }
                                SettingsSectionTab::PluginsPins => {
                                    render_plugins_pins(ui, state, pal, actions);
                                }
                                SettingsSectionTab::AppUpdates => {
                                    render_app_updates(ui, state, pal, actions);
                                }
                            }
                        });
                });
        });

    // Centered viewport-responsive modals (same pattern as Projects tab).
    render_config_plan_modal(ctx, state, pal, actions);
    render_rollback_modal(ctx, state, pal, actions);
    render_integration_modal(ctx, state, pal, actions);
    render_pin_confirm_modal(ctx, state, pal, actions);
    render_autostart_modal(ctx, state, pal, actions);

    out
}

fn render_relay_profiles(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    out: &mut SettingsOutput,
    actions: &mut Vec<UiAction>,
) {
    // 1. Appearance & Local Listener (clean 2-column card)
    widgets::card(ui, pal, |ui| {
        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                widgets::field_label(ui, "APPEARANCE", pal);
                ui.horizontal(|ui| {
                    for (pref, lbl) in [
                        (ThemePreference::System, "System"),
                        (ThemePreference::Dark, "Dark"),
                        (ThemePreference::Light, "Light"),
                    ] {
                        if widgets::chip_tab(ui, lbl, state.prefs.theme == pref, pal).clicked()
                            && state.prefs.theme != pref
                        {
                            out.theme_changed = Some(pref);
                        }
                    }
                });
            });
            cols[1].vertical(|ui| {
                widgets::field_label(ui, "LOCAL LISTENER", pal);
                Frame::new()
                    .fill(pal.bg_inset)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(200.0, 20.0),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                ui.label(
                                    RichText::new("http://127.0.0.1:")
                                        .monospace()
                                        .color(pal.text_muted),
                                );
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut state.settings.port_text)
                                            .frame(false)
                                            .font(egui::TextStyle::Monospace)
                                            .desired_width(64.0)
                                            .hint_text("1236"),
                                    )
                                    .changed()
                                    && let Ok(p) = state.settings.port_text.trim().parse::<u16>()
                                {
                                    out.port_changed = Some(p);
                                }
                            },
                        );
                    });
            });
        });
    });

    ui.add_space(12.0);

    // 2. Models (full-width proportional table + backend model discovery)
    let valid_backend_ep = state
        .settings
        .endpoint_text
        .trim()
        .parse::<SocketAddr>()
        .ok();
    let can_discover_models = !state.settings.backend_plugin.is_empty()
        && valid_backend_ep.is_some()
        && !state.settings.discovery_busy;

    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Models")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::action_button(
                    ui,
                    Icon::Plus,
                    "Add Model",
                    ButtonTone::Default,
                    true,
                    pal,
                )
                .clicked()
                {
                    let mut idx = state.settings.models.len() + 1;
                    while state
                        .settings
                        .models
                        .iter()
                        .any(|m| m.id == format!("model-{idx}"))
                    {
                        idx += 1;
                    }
                    state.settings.models.push(ModelDoc {
                        id: format!("model-{idx}"),
                        key: String::new(),
                    });
                    state.settings.dirty = true;
                }
                let discover_label = if state.settings.discovery_busy {
                    "Working…"
                } else {
                    "Discover Models"
                };
                if widgets::action_button(
                    ui,
                    Icon::Search,
                    discover_label,
                    ButtonTone::Default,
                    can_discover_models,
                    pal,
                )
                .on_hover_text(
                    "Queries installed local models from your configured backend without loading any",
                )
                .clicked()
                    && let Some(ep) = valid_backend_ep
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::DiscoverModels {
                        plugin_id: state.settings.backend_plugin.clone(),
                        endpoint: ep,
                        allow_remote_backend: state.settings.allow_remote_backend,
                        for_setup: false,
                    }));
                }
            });
        });
        ui.label(
            RichText::new("Assign short IDs to the exact model keys available on your backend.")
                .color(pal.text_muted)
                .size(12.0),
        );

        if state.settings.discovery_busy {
            if let Some((_, ref msg)) = state.settings.discovery_msg {
                ui.add_space(6.0);
                ui.label(RichText::new(msg).color(pal.accent).size(12.0));
            }
        } else if state.settings.discovery_unreachable {
            let ep_display = state.settings.endpoint_text.trim();
            let draft_desktop = state.settings.build_desktop_policy();
            ui.add_space(8.0);
            Frame::new()
                .fill(pal.tint(pal.pending, 18))
                .stroke(Stroke::new(1.0_f32, pal.pending))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("Backend at {ep_display} is not reachable"))
                            .color(pal.pending)
                            .strong()
                            .size(12.5),
                    );
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new(
                            "Open your backend app and click Discover Models again — or add the exact model key manually below.",
                        )
                        .color(pal.text_secondary)
                        .size(12.0),
                    );
                    if let Some((false, ref detail)) = state.settings.discovery_msg
                        && !detail.to_ascii_lowercase().contains("catalog connection failed")
                    {
                        ui.add_space(3.0);
                        ui.label(RichText::new(detail).color(pal.error).size(11.5));
                    }
                    if let (Some(desktop), Some(ep)) = (draft_desktop, valid_backend_ep)
                        && ep.ip().is_loopback()
                    {
                        ui.add_space(8.0);
                        if widgets::action_button(
                            ui,
                            Icon::Play,
                            "Launch Backend & Discover",
                            ButtonTone::Primary,
                            !state.settings.discovery_busy,
                            pal,
                        )
                        .on_hover_text(
                            "Verifies your local backend executable, starts it without loading any model, and queries installed models. Leaves the backend open.",
                        )
                        .clicked()
                        {
                            actions.push(UiAction::Enqueue(
                                WorkerCommand::LaunchBackendAndDiscover {
                                    plugin_id: state.settings.backend_plugin.clone(),
                                    endpoint: ep,
                                    desktop,
                                    for_setup: false,
                                },
                            ));
                        }
                    }
                });
        } else if state.settings.discovered_models.is_empty()
            && let Some((ok, ref msg)) = state.settings.discovery_msg
        {
            ui.add_space(6.0);
            ui.label(
                RichText::new(msg)
                    .color(if ok { pal.running } else { pal.error })
                    .size(12.0),
            );
        }

        if !state.settings.discovered_models.is_empty() {
            ui.add_space(8.0);
            Frame::new()
                .fill(pal.bg_canvas)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    widgets::field_label(ui, "ADD FROM DISCOVERED LOCAL MODELS", pal);
                    let mut chosen = state.settings.selected_discovered_model.clone();
                    let selected_label = state
                        .settings
                        .discovered_models
                        .iter()
                        .find(|m| m.key == chosen)
                        .map(|m| {
                            if m.display_name == m.key {
                                m.key.clone()
                            } else {
                                format!("{} ({})", m.display_name, m.key)
                            }
                        })
                        .unwrap_or_else(|| "(choose a discovered model)".to_owned());
                    let already_present = !chosen.is_empty()
                        && state
                            .settings
                            .models
                            .iter()
                            .any(|m| m.key.trim() == chosen.as_str());
                    ui.horizontal(|ui| {
                        let btn_w = 138.0;
                        let gap = ui.spacing().item_spacing.x;
                        let combo_w = (ui.available_width() - btn_w - gap).clamp(180.0, 440.0);
                        egui::ComboBox::from_id_salt("settings_discovered_models")
                            .width(combo_w)
                            .selected_text(selected_label)
                            .show_ui(ui, |ui| {
                                for m in &state.settings.discovered_models {
                                    let label = if m.display_name == m.key {
                                        m.key.clone()
                                    } else {
                                        format!("{} ({})", m.display_name, m.key)
                                    };
                                    ui.selectable_value(&mut chosen, m.key.clone(), label);
                                }
                            });
                        if chosen != state.settings.selected_discovered_model {
                            state.settings.selected_discovered_model = chosen.clone();
                        }
                        let btn_label = if already_present {
                            "Already Added"
                        } else {
                            "Add Selected"
                        };
                        if widgets::action_button_sized(
                            ui,
                            Icon::Plus,
                            btn_label,
                            ButtonTone::Primary,
                            !chosen.is_empty() && !already_present,
                            Some(btn_w),
                            28.0,
                            pal,
                        )
                        .clicked()
                        {
                            if let Some(empty_row) = state
                                .settings
                                .models
                                .iter_mut()
                                .find(|m| m.key.trim().is_empty())
                            {
                                empty_row.key = chosen;
                            } else {
                                let new_id = if state.settings.models.is_empty() {
                                    "baseline".to_owned()
                                } else {
                                    let mut idx = state.settings.models.len() + 1;
                                    while state
                                        .settings
                                        .models
                                        .iter()
                                        .any(|m| m.id == format!("model-{idx}"))
                                    {
                                        idx += 1;
                                    }
                                    format!("model-{idx}")
                                };
                                state.settings.models.push(ModelDoc {
                                    id: new_id,
                                    key: chosen,
                                });
                            }
                            state.settings.dirty = true;
                        }
                    });
                    if !state.settings.discovery_busy
                        && !state.settings.discovery_unreachable
                        && let Some((ok, ref msg)) = state.settings.discovery_msg
                    {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(msg)
                                .color(if ok { pal.running } else { pal.error })
                                .size(12.0),
                        );
                    }
                });
        }

        ui.add_space(8.0);
        if state.settings.models.is_empty() {
            ui.label(
                RichText::new("No models configured yet. Click Add Model above.")
                    .color(pal.text_muted)
                    .size(12.0),
            );
        } else {
            let mut remove_idx = None;
            let weights = [0.28, 0.64, 0.08];
            widgets::table_frame(ui, pal, |ui, full_w| {
                widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                    let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                    widgets::table_cell(ui, cols[0], |ui| {
                        ui.label(
                            RichText::new("Model ID")
                                .color(pal.text_muted)
                                .strong()
                                .size(12.0),
                        );
                    });
                    widgets::table_cell(ui, cols[1], |ui| {
                        ui.label(
                            RichText::new("Backend Model Key")
                                .color(pal.text_muted)
                                .strong()
                                .size(12.0),
                        );
                    });
                    widgets::table_cell_right(ui, cols[2], |_| {});
                });
                for (idx, m) in state.settings.models.iter_mut().enumerate() {
                    widgets::table_row_frame(
                        ui,
                        full_w,
                        false,
                        idx % 2 == 1,
                        pal,
                        |ui, inner_w| {
                            let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                            widgets::table_cell_center(ui, cols[0], |ui| {
                                if ui
                                    .add_sized(
                                        [cols[0], 26.0],
                                        egui::TextEdit::singleline(&mut m.id)
                                            .vertical_align(Align::Center),
                                    )
                                    .changed()
                                {
                                    state.settings.dirty = true;
                                }
                            });
                            widgets::table_cell_center(ui, cols[1], |ui| {
                                if ui
                                    .add_sized(
                                        [cols[1], 26.0],
                                        egui::TextEdit::singleline(&mut m.key)
                                            .vertical_align(Align::Center)
                                            .hint_text("backend model identifier"),
                                    )
                                    .changed()
                                {
                                    state.settings.dirty = true;
                                }
                            });
                            widgets::table_cell_right(ui, cols[2], |ui| {
                                if widgets::icon_button(
                                    ui,
                                    Icon::Trash,
                                    "Delete model",
                                    true,
                                    26.0,
                                    pal,
                                )
                                .clicked()
                                {
                                    remove_idx = Some(idx);
                                }
                            });
                        },
                    );
                }
            });
            if let Some(i) = remove_idx {
                state.settings.models.remove(i);
                state.settings.dirty = true;
            }
        }
    });

    ui.add_space(12.0);

    // 3. Hardware Profiles (chip selector + spacious inset form panel)
    let model_ids: Vec<String> = state.settings.models.iter().map(|m| m.id.clone()).collect();
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Hardware Profiles")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can_delete = !state.settings.profiles.is_empty();
                if widgets::action_button(
                    ui,
                    Icon::Trash,
                    "Delete",
                    ButtonTone::Danger,
                    can_delete,
                    pal,
                )
                .on_hover_text("Delete the currently selected hardware profile")
                .clicked()
                    && state.settings.selected_profile < state.settings.profiles.len()
                {
                    state
                        .settings
                        .profiles
                        .remove(state.settings.selected_profile);
                    if state.settings.selected_profile >= state.settings.profiles.len() {
                        state.settings.selected_profile =
                            state.settings.profiles.len().saturating_sub(1);
                    }
                    state.settings.dirty = true;
                }
                if widgets::action_button(
                    ui,
                    Icon::Plus,
                    "Add Profile",
                    ButtonTone::Default,
                    true,
                    pal,
                )
                .clicked()
                {
                    let idx = state.settings.profiles.len() + 1;
                    let model = model_ids
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "primary".into());
                    let backend = state.settings.backend_id.clone();
                    state.settings.profiles.push(ProfileDraft {
                        id: format!("profile-{idx}"),
                        model,
                        backend,
                        context: 32_768,
                        max_parallel: 1,
                        unified_kv_cache: false,
                        switch_grace_ms: 0,
                        settings_map: serde_json::Map::new(),
                        raw_json: "{}".into(),
                        use_raw_json: false,
                    });
                    state.settings.selected_profile = state.settings.profiles.len() - 1;
                    state.settings.dirty = true;
                }
            });
        });
        ui.label(
            RichText::new(
                "Define context window, parallel slots, and backend load options for each hardware profile.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );

        ui.add_space(8.0);
        if state.settings.profiles.is_empty() {
            ui.label(
                RichText::new("No hardware profiles configured. Click Add Profile above.")
                    .color(pal.text_muted)
                    .size(12.0),
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                for (i, p) in state.settings.profiles.iter().enumerate() {
                    let lbl = if p.id.trim().is_empty() {
                        "(unnamed)"
                    } else {
                        p.id.as_str()
                    };
                    if widgets::chip_tab(ui, lbl, state.settings.selected_profile == i, pal)
                        .clicked()
                    {
                        state.settings.selected_profile = i;
                    }
                }
            });

            if let Some(prof) = state
                .settings
                .profiles
                .get_mut(state.settings.selected_profile)
            {
                ui.add_space(8.0);
                let mut changed = false;
                Frame::new()
                    .fill(pal.bg_canvas)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());

                        // Row 1: Identity & Model (2 spacious equal columns)
                        ui.columns(2, |cols| {
                            cols[0].vertical(|ui| {
                                widgets::field_label(ui, "PROFILE ID", pal);
                                changed |= ui
                                    .add(
                                        egui::TextEdit::singleline(&mut prof.id)
                                            .desired_width(f32::INFINITY),
                                    )
                                    .changed();
                            });
                            cols[1].vertical(|ui| {
                                widgets::field_label(ui, "MODEL", pal);
                                let mut sel_model = prof.model.clone();
                                egui::ComboBox::from_id_salt(format!(
                                    "profile_model_pick_{}",
                                    state.settings.selected_profile
                                ))
                                .selected_text(if sel_model.is_empty() {
                                    "(select model)"
                                } else {
                                    sel_model.as_str()
                                })
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    for mid in &model_ids {
                                        ui.selectable_value(&mut sel_model, mid.clone(), mid);
                                    }
                                });
                                if sel_model != prof.model {
                                    prof.model = sel_model;
                                    changed = true;
                                }
                            });
                        });

                        ui.add_space(12.0);

                        // Row 2: Capacity & Scheduling (3 equal columns)
                        let mut capacity_changed = false;
                        ui.columns(3, |cols| {
                            cols[0].vertical(|ui| {
                                widgets::field_label(ui, "CONTEXT WINDOW", pal);
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 28.0],
                                        egui::DragValue::new(&mut prof.context)
                                            .range(1024..=1_048_576)
                                            .suffix(" tokens"),
                                    )
                                    .changed()
                                {
                                    capacity_changed = true;
                                }
                            });
                            cols[1].vertical(|ui| {
                                widgets::field_label(ui, "MAX PARALLEL SLOTS", pal);
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 28.0],
                                        egui::DragValue::new(&mut prof.max_parallel)
                                            .range(1..=4)
                                            .suffix(" slots"),
                                    )
                                    .changed()
                                {
                                    capacity_changed = true;
                                }
                            });
                            cols[2].vertical(|ui| {
                                widgets::field_label(ui, "SWITCH GRACE", pal);
                                changed |= ui
                                    .add_sized(
                                        [ui.available_width(), 28.0],
                                        egui::DragValue::new(&mut prof.switch_grace_ms)
                                            .range(0..=300_000)
                                            .suffix(" ms"),
                                    )
                                    .changed();
                            });
                        });

                        if capacity_changed {
                            if prof.max_parallel > 1 {
                                prof.unified_kv_cache = true;
                            }
                            if !prof.use_raw_json
                                && let Some(ref schema) = state.settings.backend_schema
                                && schema_form::sync_bound_profile_fields(
                                    schema,
                                    &mut prof.settings_map,
                                    prof.context,
                                    prof.max_parallel,
                                    prof.unified_kv_cache,
                                )
                            {
                                prof.sync_raw_from_map();
                            }
                            changed = true;
                        }

                        if prof.max_parallel > 1 {
                            ui.add_space(8.0);
                            let note = if state.settings.backend_schema.as_ref().is_some_and(|s| {
                                schema_form::schema_has_binding(
                                    s,
                                    modelrelay_plugin_sdk::settings::ProfileFieldBinding::UnifiedKvCache,
                                )
                            }) {
                                "Concurrent slots require a shared/unified KV cache — enabled automatically and synced to backend options."
                            } else {
                                "Concurrent slots require a shared/unified KV cache — verified by the backend plugin on apply."
                            };
                            ui.label(RichText::new(note).color(pal.text_muted).size(11.5));
                        }

                        ui.add_space(10.0);
                        ui.separator();
                        ui.add_space(6.0);

                        egui::CollapsingHeader::new(
                            RichText::new("Backend Profile Options").strong().size(13.0),
                        )
                        .id_salt("settings_backend_profile_opts")
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut prof.use_raw_json, "Raw JSON").changed()
                                    && !prof.use_raw_json
                                    && let Ok(serde_json::Value::Object(map)) =
                                        serde_json::from_str::<serde_json::Value>(&prof.raw_json)
                                {
                                    prof.settings_map = map;
                                }
                                if !prof.use_raw_json {
                                    ui.checkbox(
                                        &mut state.settings.show_advanced_schema,
                                        "Show advanced",
                                    );
                                }
                            });
                            ui.add_space(4.0);
                            if prof.use_raw_json {
                                if ui
                                    .add(
                                        egui::TextEdit::multiline(&mut prof.raw_json)
                                            .code_editor()
                                            .desired_rows(6)
                                            .desired_width(ui.available_width()),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            } else if let Some(ref schema) = state.settings.backend_schema {
                                if schema_form::render_schema_form(
                                    ui,
                                    &format!("profile_schema_{}", state.settings.selected_profile),
                                    schema,
                                    &mut prof.settings_map,
                                    state.settings.show_advanced_schema,
                                    pal.border,
                                    pal.text_muted,
                                ) {
                                    prof.sync_raw_from_map();
                                    changed = true;
                                }
                                let errs =
                                    schema_form::validate_schema_object(schema, &prof.settings_map);
                                for err in errs {
                                    ui.label(RichText::new(err).color(pal.error).size(12.0));
                                }
                            } else {
                                ui.label(
                                    RichText::new(
                                        "No form schema provided by this backend plugin. Enable Raw JSON to edit custom options.",
                                    )
                                    .color(pal.text_muted)
                                    .size(12.0),
                                );
                            }
                        });
                    });

                if changed {
                    state.settings.dirty = true;
                }
            }
        }
    });

    ui.add_space(12.0);

    // 4. Routes (dedicated card, full-width proportional table)
    let profile_ids: Vec<String> = state
        .settings
        .profiles
        .iter()
        .map(|p| p.id.clone())
        .collect();
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Routes")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::action_button(
                    ui,
                    Icon::Plus,
                    "Add Route",
                    ButtonTone::Default,
                    true,
                    pal,
                )
                .clicked()
                {
                    let prof = profile_ids.first().cloned().unwrap_or_default();
                    state.settings.routes.push(RouteDoc {
                        id: format!("route-{}", state.settings.routes.len() + 1),
                        profile: prof,
                        input_limit: None,
                        output_cap: 8192,
                    });
                    state.settings.dirty = true;
                }
            });
        });
        ui.label(
            RichText::new(
                "Map incoming route names to hardware profiles and configure input/output token caps.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);

        let mut del_route = None;
        if state.settings.routes.is_empty() {
            ui.label(
                RichText::new("No routes configured yet. Click Add Route above.")
                    .color(pal.text_muted)
                    .size(12.0),
            );
        } else {
            let weights = [0.23, 0.24, 0.25, 0.20, 0.08];
            widgets::table_frame(ui, pal, |ui, full_w| {
                widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                    let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                    for (idx, hdr) in ["Route Name", "Profile", "Input Limit", "Output Cap"]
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
                    widgets::table_cell_right(ui, cols[4], |_| {});
                });
                for (idx, r) in state.settings.routes.iter_mut().enumerate() {
                    widgets::table_row_frame(
                        ui,
                        full_w,
                        false,
                        idx % 2 == 1,
                        pal,
                        |ui, inner_w| {
                            let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                            widgets::table_cell_center(ui, cols[0], |ui| {
                                if ui
                                    .add_sized(
                                        [cols[0], 26.0],
                                        egui::TextEdit::singleline(&mut r.id)
                                            .vertical_align(Align::Center),
                                    )
                                    .changed()
                                {
                                    state.settings.dirty = true;
                                }
                            });
                            widgets::table_cell_center(ui, cols[1], |ui| {
                                let mut sel_prof = r.profile.clone();
                                egui::ComboBox::from_id_salt(format!("route_prof_{idx}"))
                                    .selected_text(if sel_prof.is_empty() {
                                        "(select profile)"
                                    } else {
                                        sel_prof.as_str()
                                    })
                                    .width(cols[1])
                                    .show_ui(ui, |ui| {
                                        for pid in &profile_ids {
                                            ui.selectable_value(&mut sel_prof, pid.clone(), pid);
                                        }
                                    });
                                if sel_prof != r.profile {
                                    r.profile = sel_prof;
                                    state.settings.dirty = true;
                                }
                            });
                            widgets::table_cell_center(ui, cols[2], |ui| {
                                let mut has_input_limit = r.input_limit.is_some();
                                if ui.checkbox(&mut has_input_limit, "").changed() {
                                    r.input_limit = has_input_limit.then_some(32_768);
                                    state.settings.dirty = true;
                                }
                                if let Some(ref mut lim) = r.input_limit {
                                    if ui
                                        .add_sized(
                                            [ui.available_width().max(72.0), 26.0],
                                            egui::DragValue::new(lim).range(512..=1_048_576),
                                        )
                                        .changed()
                                    {
                                        state.settings.dirty = true;
                                    }
                                } else {
                                    ui.label(
                                        RichText::new("default").color(pal.text_muted).size(12.0),
                                    );
                                }
                            });
                            widgets::table_cell_center(ui, cols[3], |ui| {
                                if ui
                                    .add_sized(
                                        [cols[3], 26.0],
                                        egui::DragValue::new(&mut r.output_cap)
                                            .range(256..=131_072),
                                    )
                                    .changed()
                                {
                                    state.settings.dirty = true;
                                }
                            });
                            widgets::table_cell_right(ui, cols[4], |ui| {
                                if widgets::icon_button(
                                    ui,
                                    Icon::Trash,
                                    "Delete route",
                                    true,
                                    26.0,
                                    pal,
                                )
                                .clicked()
                                {
                                    del_route = Some(idx);
                                }
                            });
                        },
                    );
                }
            });
        }
        if let Some(i) = del_route {
            state.settings.routes.remove(i);
            state.settings.dirty = true;
        }
    });

    ui.add_space(12.0);

    // 5. Agent Roles (dedicated card, full-width proportional table)
    let route_ids: Vec<String> = state.settings.routes.iter().map(|r| r.id.clone()).collect();
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Agent Roles")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::action_button(
                    ui,
                    Icon::Plus,
                    "Add Role",
                    ButtonTone::Default,
                    true,
                    pal,
                )
                .clicked()
                {
                    let route = route_ids.first().cloned().unwrap_or_default();
                    state.settings.roles.push(RoleDoc {
                        id: format!("role-{}", state.settings.roles.len() + 1),
                        route,
                    });
                    state.settings.dirty = true;
                }
            });
        });
        ui.label(
            RichText::new("Bind agent roles to the routes they should use by default.")
                .color(pal.text_muted)
                .size(12.0),
        );
        ui.add_space(8.0);

        let mut del_role = None;
        if state.settings.roles.is_empty() {
            ui.label(
                RichText::new("No agent roles configured yet. Click Add Role above.")
                    .color(pal.text_muted)
                    .size(12.0),
            );
        } else {
            let weights = [0.46, 0.46, 0.08];
            widgets::table_frame(ui, pal, |ui, full_w| {
                widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                    let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                    widgets::table_cell(ui, cols[0], |ui| {
                        ui.label(
                            RichText::new("Role Name")
                                .color(pal.text_muted)
                                .strong()
                                .size(12.0),
                        );
                    });
                    widgets::table_cell(ui, cols[1], |ui| {
                        ui.label(
                            RichText::new("Assigned Route")
                                .color(pal.text_muted)
                                .strong()
                                .size(12.0),
                        );
                    });
                    widgets::table_cell_right(ui, cols[2], |_| {});
                });
                for (idx, role) in state.settings.roles.iter_mut().enumerate() {
                    widgets::table_row_frame(
                        ui,
                        full_w,
                        false,
                        idx % 2 == 1,
                        pal,
                        |ui, inner_w| {
                            let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                            widgets::table_cell_center(ui, cols[0], |ui| {
                                if ui
                                    .add_sized(
                                        [cols[0], 26.0],
                                        egui::TextEdit::singleline(&mut role.id)
                                            .vertical_align(Align::Center),
                                    )
                                    .changed()
                                {
                                    state.settings.dirty = true;
                                }
                            });
                            widgets::table_cell_center(ui, cols[1], |ui| {
                                let mut sel_route = role.route.clone();
                                egui::ComboBox::from_id_salt(format!("role_route_{idx}"))
                                    .selected_text(if sel_route.is_empty() {
                                        "(select route)"
                                    } else {
                                        sel_route.as_str()
                                    })
                                    .width(cols[1])
                                    .show_ui(ui, |ui| {
                                        for rid in &route_ids {
                                            ui.selectable_value(&mut sel_route, rid.clone(), rid);
                                        }
                                    });
                                if sel_route != role.route {
                                    role.route = sel_route;
                                    state.settings.dirty = true;
                                }
                            });
                            widgets::table_cell_right(ui, cols[2], |ui| {
                                if widgets::icon_button(
                                    ui,
                                    Icon::Trash,
                                    "Delete role",
                                    true,
                                    26.0,
                                    pal,
                                )
                                .clicked()
                                {
                                    del_role = Some(idx);
                                }
                            });
                        },
                    );
                }
            });
        }
        if let Some(i) = del_role {
            state.settings.roles.remove(i);
            state.settings.dirty = true;
        }
    });
}

/// Shared verification mode selector for local desktop app supervision (used by Settings & Setup).
pub(crate) fn render_desktop_verify_selector(
    ui: &mut Ui,
    verify: &mut modelrelay_core::DesktopVerifyMode,
    pal: &Palette,
) -> bool {
    let mut changed = false;
    widgets::field_label(ui, "BINARY VERIFICATION", pal);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        changed |= ui
            .radio_value(
                verify,
                modelrelay_core::DesktopVerifyMode::Sha256,
                "Strict SHA-256 Pin",
            )
            .on_hover_text("Pins the exact executable SHA-256 digest. App updates require refreshing the hash via Auto-Detect.")
            .changed();
        if modelrelay_core::supports_authenticode()
            || *verify == modelrelay_core::DesktopVerifyMode::Authenticode
        {
            ui.add_enabled_ui(modelrelay_core::supports_authenticode(), |ui| {
                changed |= ui
                    .radio_value(
                        verify,
                        modelrelay_core::DesktopVerifyMode::Authenticode,
                        "Windows Authenticode Signature",
                    )
                    .on_hover_text("Verifies the canonical executable path and trusted Windows Authenticode signature on every launch, allowing signed app updates without manual re-pinning. Still fails closed on unsigned, tampered, moved, or symlinked executables.")
                    .changed();
            });
        }
    });
    let note = match verify {
        modelrelay_core::DesktopVerifyMode::Sha256 => {
            "Verifies exact SHA-256 digest before launch. Frequent backend app updates will require re-running Auto-Detect."
        }
        modelrelay_core::DesktopVerifyMode::Authenticode
            if modelrelay_core::supports_authenticode() =>
        {
            "Verifies trusted Windows Authenticode signature + canonical path before launch. Survives signed backend updates cleanly; fails closed if unsigned or tampered."
        }
        modelrelay_core::DesktopVerifyMode::Authenticode => {
            "Windows Authenticode verification is only available on Windows. Switch to Strict SHA-256 Pin on this platform."
        }
    };
    ui.label(RichText::new(note).color(pal.text_muted).size(11.5));
    changed
}

/// Shared inline text input + right-aligned action button row (used by Settings & Setup).
#[allow(clippy::too_many_arguments)]
pub(crate) fn input_with_button_row(
    ui: &mut Ui,
    value: &mut String,
    hint: &str,
    monospace: bool,
    btn_icon: Icon,
    btn_label: &str,
    btn_width: f32,
    pal: &Palette,
) -> (bool, bool) {
    let mut text_changed = false;
    let mut btn_clicked = false;
    ui.horizontal(|ui| {
        let gap = ui.spacing().item_spacing.x;
        let input_w = (ui.available_width() - btn_width - gap).max(100.0);
        let mut edit = egui::TextEdit::singleline(value)
            .vertical_align(Align::Center)
            .hint_text(hint);
        if monospace {
            edit = edit.font(egui::TextStyle::Monospace);
        }
        text_changed = ui.add_sized([input_w, 28.0], edit).changed();
        btn_clicked = widgets::action_button_sized(
            ui,
            btn_icon,
            btn_label,
            ButtonTone::Default,
            true,
            Some(btn_width),
            28.0,
            pal,
        )
        .clicked();
    });
    (text_changed, btn_clicked)
}

fn render_backend_desktop(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    let backend_plugins: Vec<_> = state
        .settings
        .discovered_plugins
        .iter()
        .filter(|p| {
            p.kind.as_deref() == Some("backend") && p.status == PluginPinStatus::PinnedAndVerified
        })
        .cloned()
        .collect();
    let plugin_default_ep = state
        .settings
        .backend_schema
        .as_ref()
        .and_then(|s| s.default_endpoint);
    let plugin_desktop_preset = state
        .settings
        .backend_schema
        .as_ref()
        .and_then(|s| s.desktop_preset.clone());
    let plugin_supports_desktop = state
        .settings
        .backend_schema
        .as_ref()
        .is_none_or(|s| s.supports_local_desktop);

    // 1. Backend Connection (2-column card matching Relay & Profiles styling)
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Backend Connection")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.add_space(6.0);
            if state.settings.allow_remote_backend {
                widgets::status_pill(ui, "Remote LAN / VPN", pal.pending, false, pal);
            } else {
                widgets::status_pill(ui, "Loopback only", pal.running, false, pal);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(def) = plugin_default_ep {
                    let def_s = def.to_string();
                    if state.settings.endpoint_text.trim() != def_s
                        && widgets::action_button(
                            ui,
                            Icon::Rollback,
                            &format!("Use default ({def_s})"),
                            ButtonTone::Default,
                            true,
                            pal,
                        )
                        .clicked()
                    {
                        state.settings.endpoint_text = def_s;
                        state.settings.dirty = true;
                    }
                }
            });
        });
        ui.label(
            RichText::new(
                "Choose your approved backend plugin and target endpoint. Defaults are provided by the selected plugin.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(10.0);

        let ep_hint = plugin_default_ep
            .map(|e| e.to_string())
            .unwrap_or_else(|| "127.0.0.1:<port>".to_owned());

        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                widgets::field_label(ui, "BACKEND PLUGIN", pal);
                let mut selected = state.settings.backend_plugin.clone();
                let selected_label = if selected.is_empty() {
                    "(none approved)".to_owned()
                } else {
                    backend_plugins
                        .iter()
                        .find(|p| p.id == selected)
                        .map(|p| p.display_label_with_id())
                        .unwrap_or_else(|| selected.clone())
                };
                egui::ComboBox::from_id_salt("settings_backend_plugin")
                    .selected_text(selected_label)
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for bp in &backend_plugins {
                            ui.selectable_value(
                                &mut selected,
                                bp.id.clone(),
                                bp.display_label_with_id(),
                            );
                        }
                    });
                if selected != state.settings.backend_plugin {
                    state.settings.backend_plugin = selected.clone();
                    if let Some(bp) = backend_plugins.iter().find(|p| p.id == selected) {
                        if let Some(ref sha) = bp.pinned_executable_sha256 {
                            state.settings.backend_sha256 = sha.clone();
                        }
                        if !bp.capabilities.iter().any(|c| c == "http_cancel") {
                            state.settings.cancel_mode = modelrelay_core::CancelMode::Drain;
                        }
                    }
                    state.settings.dirty = true;
                    actions.push(UiAction::Enqueue(WorkerCommand::LoadBackendSchema {
                        plugin_id: selected,
                    }));
                }
                if let Some(desc) = backend_plugins
                    .iter()
                    .find(|p| p.id == state.settings.backend_plugin)
                    .and_then(|p| p.description.as_deref())
                {
                    ui.add_space(4.0);
                    ui.label(RichText::new(desc).color(pal.text_muted).size(11.5));
                }
            });
            cols[1].vertical(|ui| {
                widgets::field_label(ui, "ENDPOINT ADDRESS (IP:PORT)", pal);
                if ui
                    .add_sized(
                        [ui.available_width(), 28.0],
                        egui::TextEdit::singleline(&mut state.settings.endpoint_text)
                            .font(egui::TextStyle::Monospace)
                            .vertical_align(Align::Center)
                            .hint_text(&ep_hint),
                    )
                    .changed()
                {
                    state.settings.dirty = true;
                }
            });
        });
    });

    ui.add_space(12.0);

    // 1b. Client Disconnect Handling (Drain vs. Abort)
    let backend_supports_http_cancel = backend_plugins
        .iter()
        .find(|p| p.id == state.settings.backend_plugin)
        .is_some_and(|p| p.capabilities.iter().any(|c| c == "http_cancel"));
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Client Disconnect Handling")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.add_space(6.0);
            match state.settings.cancel_mode {
                modelrelay_core::CancelMode::Drain => {
                    widgets::status_pill(ui, "Drain", pal.text_muted, false, pal);
                }
                modelrelay_core::CancelMode::Abort => {
                    widgets::status_pill(ui, "Abort", pal.accent, false, pal);
                }
            }
        });
        ui.label(
            RichText::new(
                "Choose whether disconnected client streams drain to completion (safe default) or abort upstream and wait for verified backend quiescence.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);
        let mut mode = state.settings.cancel_mode;
        ui.horizontal(|ui| {
            ui.radio_value(
                &mut mode,
                modelrelay_core::CancelMode::Drain,
                "Drain (safe default)",
            );
            ui.add_space(12.0);
            ui.add_enabled_ui(backend_supports_http_cancel, |ui| {
                ui.radio_value(
                    &mut mode,
                    modelrelay_core::CancelMode::Abort,
                    "Abort upstream (requires http_cancel)",
                )
                .on_disabled_hover_text(
                    "The selected backend plugin does not advertise the http_cancel capability.",
                );
            });
        });
        if mode != state.settings.cancel_mode {
            state.settings.cancel_mode = mode;
            state.settings.dirty = true;
        }
        if !backend_supports_http_cancel {
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Upstream abort is unavailable because the selected backend plugin does not advertise http_cancel.",
                )
                .color(pal.text_muted)
                .size(11.5),
            );
        }
    });

    ui.add_space(12.0);

    // 2. Remote Backend Access (separated opt-in card)
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Remote Backend Access")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.add_space(6.0);
            if state.settings.allow_remote_backend {
                widgets::status_pill(ui, "Enabled", pal.pending, false, pal);
            } else {
                widgets::status_pill(ui, "Disabled", pal.text_muted, false, pal);
            }
        });
        ui.label(
            RichText::new(
                "ModelRelay restricts backend traffic to local loopback by default. Enable remote access only on a trusted LAN or private VPN.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);

        let mut allow_remote = state.settings.allow_remote_backend;
        if ui
            .checkbox(&mut allow_remote, "Allow remote backend on LAN or VPN")
            .changed()
        {
            state.settings.set_allow_remote_backend(allow_remote);
        }

        if state.settings.allow_remote_backend {
            ui.add_space(10.0);
            Frame::new()
                .fill(pal.tint(pal.pending, 14))
                .stroke(Stroke::new(1.0_f32, pal.pending))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(
                            "Remote backend traffic is unencrypted. Use only on a trusted LAN or private VPN. Local app supervision is disabled while remote mode is enabled.",
                        )
                        .color(pal.pending)
                        .size(12.0),
                    );
                    ui.add_space(10.0);
                    widgets::field_label(ui, "HOSTNAME LOOKUP (OPTIONAL)", pal);
                    let fallback_port = plugin_default_ep
                        .map(|e| e.port())
                        .or_else(|| {
                            state
                                .settings
                                .endpoint_text
                                .trim()
                                .parse::<SocketAddr>()
                                .ok()
                                .map(|a| a.port())
                        })
                        .unwrap_or(8080);
                    let (_, lookup_clicked) = input_with_button_row(
                        ui,
                        &mut state.settings.hostname_input,
                        "workstation.lan:port",
                        true,
                        Icon::Search,
                        "Look up IP",
                        116.0,
                        pal,
                    );
                    if lookup_clicked {
                        actions.push(UiAction::Enqueue(WorkerCommand::ResolveHostname {
                            hostname: state.settings.hostname_input.clone(),
                            default_port: fallback_port,
                        }));
                    }
                    if let Some((ok, ref msg)) = state.settings.resolved_ip_msg {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(msg)
                                .color(if ok { pal.running } else { pal.error })
                                .size(12.0),
                        );
                    }
                });
        }
    });

    ui.add_space(12.0);

    // 3. Local Backend App Supervision (dedicated card with inset Launch & Graceful Close panels)
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Local Backend App Supervision")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.add_space(6.0);
            if state.settings.allow_remote_backend {
                widgets::status_pill(ui, "Unavailable (remote)", pal.text_muted, false, pal);
            } else if state.settings.desktop_enabled {
                widgets::status_pill(ui, "Enabled", pal.running, false, pal);
            } else {
                widgets::status_pill(ui, "Optional", pal.text_muted, false, pal);
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !state.settings.allow_remote_backend
                    && let Some(ref preset) = plugin_desktop_preset
                    && widgets::action_button(
                        ui,
                        Icon::Search,
                        "Auto-Detect",
                        ButtonTone::Primary,
                        true,
                        pal,
                    )
                    .on_hover_text(
                        "Locate the backend app and CLI automatically, compute digests, and fill in launch/stop settings",
                    )
                    .clicked()
                {
                    let ep = state
                        .settings
                        .endpoint_text
                        .trim()
                        .parse::<SocketAddr>()
                        .ok()
                        .or(plugin_default_ep);
                    actions.push(UiAction::Enqueue(WorkerCommand::AutoDetectDesktop {
                        preset: preset.clone(),
                        endpoint: ep,
                        for_setup: false,
                    }));
                }
            });
        });
        ui.label(
            RichText::new(
                "Backend plugins communicate with a running server. Enable supervision if you want ModelRelay to launch your local backend app on Start and gracefully stop it on Stop.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);

        if state.settings.allow_remote_backend {
            ui.label(
                RichText::new("Unavailable while remote backend access is enabled.")
                    .color(pal.text_muted)
                    .size(12.0),
            );
            return;
        }
        if !plugin_supports_desktop && !state.settings.desktop_enabled {
            ui.label(
                RichText::new(
                    "The selected backend plugin does not use a local desktop application.",
                )
                .color(pal.text_muted)
                .size(12.0),
            );
            ui.add_space(4.0);
        }

        if ui
            .checkbox(
                &mut state.settings.desktop_enabled,
                "Auto-launch local backend app on Start",
            )
            .changed()
        {
            state.settings.dirty = true;
        }

        if let Some((ok, ref msg)) = state.settings.desktop_detect_msg {
            ui.add_space(6.0);
            ui.label(
                RichText::new(msg)
                    .color(if ok { pal.running } else { pal.error })
                    .size(12.0),
            );
        }

        if state.settings.desktop_enabled {
            ui.add_space(10.0);

            // Inset panel 1: Launch Policy
            Frame::new()
                .fill(pal.bg_canvas)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    widgets::header_row(ui, |ui| {
                        ui.label(
                            RichText::new("Launch Policy")
                                .color(pal.text_primary)
                                .strong()
                                .size(13.0),
                        );
                        if state.settings.desktop_verify
                            == modelrelay_core::DesktopVerifyMode::Sha256
                            && !state.settings.desktop_sha256.is_empty()
                        {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "SHA-256: {}…",
                                        &state.settings.desktop_sha256
                                            [..16.min(state.settings.desktop_sha256.len())]
                                    ))
                                    .monospace()
                                    .color(pal.text_muted)
                                    .size(11.0),
                                );
                            });
                        } else if state.settings.desktop_verify
                            == modelrelay_core::DesktopVerifyMode::Authenticode
                        {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                widgets::status_pill(ui, "Authenticode", pal.accent, false, pal);
                            });
                        }
                    });
                    ui.add_space(8.0);
                    if render_desktop_verify_selector(ui, &mut state.settings.desktop_verify, pal) {
                        state.settings.dirty = true;
                    }
                    ui.add_space(10.0);

                    widgets::field_label(ui, "EXECUTABLE PATH", pal);
                    let (exe_changed, browse_clicked) = input_with_button_row(
                        ui,
                        &mut state.settings.desktop_image,
                        "Select local backend executable",
                        true,
                        Icon::Folder,
                        "Browse…",
                        104.0,
                        pal,
                    );
                    if exe_changed {
                        state.settings.dirty = true;
                    }
                    if browse_clicked
                        && let Some(path) =
                            picker.pick_file("Select backend executable", "Executable", &["exe"])
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::HashExecutable {
                            path,
                            target: HashTarget::SettingsDesktop,
                        }));
                    }

                    ui.add_space(10.0);
                    widgets::field_label(ui, "LAUNCH FLAGS (--FLAG ONLY)", pal);
                    if ui
                        .add_sized(
                            [ui.available_width(), 28.0],
                            egui::TextEdit::singleline(&mut state.settings.desktop_launch_args)
                                .font(egui::TextStyle::Monospace)
                                .vertical_align(Align::Center)
                                .hint_text("optional flags, e.g. --minimized"),
                        )
                        .changed()
                    {
                        state.settings.dirty = true;
                    }
                });

            ui.add_space(10.0);

            // Inset panel 2: Graceful Close & Service Control
            Frame::new()
                .fill(pal.bg_canvas)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    widgets::header_row(ui, |ui| {
                        if ui
                            .checkbox(
                                &mut state.settings.desktop_close_enabled,
                                RichText::new("Allow graceful close & service control when idle")
                                    .color(pal.text_primary)
                                    .strong()
                                    .size(13.0),
                            )
                            .changed()
                        {
                            state.settings.dirty = true;
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if state.settings.desktop_close_enabled
                                && !state.settings.desktop_probe_sha256.is_empty()
                            {
                                ui.label(
                                    RichText::new(format!(
                                        "Probe SHA-256: {}…",
                                        &state.settings.desktop_probe_sha256
                                            [..16.min(state.settings.desktop_probe_sha256.len())]
                                    ))
                                    .monospace()
                                    .color(pal.text_muted)
                                    .size(11.0),
                                );
                            }
                        });
                    });

                    if state.settings.desktop_close_enabled {
                        ui.add_space(10.0);

                        widgets::field_label(ui, "PROBE / CLI EXECUTABLE", pal);
                        let (probe_changed, probe_browse) = input_with_button_row(
                            ui,
                            &mut state.settings.desktop_probe_image,
                            "Select local CLI / probe executable",
                            true,
                            Icon::Folder,
                            "Browse…",
                            104.0,
                            pal,
                        );
                        if probe_changed {
                            state.settings.dirty = true;
                        }
                        if probe_browse
                            && let Some(path) =
                                picker.pick_file("Select probe executable", "Executable", &["exe"])
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::HashExecutable {
                                path,
                                target: HashTarget::SettingsProbe,
                            }));
                        }

                        ui.add_space(10.0);
                        ui.columns(2, |cols| {
                            cols[0].vertical(|ui| {
                                widgets::field_label(ui, "PROBE ARGUMENTS", pal);
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 28.0],
                                        egui::TextEdit::singleline(
                                            &mut state.settings.desktop_probe_args,
                                        )
                                        .font(egui::TextStyle::Monospace)
                                        .vertical_align(Align::Center)
                                        .hint_text("CLI arguments"),
                                    )
                                    .changed()
                                {
                                    state.settings.dirty = true;
                                }
                            });
                            cols[1].vertical(|ui| {
                                widgets::field_label(ui, "WINDOW CLASS", pal);
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 28.0],
                                        egui::TextEdit::singleline(
                                            &mut state.settings.desktop_window_class,
                                        )
                                        .font(egui::TextStyle::Monospace)
                                        .vertical_align(Align::Center)
                                        .hint_text("optional window class"),
                                    )
                                    .changed()
                                {
                                    state.settings.dirty = true;
                                }
                            });
                        });

                        ui.add_space(12.0);
                        ui.separator();
                        ui.add_space(10.0);

                        ui.columns(3, |cols| {
                            cols[0].vertical(|ui| {
                                widgets::field_label(ui, "SERVICE STATUS ARGS", pal);
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 28.0],
                                        egui::TextEdit::singleline(
                                            &mut state.settings.desktop_service_status,
                                        )
                                        .font(egui::TextStyle::Monospace)
                                        .vertical_align(Align::Center)
                                        .hint_text("optional status command"),
                                    )
                                    .changed()
                                {
                                    state.settings.dirty = true;
                                }
                            });
                            cols[1].vertical(|ui| {
                                widgets::field_label(ui, "SERVICE START ARGS", pal);
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 28.0],
                                        egui::TextEdit::singleline(
                                            &mut state.settings.desktop_service_start,
                                        )
                                        .font(egui::TextStyle::Monospace)
                                        .vertical_align(Align::Center)
                                        .hint_text("optional start command"),
                                    )
                                    .changed()
                                {
                                    state.settings.dirty = true;
                                }
                            });
                            cols[2].vertical(|ui| {
                                widgets::field_label(ui, "SERVICE STOP ARGS", pal);
                                if ui
                                    .add_sized(
                                        [ui.available_width(), 28.0],
                                        egui::TextEdit::singleline(
                                            &mut state.settings.desktop_service_stop,
                                        )
                                        .font(egui::TextStyle::Monospace)
                                        .vertical_align(Align::Center)
                                        .hint_text("optional stop command"),
                                    )
                                    .changed()
                                {
                                    state.settings.dirty = true;
                                }
                            });
                        });
                    }
                });
        }
    });
}

fn render_app_updates(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    crate::views::updates::render_updates_card(ui, state, pal, actions);
    ui.add_space(12.0);
    render_login_companion_card(ui, state, pal, actions);
}

fn render_login_companion_card(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    widgets::card(ui, pal, |ui| {
        let preview_opt = state.settings.autostart.preview.clone();
        let (pill_label, pill_color) = match preview_opt.as_ref() {
            None if state.settings.autostart.loading => ("Checking…", pal.pending),
            None => ("Unchecked", pal.text_muted),
            Some(p) => match p.status {
                AutostartStatusKind::NotInstalled => ("Not installed", pal.text_muted),
                AutostartStatusKind::Installed if p.approval == OsApprovalState::DisabledByOs => {
                    ("Disabled in Startup Apps", pal.pending)
                }
                AutostartStatusKind::Installed if !p.target_exe_exists => {
                    ("Executable missing", pal.error)
                }
                AutostartStatusKind::Installed => ("Enabled at login", pal.running),
                AutostartStatusKind::RemovedExternally => ("Removed externally", pal.pending),
                AutostartStatusKind::ConflictExternal => ("Conflict", pal.error),
                AutostartStatusKind::UnsupportedPlatform => ("Unsupported OS", pal.text_muted),
            },
        };

        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Login Companion")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.add_space(6.0);
            widgets::status_pill(ui, pill_label, pill_color, false, pal);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(
                    ui,
                    Icon::Refresh,
                    "Refresh live OS login startup status",
                    !state.settings.autostart.loading,
                    26.0,
                    pal,
                )
                .clicked()
                {
                    state.settings.autostart.synced_from_os = false;
                    actions.push(UiAction::Enqueue(WorkerCommand::LoadAutostartStatus));
                }
            });
        });
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Optionally launch the sleeping tray companion when you sign in (per-user, reversible, zero admin elevation, never auto-loads a model).",
                )
                .color(pal.text_muted)
                .size(12.0),
            )
            .wrap(),
        );

        if let Some((ok, ref msg)) = state.settings.autostart.msg {
            ui.add_space(8.0);
            let tone_color = if ok { pal.running } else { pal.error };
            Frame::new()
                .fill(pal.tint(tone_color, 14))
                .stroke(Stroke::new(1.0_f32, tone_color))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(msg).color(tone_color).size(12.0));
                });
        }

        let Some(preview) = preview_opt else {
            ui.add_space(8.0);
            ui.label(
                RichText::new("Inspecting live OS login startup status…")
                    .color(pal.text_muted)
                    .size(12.0),
            );
            return;
        };

        if let Some(ref adv) = preview.advisory {
            ui.add_space(8.0);
            let adv_color = match preview.status {
                AutostartStatusKind::ConflictExternal => pal.error,
                AutostartStatusKind::Installed if !preview.target_exe_exists => pal.error,
                _ => pal.pending,
            };
            Frame::new()
                .fill(pal.tint(adv_color, 14))
                .stroke(Stroke::new(1.0_f32, adv_color))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(adv).color(adv_color).size(12.0));
                });
        }

        ui.add_space(10.0);
        Frame::new()
            .fill(pal.bg_canvas)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                widgets::field_label(ui, "TARGET REGISTRATION", pal);
                ui.label(
                    RichText::new(format!("{} ({})", preview.target, preview.platform))
                        .monospace()
                        .color(pal.text_primary)
                        .size(11.5),
                );
                if let Some(ref entry) = preview.current_entry {
                    ui.add_space(6.0);
                    widgets::field_label(ui, "CURRENT OS ENTRY", pal);
                    ui.label(
                        RichText::new(entry)
                            .monospace()
                            .color(pal.text_secondary)
                            .size(11.5),
                    );
                }
                if preview.transaction > 0 {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "Receipt transaction #{} · 1-step rollback {}",
                            preview.transaction,
                            if preview.reversible {
                                "available"
                            } else {
                                "unavailable"
                            }
                        ))
                        .color(pal.text_muted)
                        .size(11.0),
                    );
                }
            });

        if preview.status == AutostartStatusKind::UnsupportedPlatform {
            return;
        }

        let can_edit = matches!(
            preview.status,
            AutostartStatusKind::NotInstalled | AutostartStatusKind::Installed
        );
        if can_edit {
            ui.add_space(10.0);
            widgets::field_label(ui, "SIGN-IN BEHAVIOR", pal);
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut state.settings.autostart.draft_start_relay,
                    false,
                    "Tray companion only (default)",
                );
                ui.add_space(12.0);
                ui.radio_value(
                    &mut state.settings.autostart.draft_start_relay,
                    true,
                    "Tray + start relay daemon on sign-in",
                );
            });
            if state.settings.autostart.draft_start_relay {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(
                        "Starts the background relay once at sign-in when Stopped or recoverable (never loads a model automatically; requires a valid operator configuration).",
                    )
                    .color(pal.text_muted)
                    .size(11.5),
                );
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.checkbox(
                    &mut state.settings.autostart.draft_custom_port,
                    "Pin explicit listener port",
                );
                if state.settings.autostart.draft_custom_port {
                    ui.add_sized(
                        [90.0, 26.0],
                        egui::TextEdit::singleline(&mut state.settings.autostart.draft_port_text)
                            .font(egui::TextStyle::Monospace)
                            .vertical_align(Align::Center)
                            .hint_text("1236"),
                    );
                } else {
                    ui.label(
                        RichText::new(format!("(uses default port {})", state.port))
                            .color(pal.text_muted)
                            .size(11.5),
                    );
                }
            });

            if state.settings.autostart.draft_start_relay {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Optional start delay (seconds):")
                            .color(pal.text_secondary)
                            .size(12.0),
                    );
                    ui.add(
                        egui::DragValue::new(&mut state.settings.autostart.draft_delay_secs)
                            .range(0..=MAX_DELAY_SECS)
                            .suffix(" s"),
                    );
                });
            }
        }

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            let busy = state.settings.autostart.loading;
            match preview.status {
                AutostartStatusKind::NotInstalled => {
                    if widgets::action_button(
                        ui,
                        Icon::Check,
                        "Install…",
                        ButtonTone::Primary,
                        !busy,
                        pal,
                    )
                    .clicked()
                    {
                        match state.settings.autostart.build_options() {
                            Ok(options) => {
                                state.settings.autostart.loading = true;
                                actions.push(UiAction::Enqueue(WorkerCommand::PrepareAutostart {
                                    action: AutostartAction::Install,
                                    options,
                                    for_confirm: true,
                                }));
                            }
                            Err(err) => state.settings.autostart.msg = Some((false, err)),
                        }
                    }
                    if preview.reversible
                        && widgets::action_button(
                            ui,
                            Icon::Rollback,
                            "Rollback…",
                            ButtonTone::Default,
                            !busy,
                            pal,
                        )
                        .clicked()
                    {
                        state.settings.autostart.loading = true;
                        actions.push(UiAction::Enqueue(WorkerCommand::PrepareAutostart {
                            action: AutostartAction::Rollback,
                            options: AutostartOptions::default(),
                            for_confirm: true,
                        }));
                    }
                }
                AutostartStatusKind::Installed => {
                    if widgets::action_button(
                        ui,
                        Icon::Update,
                        "Update…",
                        ButtonTone::Primary,
                        !busy,
                        pal,
                    )
                    .clicked()
                    {
                        match state.settings.autostart.build_options() {
                            Ok(options) => {
                                state.settings.autostart.loading = true;
                                actions.push(UiAction::Enqueue(WorkerCommand::PrepareAutostart {
                                    action: AutostartAction::Update,
                                    options,
                                    for_confirm: true,
                                }));
                            }
                            Err(err) => state.settings.autostart.msg = Some((false, err)),
                        }
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Trash,
                        "Uninstall…",
                        ButtonTone::Danger,
                        !busy,
                        pal,
                    )
                    .clicked()
                    {
                        state.settings.autostart.loading = true;
                        actions.push(UiAction::Enqueue(WorkerCommand::PrepareAutostart {
                            action: AutostartAction::Uninstall,
                            options: AutostartOptions::default(),
                            for_confirm: true,
                        }));
                    }
                    if preview.reversible
                        && widgets::action_button(
                            ui,
                            Icon::Rollback,
                            "Rollback…",
                            ButtonTone::Default,
                            !busy,
                            pal,
                        )
                        .clicked()
                    {
                        state.settings.autostart.loading = true;
                        actions.push(UiAction::Enqueue(WorkerCommand::PrepareAutostart {
                            action: AutostartAction::Rollback,
                            options: AutostartOptions::default(),
                            for_confirm: true,
                        }));
                    }
                }
                AutostartStatusKind::RemovedExternally => {
                    if widgets::action_button(
                        ui,
                        Icon::Trash,
                        "Clear Stale Receipt…",
                        ButtonTone::Danger,
                        !busy,
                        pal,
                    )
                    .clicked()
                    {
                        state.settings.autostart.loading = true;
                        actions.push(UiAction::Enqueue(WorkerCommand::PrepareAutostart {
                            action: AutostartAction::Uninstall,
                            options: AutostartOptions::default(),
                            for_confirm: true,
                        }));
                    }
                }
                AutostartStatusKind::ConflictExternal
                | AutostartStatusKind::UnsupportedPlatform => {}
            }
        });
    });
}

fn render_integrations(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    let provider_plugins: Vec<_> = state
        .settings
        .discovered_plugins
        .iter()
        .filter(|p| {
            p.status == PluginPinStatus::PinnedAndVerified
                && p.kind.as_deref() != Some("backend")
                && p.capabilities.iter().any(|c| c == "provider")
        })
        .cloned()
        .collect();
    let mcp_plugins: Vec<_> = state
        .settings
        .discovered_plugins
        .iter()
        .filter(|p| {
            p.status == PluginPinStatus::PinnedAndVerified
                && p.kind.as_deref() != Some("backend")
                && p.capabilities.iter().any(|c| c == "mcp_config")
        })
        .cloned()
        .collect();
    let selected_plugin = state
        .settings
        .discovered_plugins
        .iter()
        .find(|p| p.id == state.settings.selected_integration)
        .cloned();

    // 1. Target Plugin Selection (2-column chip selector card matching Relay & Profiles)
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Client & Tool Integrations")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            if let Some(ref sel) = selected_plugin {
                ui.add_space(6.0);
                widgets::status_pill(ui, sel.display_title(), pal.accent, false, pal);
            }
        });
        ui.label(
            RichText::new(
                "Select an approved provider or host plugin to preview changes, install managed configuration, or view guided MCP steps.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(10.0);

        ui.columns(2, |cols| {
            cols[0].vertical(|ui| {
                widgets::field_label(ui, "LLM PROVIDERS", pal);
                if provider_plugins.is_empty() {
                    ui.label(
                        RichText::new("No approved provider plugins.")
                            .color(pal.text_muted)
                            .size(12.0),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for p in &provider_plugins {
                            let resp = widgets::chip_tab(
                                ui,
                                p.display_title(),
                                state.settings.selected_integration == p.id,
                                pal,
                            );
                            let resp = if let Some(ref desc) = p.description {
                                resp.on_hover_text(format!(
                                    "{} ({})\n{desc}",
                                    p.display_title(),
                                    p.id
                                ))
                            } else {
                                resp.on_hover_text(&p.id)
                            };
                            if resp.clicked() {
                                state.settings.selected_integration = p.id.clone();
                                state.settings.integration_preview = None;
                            }
                        }
                    });
                }
            });
            cols[1].vertical(|ui| {
                widgets::field_label(ui, "MCP HOSTS", pal);
                if mcp_plugins.is_empty() {
                    ui.label(
                        RichText::new("No approved MCP host plugins.")
                            .color(pal.text_muted)
                            .size(12.0),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for p in &mcp_plugins {
                            let resp = widgets::chip_tab(
                                ui,
                                p.display_title(),
                                state.settings.selected_integration == p.id,
                                pal,
                            );
                            let resp = if let Some(ref desc) = p.description {
                                resp.on_hover_text(format!(
                                    "{} ({})\n{desc}",
                                    p.display_title(),
                                    p.id
                                ))
                            } else {
                                resp.on_hover_text(&p.id)
                            };
                            if resp.clicked() {
                                state.settings.selected_integration = p.id.clone();
                                state.settings.integration_preview = None;
                            }
                        }
                    });
                }
            });
        });
    });

    ui.add_space(12.0);

    // 2. Integration Options & Actions (structured inset form + cleanly separated action bar)
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Integration Options")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            if let Some(ref sel) = selected_plugin {
                ui.add_space(6.0);
                if let Some(ref kind) = sel.kind {
                    widgets::plugin_kind_pill(ui, kind, pal);
                }
                if let Some(ref ver) = sel.version {
                    widgets::status_pill(ui, &format!("v{ver}"), pal.text_muted, false, pal);
                }
            }
        });
        if let Some(ref desc) = selected_plugin.as_ref().and_then(|s| s.description.clone()) {
            ui.label(RichText::new(desc).color(pal.text_secondary).size(12.0));
        } else {
            ui.label(
                RichText::new(
                    "Configure delivery scope, relay endpoint URL, and optional path overrides before previewing or applying.",
                )
                .color(pal.text_muted)
                .size(12.0),
            );
        }
        ui.add_space(8.0);

        Frame::new()
            .fill(pal.bg_canvas)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());

                // Row 1: Delivery Scope & Optional MCP Role
                ui.columns(2, |cols| {
                    cols[0].vertical(|ui| {
                        widgets::field_label(ui, "DELIVERY SCOPE", pal);
                        ui.horizontal_wrapped(|ui| {
                            for (t, lbl) in [
                                (ProviderTarget::All, "Provider + MCP"),
                                (ProviderTarget::Provider, "Provider only"),
                                (ProviderTarget::Mcp, "MCP only"),
                            ] {
                                if widgets::chip_tab(
                                    ui,
                                    lbl,
                                    state.settings.integration_target == t,
                                    pal,
                                )
                                .clicked()
                                {
                                    state.settings.integration_target = t;
                                }
                            }
                        });
                    });
                    cols[1].vertical(|ui| {
                        widgets::field_label(ui, "MCP ROLE (OPTIONAL)", pal);
                        ui.add_sized(
                            [ui.available_width(), 28.0],
                            egui::TextEdit::singleline(&mut state.settings.integration_mcp_role)
                                .vertical_align(Align::Center)
                                .hint_text("optional role override"),
                        );
                    });
                });

                ui.add_space(12.0);

                // Row 2: Relay URL & Config File Override
                ui.columns(2, |cols| {
                    cols[0].vertical(|ui| {
                        widgets::field_label(ui, "RELAY ENDPOINT URL", pal);
                        ui.add_sized(
                            [ui.available_width(), 28.0],
                            egui::TextEdit::singleline(&mut state.settings.integration_relay_url)
                                .font(egui::TextStyle::Monospace)
                                .vertical_align(Align::Center)
                                .hint_text("http://127.0.0.1:1236/v1"),
                        );
                    });
                    cols[1].vertical(|ui| {
                        widgets::field_label(ui, "CONFIG FILE OVERRIDE (OPTIONAL)", pal);
                        let (_, browse_clicked) = input_with_button_row(
                            ui,
                            &mut state.settings.integration_config_path,
                            "auto-detected default path",
                            true,
                            Icon::Folder,
                            "Browse…",
                            104.0,
                            pal,
                        );
                        if browse_clicked
                            && let Some(p) =
                                picker.pick_file("Select integration config", "JSON", &["json"])
                        {
                            state.settings.integration_config_path = p.display().to_string();
                        }
                    });
                });
            });

        ui.add_space(10.0);

        let has_sel = !state.settings.selected_integration.is_empty();
        let opts = build_provider_opts(&state.settings);
        widgets::header_row(ui, |ui| {
            if widgets::action_button(
                ui,
                Icon::Rollback,
                "Rollback…",
                ButtonTone::Default,
                has_sel,
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::Enqueue(WorkerCommand::PrepareIntegration {
                    action: ProviderAction::Rollback,
                    options: opts.clone(),
                    for_confirm: true,
                    for_setup: false,
                }));
            }
            if widgets::action_button(
                ui,
                Icon::Trash,
                "Uninstall…",
                ButtonTone::Danger,
                has_sel,
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::Enqueue(WorkerCommand::PrepareIntegration {
                    action: ProviderAction::Uninstall,
                    options: opts.clone(),
                    for_confirm: true,
                    for_setup: false,
                }));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::action_button(
                    ui,
                    Icon::Update,
                    "Install / Update…",
                    if has_sel {
                        ButtonTone::Primary
                    } else {
                        ButtonTone::Default
                    },
                    has_sel,
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::PrepareIntegration {
                        action: ProviderAction::Update,
                        options: opts.clone(),
                        for_confirm: true,
                        for_setup: false,
                    }));
                }
                if widgets::action_button(ui, Icon::Eye, "Plan", ButtonTone::Default, has_sel, pal)
                    .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::PrepareIntegration {
                        action: ProviderAction::Plan,
                        options: opts,
                        for_confirm: false,
                        for_setup: false,
                    }));
                }
            });
        });

        if let Some((ok, ref msg)) = state.settings.integration_msg {
            ui.add_space(10.0);
            let tint_col = if ok { pal.running } else { pal.error };
            Frame::new()
                .fill(pal.tint(tint_col, 14))
                .stroke(Stroke::new(1.0_f32, tint_col))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(msg).color(tint_col).size(12.0));
                });
        }
    });
}

pub fn render_guided_manual_card(
    ctx: &egui::Context,
    ui: &mut Ui,
    mode: &McpDeliveryMode,
    pal: &Palette,
) {
    if let McpDeliveryMode::GuidedManual {
        title,
        steps,
        command_args,
        snippet_json,
        cli_command,
        verify_hint,
    } = mode
    {
        ui.label(RichText::new(title).strong().size(14.0));
        ui.add_space(6.0);
        for (i, step) in steps.iter().enumerate() {
            ui.label(
                RichText::new(format!("{}. {step}", i + 1))
                    .color(pal.text_primary)
                    .size(12.5),
            );
            ui.add_space(3.0);
        }
        if !command_args.is_empty() {
            ui.add_space(6.0);
            ui.label(
                RichText::new(format!("Command: {}", command_args.join(" ")))
                    .monospace()
                    .color(pal.text_secondary)
                    .size(12.0),
            );
        }
        if let Some(cmd) = cli_command {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(cmd).monospace().size(12.0));
                if widgets::icon_button(ui, Icon::Copy, "Copy command", true, 24.0, pal).clicked() {
                    ctx.copy_text(cmd.clone());
                }
            });
        }
        if let Some(snippet) = snippet_json
            && !snippet.is_empty()
        {
            ui.add_space(8.0);
            let mut copy_buf = snippet.clone();
            ui.add(
                egui::TextEdit::multiline(&mut copy_buf)
                    .code_editor()
                    .desired_rows(8)
                    .desired_width(ui.available_width()),
            );
            ui.add_space(6.0);
            if widgets::action_button(
                ui,
                Icon::Copy,
                "Copy JSON snippet",
                ButtonTone::Default,
                true,
                pal,
            )
            .clicked()
            {
                ctx.copy_text(snippet.clone());
            }
        }
        if let Some(hint) = verify_hint
            && !hint.is_empty()
        {
            ui.add_space(8.0);
            ui.label(RichText::new(hint).color(pal.text_muted).size(12.0));
        }
    }
}

fn render_plugins_pins(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    _actions: &mut Vec<UiAction>,
) {
    if let Some((ok, ref msg)) = state.settings.plugins_msg {
        ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
        ui.add_space(6.0);
    }

    let list = state.settings.discovered_plugins.clone();
    let approved_count = list
        .iter()
        .filter(|p| p.status == PluginPinStatus::PinnedAndVerified)
        .count();
    let issue_count = list
        .iter()
        .filter(|p| {
            matches!(
                p.status,
                PluginPinStatus::HashMismatch
                    | PluginPinStatus::Missing
                    | PluginPinStatus::InvalidManifest
            )
        })
        .count();
    let unpinned_count = list
        .iter()
        .filter(|p| p.status == PluginPinStatus::Unpinned)
        .count();

    // Compact summary bar (no redundant outer category card — matches Projects card list directly).
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), 24.0),
        Layout::right_to_left(Align::Center),
        |ui| {
            ui.set_min_height(24.0);
            if issue_count > 0 {
                widgets::status_pill(
                    ui,
                    &format!("{issue_count} needs attention"),
                    pal.error,
                    true,
                    pal,
                );
            }
            if unpinned_count > 0 {
                widgets::status_pill(
                    ui,
                    &format!("{unpinned_count} unapproved"),
                    pal.pending,
                    false,
                    pal,
                );
            }
            if !list.is_empty() {
                widgets::status_pill(
                    ui,
                    &format!("{approved_count} approved"),
                    pal.running,
                    approved_count > 0,
                    pal,
                );
            }
            ui.add_space(8.0);
            let left_w = ui.available_width().max(80.0);
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, 24.0),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.set_min_height(24.0);
                    ui.set_max_width(left_w);
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Review and approve each plugin before ModelRelay allows it to run. Hover any capability badge for details.",
                            )
                            .color(pal.text_muted)
                            .size(12.0),
                        )
                        .truncate(),
                    );
                },
            );
        },
    );
    ui.add_space(8.0);

    if list.is_empty() {
        widgets::card(ui, pal, |ui| {
            ui.label(
                RichText::new("No plugins found under plugins/.")
                    .color(pal.text_muted)
                    .size(12.0),
            );
        });
    } else {
        for (idx, p) in list.into_iter().enumerate() {
            if idx > 0 {
                ui.add_space(8.0);
            }
            let (st_lbl, st_col, st_dot) = match p.status {
                PluginPinStatus::PinnedAndVerified => ("Approved", pal.running, true),
                PluginPinStatus::Unpinned => ("Not approved", pal.stopped, false),
                PluginPinStatus::HashMismatch => ("Changed", pal.error, true),
                PluginPinStatus::Missing => ("Missing", pal.error, true),
                PluginPinStatus::InvalidManifest => ("Invalid", pal.error, true),
            };
            let has_problem = matches!(
                p.status,
                PluginPinStatus::HashMismatch
                    | PluginPinStatus::Missing
                    | PluginPinStatus::InvalidManifest
            );
            let frame_stroke = if has_problem {
                pal.tint(pal.error, if pal.dark { 105 } else { 130 })
            } else {
                pal.border
            };

            Frame::new()
                .fill(pal.bg_card)
                .stroke(Stroke::new(1.0_f32, frame_stroke))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());

                        // Header row: status + action pinned right; flush-left Display Name + Type pill
                        // + uniform-proportional `id · vX.Y.Z · by Author` (with `.truncate()`) on ONE
                        // aligned row so body spacing matches 100% and narrow widths never clip.
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), 28.0),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                ui.set_min_height(28.0);
                                match p.status {
                                    PluginPinStatus::Unpinned | PluginPinStatus::HashMismatch => {
                                        let lbl = if p.status == PluginPinStatus::HashMismatch {
                                            "Re-approve…"
                                        } else {
                                            "Approve…"
                                        };
                                        if widgets::action_button(
                                            ui,
                                            Icon::Shield,
                                            lbl,
                                            ButtonTone::Primary,
                                            true,
                                            pal,
                                        )
                                        .clicked()
                                        {
                                            state.settings.pending_pin_confirm =
                                                Some((p.id.clone(), true));
                                        }
                                    }
                                    PluginPinStatus::PinnedAndVerified
                                    | PluginPinStatus::Missing => {
                                        if widgets::action_button(
                                            ui,
                                            Icon::Close,
                                            "Revoke…",
                                            ButtonTone::Default,
                                            true,
                                            pal,
                                        )
                                        .clicked()
                                        {
                                            state.settings.pending_pin_confirm =
                                                Some((p.id.clone(), false));
                                        }
                                    }
                                    PluginPinStatus::InvalidManifest => {}
                                }
                                widgets::status_pill(ui, st_lbl, st_col, st_dot, pal);
                                ui.add_space(8.0);

                                let left_w = ui.available_width().max(80.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(left_w, 28.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.set_min_height(28.0);
                                        ui.set_max_width(left_w);
                                        ui.label(
                                            RichText::new(p.display_title())
                                                .color(pal.text_primary)
                                                .strong()
                                                .size(13.5),
                                        );
                                        if let Some(kind) =
                                            p.kind.as_deref().or(p.pinned_kind.as_deref())
                                        {
                                            widgets::plugin_kind_pill(ui, kind, pal);
                                        }
                                        let show_id =
                                            p.display_name.as_deref().is_some_and(|n| n != p.id);
                                        if show_id || p.version.is_some() || p.author.is_some() {
                                            let mut job = egui::text::LayoutJob::default();
                                            let font = egui::FontId::proportional(12.0);
                                            let fmt_id = egui::TextFormat::simple(
                                                font.clone(),
                                                pal.text_secondary,
                                            );
                                            let fmt_muted =
                                                egui::TextFormat::simple(font, pal.text_muted);
                                            let mut first = true;
                                            if show_id {
                                                job.append(&p.id, 0.0, fmt_id);
                                                first = false;
                                            }
                                            if let Some(ref ver) = p.version {
                                                if !first {
                                                    job.append(" · ", 0.0, fmt_muted.clone());
                                                }
                                                job.append(
                                                    &format!("v{ver}"),
                                                    0.0,
                                                    fmt_muted.clone(),
                                                );
                                                first = false;
                                            }
                                            if let Some(ref author) = p.author {
                                                if !first {
                                                    job.append(" · ", 0.0, fmt_muted.clone());
                                                }
                                                job.append(&format!("by {author}"), 0.0, fmt_muted);
                                            }
                                            ui.add(egui::Label::new(job).truncate());
                                        }
                                    },
                                );
                            },
                        );

                        // Description or problem callout.
                        if let Some(ref detail) = p.detail {
                            ui.add_space(4.0);
                            Frame::new()
                                .fill(pal.tint(pal.error, 16))
                                .stroke(Stroke::new(1.0_f32, pal.tint(pal.error, 90)))
                                .corner_radius(CornerRadius::same(3))
                                .inner_margin(Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(RichText::new(detail).color(pal.error).size(11.5));
                                });
                        }
                        if let Some(ref desc) = p.description {
                            ui.add_space(4.0);
                            ui.label(RichText::new(desc).color(pal.text_secondary).size(12.0));
                        } else if !matches!(
                            p.status,
                            PluginPinStatus::InvalidManifest | PluginPinStatus::Missing
                        ) {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new("No description provided by plugin manifest.")
                                    .color(pal.text_muted)
                                    .size(11.5),
                            );
                        }

                        // User-friendly capability chips sorted by salience.
                        if !p.capabilities.is_empty() {
                            ui.add_space(7.0);
                            widgets::capability_chip_strip(ui, &p.capabilities, pal);
                        }

                        // Technical footer strip: binary · click-to-copy SHA-256 · optional homepage link,
                        // all sharing identical 11.5 proportional font & Align::Center row alignment.
                        let has_footer = p.executable.is_some()
                            || p.executable_sha256.is_some()
                            || p.homepage.is_some();
                        if has_footer {
                            ui.add_space(7.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                let mut need_sep = false;
                                if let Some(ref exe) = p.executable {
                                    ui.label(
                                        RichText::new(exe)
                                            .color(pal.text_muted)
                                            .size(11.5),
                                    );
                                    need_sep = true;
                                }
                                if let Some(ref sha) = p.executable_sha256 {
                                    if need_sep {
                                        ui.label(
                                            RichText::new("·")
                                                .color(pal.text_muted)
                                                .size(11.5),
                                        );
                                    }
                                    let short = &sha[..12.min(sha.len())];
                                    let tip = match p.manifest_sha256.as_deref() {
                                        Some(msha) => format!(
                                            "Binary SHA-256:\n{sha}\n\nManifest SHA-256:\n{msha}\n\nClick to copy binary SHA-256"
                                        ),
                                        None => format!(
                                            "Binary SHA-256:\n{sha}\n\nClick to copy binary SHA-256"
                                        ),
                                    };
                                    let sha_resp = ui
                                        .add(
                                            egui::Label::new(
                                                RichText::new(format!("sha256:{short}…"))
                                                    .color(pal.text_secondary)
                                                    .size(11.5),
                                            )
                                            .sense(egui::Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(tip);
                                    if sha_resp.clicked() {
                                        ui.ctx().copy_text(sha.clone());
                                        state.last_notice = Some(format!(
                                            "Copied {} binary SHA-256 to clipboard.",
                                            p.display_title()
                                        ));
                                    }
                                    need_sep = true;
                                }
                                if let Some(ref url) = p.homepage {
                                    if need_sep {
                                        ui.label(
                                            RichText::new("·")
                                                .color(pal.text_muted)
                                                .size(11.5),
                                        );
                                    }
                                    ui.hyperlink_to(
                                        RichText::new("Homepage").color(pal.accent).size(11.5),
                                        url,
                                    )
                                    .on_hover_text(url);
                                }
                            });
                        }
                    });
        }
    }
}

fn render_config_apply_footer(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let can_review = state.settings.dirty || state.settings.loaded.is_none();
    let avail = ui.available_size();
    ui.allocate_ui_with_layout(avail, Layout::left_to_right(Align::Center), |ui| {
        if widgets::action_button(
            ui,
            Icon::Rollback,
            "Rollback…",
            ButtonTone::Default,
            state.can_rollback_config(),
            pal,
        )
        .on_hover_text("Restore the previous backed-up configuration")
        .clicked()
        {
            state.settings.rollback_error = None;
            state.settings.pending_rollback_confirm = true;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::action_button(
                ui,
                Icon::Eye,
                "Review & Save…",
                ButtonTone::Primary,
                can_review,
                pal,
            )
            .clicked()
            {
                state.settings.review_open = true;
                state.settings.pending_plan = None;
                state.settings.review_error = None;
                match state.settings.build_draft() {
                    Ok((relay, desktop)) => {
                        actions.push(UiAction::Enqueue(WorkerCommand::PlanConfig {
                            relay,
                            allow_remote_backend: state.settings.allow_remote_backend,
                            cancel_mode: state.settings.cancel_mode,
                            desktop,
                            update: Some(state.settings.update_policy.clone()),
                            for_setup: false,
                        }));
                    }
                    Err(e) => {
                        state.settings.review_error = Some(e);
                    }
                }
            }
            if widgets::action_button(
                ui,
                Icon::Rollback,
                "Revert",
                ButtonTone::Default,
                state.settings.dirty && state.settings.loaded.is_some(),
                pal,
            )
            .on_hover_text("Discard unsaved edits and restore the last saved configuration")
            .clicked()
            {
                state.settings.revert_to_loaded();
            }
        });
    });
}

// ── Viewport-Responsive Settings Modals ───────────────────────────────────────

fn render_config_plan_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let open = state.settings.review_open
        || state.settings.pending_plan.is_some()
        || state.settings.review_error.is_some();
    if !open {
        return;
    }
    let plan = state.settings.pending_plan.clone();
    let review_error = state.settings.review_error.clone();
    let apply_mode = state.config_apply_mode();
    let tone = if review_error.is_some() {
        ModalTone::Danger
    } else if plan.is_some() {
        match &apply_mode {
            ConfigApplyMode::StopThenApply(_) => ModalTone::Warning,
            ConfigApplyMode::Disabled(_) => ModalTone::Danger,
            ConfigApplyMode::DirectStopped => ModalTone::Accent,
        }
    } else {
        ModalTone::Accent
    };

    let diff_meta = plan.as_ref().map(|p| {
        let prev_relay = p.previous_relay.as_ref().map(|d| d.text.as_str());
        let prop_relay = p.proposed_relay.text.as_str();
        let relay_counts = widgets::diff_counts(prev_relay, Some(prop_relay));

        let prev_pins = p.previous_pins.as_ref().map(|d| d.text.as_str());
        let prop_pins = p.proposed_pins.text.as_str();
        let pins_changed = prev_pins != Some(prop_pins);
        let pins_counts = widgets::diff_counts(prev_pins, Some(prop_pins));
        (relay_counts, pins_changed, pins_counts)
    });

    let should_close = widgets::modal_dialog(
        ctx,
        "settings_config_plan_modal",
        ModalSize::Wide,
        tone,
        pal,
        |ui, layout, close| {
            widgets::modal_header(
                ui,
                "Validate & Review Configuration",
                tone,
                pal,
                close,
                |ui| {
                    ui.add_space(6.0);
                    if review_error.is_some() {
                        let lbl = if plan.is_some() {
                            "Apply failed"
                        } else {
                            "Validation failed"
                        };
                        widgets::status_pill(ui, lbl, pal.error, false, pal);
                    } else if let (Some(p), Some((relay_counts, _, pins_counts))) =
                        (&plan, &diff_meta)
                    {
                        let (lbl, col) = if p.is_noop {
                            ("No changes", pal.text_muted)
                        } else {
                            ("Validated", pal.running)
                        };
                        widgets::status_pill(ui, lbl, col, false, pal);
                        let total_add = relay_counts.added + pins_counts.added;
                        let total_rem = relay_counts.removed + pins_counts.removed;
                        if total_add > 0 || total_rem > 0 {
                            widgets::status_pill(
                                ui,
                                &format!("+{total_add} / -{total_rem}"),
                                pal.accent,
                                false,
                                pal,
                            );
                        }
                    } else {
                        widgets::status_pill(ui, "Validating…", pal.pending, false, pal);
                    }
                },
            );
            if let Some(ref p) = plan {
                ui.label(
                    RichText::new(format!(
                        "relay.json #{}…  ·  pins.json #{}…",
                        &p.proposed_relay.sha256[..12.min(p.proposed_relay.sha256.len())],
                        &p.proposed_pins.sha256[..12.min(p.proposed_pins.sha256.len())],
                    ))
                    .monospace()
                    .color(pal.text_muted)
                    .size(11.5),
                );
            }
            ui.add_space(8.0);

            let body_h = layout.scroll_height(280.0, 160.0, 420.0);
            widgets::modal_scroll_body(ui, "settings_config_plan_scroll", body_h, |ui| {
                if let Some(ref err) = review_error {
                    Frame::new()
                        .fill(pal.tint(pal.error, 14))
                        .stroke(Stroke::new(1.0_f32, pal.error))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(
                                RichText::new(if plan.is_some() {
                                    "Could not apply configuration"
                                } else {
                                    "Configuration validation failed"
                                })
                                .color(pal.error)
                                .strong()
                                .size(13.0),
                            );
                            ui.add_space(4.0);
                            ui.label(RichText::new(err).color(pal.text_primary).size(12.5));
                            if plan.is_none() {
                                ui.add_space(6.0);
                                ui.label(
                                    RichText::new(
                                        "Close this window to adjust your settings, then click Review & Save… again.",
                                    )
                                    .color(pal.text_muted)
                                    .size(11.5),
                                );
                            }
                        });
                    if plan.is_some() {
                        ui.add_space(10.0);
                    }
                }

                if let (Some(p), Some((relay_counts, pins_changed, pins_counts))) =
                    (&plan, &diff_meta)
                {
                    let prev_relay = p.previous_relay.as_ref().map(|d| d.text.as_str());
                    let prop_relay = p.proposed_relay.text.as_str();
                    let prev_pins = p.previous_pins.as_ref().map(|d| d.text.as_str());
                    let prop_pins = p.proposed_pins.text.as_str();

                    if p.is_noop {
                        widgets::card(ui, pal, |ui| {
                            ui.label(
                                RichText::new(
                                    "No configuration changes detected against the current saved files.",
                                )
                                .color(pal.text_muted)
                                .size(12.5),
                            );
                        });
                    } else {
                        widgets::card(ui, pal, |ui| {
                            widgets::header_row(ui, |ui| {
                                ui.label(
                                    RichText::new("config/relay.json")
                                        .monospace()
                                        .color(pal.text_primary)
                                        .strong()
                                        .size(13.0),
                                );
                                if !relay_counts.is_empty() {
                                    widgets::status_pill(
                                        ui,
                                        &format!(
                                            "+{} / -{}",
                                            relay_counts.added, relay_counts.removed
                                        ),
                                        pal.accent,
                                        false,
                                        pal,
                                    );
                                }
                            });
                            ui.add_space(4.0);
                            let _ = widgets::text_diff_view(ui, prev_relay, Some(prop_relay), pal);
                        });

                        if *pins_changed {
                            ui.add_space(10.0);
                            widgets::card(ui, pal, |ui| {
                                widgets::header_row(ui, |ui| {
                                    ui.label(
                                        RichText::new("config/pins.json")
                                            .monospace()
                                            .color(pal.text_primary)
                                            .strong()
                                            .size(13.0),
                                    );
                                    if !pins_counts.is_empty() {
                                        widgets::status_pill(
                                            ui,
                                            &format!(
                                                "+{} / -{}",
                                                pins_counts.added, pins_counts.removed
                                            ),
                                            pal.accent,
                                            false,
                                            pal,
                                        );
                                    }
                                });
                                ui.add_space(4.0);
                                let _ =
                                    widgets::text_diff_view(ui, prev_pins, Some(prop_pins), pal);
                            });
                        }
                    }

                    match &apply_mode {
                        ConfigApplyMode::StopThenApply(_) => {
                            ui.add_space(10.0);
                            Frame::new()
                                .fill(pal.tint(pal.pending, 14))
                                .stroke(Stroke::new(1.0_f32, pal.pending))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(
                                        RichText::new(
                                            "The relay is currently running. Applying will stop the active relay cleanly, back up the current config, and write the updated files.",
                                        )
                                        .color(pal.pending)
                                        .size(12.0),
                                    );
                                    ui.add_space(6.0);
                                    ui.checkbox(
                                        &mut state.settings.start_after_apply,
                                        "Restart relay automatically after applying",
                                    );
                                });
                        }
                        ConfigApplyMode::Disabled(reason) => {
                            ui.add_space(10.0);
                            Frame::new()
                                .fill(pal.tint(pal.error, 14))
                                .stroke(Stroke::new(1.0_f32, pal.error))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::same(10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(RichText::new(*reason).color(pal.error).size(12.0));
                                });
                        }
                        ConfigApplyMode::DirectStopped => {}
                    }
                } else if review_error.is_none() {
                    widgets::card(ui, pal, |ui| {
                        ui.label(
                            RichText::new("Validating configuration and computing change preview…")
                                .color(pal.text_muted)
                                .size(12.5),
                        );
                    });
                }
            });

            let can_render_apply = plan.as_ref().is_some_and(|p| !p.is_noop)
                && matches!(
                    apply_mode,
                    ConfigApplyMode::DirectStopped | ConfigApplyMode::StopThenApply(_)
                );
            if can_render_apply && let Some(ref p) = plan {
                widgets::modal_footer(
                    ui,
                    |_| {},
                    |ui| {
                        match apply_mode.clone() {
                            ConfigApplyMode::DirectStopped => {
                                if widgets::action_button(
                                    ui,
                                    Icon::Check,
                                    "Backup & Apply",
                                    ButtonTone::Primary,
                                    true,
                                    pal,
                                )
                                .clicked()
                                {
                                    state.settings.review_error = None;
                                    actions.push(UiAction::Enqueue(WorkerCommand::ApplyConfig {
                                        plan: p.clone(),
                                        stop_run_id: None,
                                        start_after_port: None,
                                        for_setup: false,
                                        setup_provider: None,
                                        setup_autostart: None,
                                    }));
                                }
                            }
                            ConfigApplyMode::StopThenApply(run_id) => {
                                if widgets::action_button(
                                    ui,
                                    Icon::Check,
                                    "Stop Relay & Apply",
                                    ButtonTone::Primary,
                                    true,
                                    pal,
                                )
                                .clicked()
                                {
                                    state.settings.review_error = None;
                                    actions.push(UiAction::Enqueue(WorkerCommand::ApplyConfig {
                                        plan: p.clone(),
                                        stop_run_id: Some(run_id),
                                        start_after_port: state
                                            .settings
                                            .start_after_apply
                                            .then_some(state.port),
                                        for_setup: false,
                                        setup_provider: None,
                                        setup_autostart: None,
                                    }));
                                }
                            }
                            ConfigApplyMode::Disabled(_) => {}
                        }
                        if widgets::action_button(
                            ui,
                            Icon::Close,
                            "Cancel",
                            ButtonTone::Default,
                            true,
                            pal,
                        )
                        .clicked()
                        {
                            *close = true;
                        }
                    },
                );
            }
        },
    );

    if should_close {
        state.settings.review_open = false;
        state.settings.pending_plan = None;
        state.settings.review_error = None;
    }
}

fn render_rollback_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    if !state.settings.pending_rollback_confirm {
        return;
    }
    let can_rollback = state.can_rollback_config();
    let rollback_error = state.settings.rollback_error.clone();
    let should_close = widgets::modal_dialog(
        ctx,
        "settings_rollback_modal",
        ModalSize::Compact,
        ModalTone::Warning,
        pal,
        |ui, layout, close| {
            widgets::modal_header(
                ui,
                "Confirm Configuration Rollback",
                ModalTone::Warning,
                pal,
                close,
                |_| {},
            );
            ui.add_space(6.0);

            let body_h = layout.scroll_height(210.0, 100.0, 260.0);
            widgets::modal_scroll_body(ui, "settings_rollback_scroll", body_h, |ui| {
                ui.label(
                    RichText::new(
                        "Restore the previous backed-up config/relay.json and config/pins.json? Any unsaved edits in Settings will be discarded.",
                    )
                    .color(pal.text_secondary)
                    .size(12.5),
                );
                if !can_rollback {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(
                            "Stop the active relay before rolling back configuration files.",
                        )
                        .color(pal.error)
                        .size(12.0),
                    );
                }
                if let Some(ref err) = rollback_error {
                    ui.add_space(8.0);
                    ui.label(RichText::new(err).color(pal.error).size(12.0));
                }
            });

            widgets::modal_footer(
                ui,
                |_| {},
                |ui| {
                    if widgets::action_button(
                        ui,
                        Icon::Rollback,
                        "Confirm Rollback",
                        ButtonTone::Primary,
                        can_rollback,
                        pal,
                    )
                    .clicked()
                    {
                        state.settings.rollback_error = None;
                        actions.push(UiAction::Enqueue(WorkerCommand::RollbackConfig));
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Close,
                        "Cancel",
                        ButtonTone::Default,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        *close = true;
                    }
                },
            );
        },
    );

    if should_close {
        state.settings.pending_rollback_confirm = false;
        state.settings.rollback_error = None;
    }
}

fn render_integration_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let confirm = state.settings.pending_integration_confirm.clone();
    let preview_only = if confirm.is_none() {
        state.settings.integration_preview.clone()
    } else {
        None
    };

    let (title, tone, preview, confirm_meta) = if let Some(c) = confirm {
        let is_manual = matches!(c.preview.delivery, IntegrationDelivery::GuidedManual(_));
        let (title, tone) = if is_manual {
            ("Guided Integration Setup", ModalTone::Accent)
        } else {
            match c.action {
                ProviderAction::Uninstall => ("Confirm Integration Uninstall", ModalTone::Danger),
                ProviderAction::Rollback => ("Confirm Integration Rollback", ModalTone::Warning),
                ProviderAction::Install => ("Confirm Integration Install", ModalTone::Warning),
                ProviderAction::Update => ("Confirm Integration Update", ModalTone::Warning),
                _ => ("Confirm Integration Change", ModalTone::Warning),
            }
        };
        (title, tone, c.preview, Some((c.action, c.options)))
    } else if let Some(p) = preview_only {
        let title = if matches!(p.delivery, IntegrationDelivery::GuidedManual(_)) {
            "Guided Integration Setup"
        } else {
            "Integration Plan Preview"
        };
        (title, ModalTone::Accent, p, None)
    } else {
        return;
    };

    let is_manual = matches!(preview.delivery, IntegrationDelivery::GuidedManual(_));
    let is_noop = matches!(
        preview.delivery,
        IntegrationDelivery::ManagedFile { is_noop: true, .. }
    );

    let should_close = widgets::modal_dialog(
        ctx,
        "settings_integration_modal",
        ModalSize::Wide,
        tone,
        pal,
        |ui, layout, close| {
            widgets::modal_header(ui, title, tone, pal, close, |ui| {
                ui.add_space(6.0);
                widgets::status_pill(ui, &preview.plugin, pal.accent, false, pal);
                let target_lbl = match preview.effective_target {
                    ProviderTarget::All => "provider + mcp",
                    ProviderTarget::Provider => "provider",
                    ProviderTarget::Mcp => "mcp",
                };
                widgets::status_pill(ui, target_lbl, pal.text_muted, false, pal);
            });
            ui.add_space(6.0);

            let body_h = layout.scroll_height(260.0, 160.0, 440.0);
            widgets::modal_scroll_body(ui, "settings_integration_modal_scroll", body_h, |ui| {
                if let Some(ref adv) = preview.duplicate_mcp_advisory {
                    Frame::new()
                        .fill(pal.tint(pal.pending, 14))
                        .stroke(Stroke::new(1.0_f32, pal.pending))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(&adv.message).color(pal.pending).size(12.0));
                            ui.add_space(6.0);
                            if widgets::action_button(
                                ui,
                                Icon::Check,
                                "Switch to Provider-only (avoid duplicate MCP)…",
                                ButtonTone::Primary,
                                true,
                                pal,
                            )
                            .clicked()
                            {
                                state.settings.integration_target = ProviderTarget::Provider;
                                let opts = build_provider_opts(&state.settings);
                                actions.push(UiAction::Enqueue(
                                    WorkerCommand::PrepareIntegration {
                                        action: ProviderAction::Update,
                                        options: opts,
                                        for_confirm: confirm_meta.is_some(),
                                        for_setup: false,
                                    },
                                ));
                            }
                        });
                    ui.add_space(10.0);
                }

                match &preview.delivery {
                    IntegrationDelivery::ManagedFile {
                        config_path,
                        owned,
                        transaction,
                        reversible,
                        managed_keys,
                        routes,
                        current_json,
                        proposed_json,
                        is_noop,
                        ..
                    } => {
                        let clean_path = strip_verbatim(config_path).display().to_string();
                        ui.label(
                            RichText::new(clean_path)
                                .monospace()
                                .color(pal.text_primary)
                                .strong()
                                .size(12.5),
                        );
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            widgets::status_pill(
                                ui,
                                if *owned { "Managed" } else { "Unmanaged" },
                                if *owned { pal.running } else { pal.text_muted },
                                false,
                                pal,
                            );
                            widgets::status_pill(
                                ui,
                                &format!("Rev #{transaction}"),
                                pal.text_muted,
                                false,
                                pal,
                            );
                            if *reversible {
                                widgets::status_pill(ui, "Reversible", pal.accent, false, pal);
                            }
                            if *is_noop {
                                widgets::status_pill(ui, "No changes", pal.text_muted, false, pal);
                            }
                        });
                        if !managed_keys.is_empty() {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!("Managed keys: {}", managed_keys.join(", ")))
                                    .monospace()
                                    .color(pal.text_muted)
                                    .size(11.5),
                            );
                        }

                        if !routes.is_empty() {
                            ui.add_space(10.0);
                            widgets::table_frame(ui, pal, |ui, full_w| {
                                let weights = [0.44, 0.28, 0.28];
                                widgets::table_row_frame(
                                    ui,
                                    full_w,
                                    true,
                                    false,
                                    pal,
                                    |ui, inner_w| {
                                        let cols =
                                            widgets::table_column_widths(inner_w, 12.0, &weights);
                                        for (i, hdr) in
                                            ["ROUTE", "CONTEXT", "OUTPUT CAP"].iter().enumerate()
                                        {
                                            widgets::table_cell(ui, cols[i], |ui| {
                                                ui.label(
                                                    RichText::new(*hdr)
                                                        .color(pal.text_muted)
                                                        .strong()
                                                        .size(11.0),
                                                );
                                            });
                                        }
                                    },
                                );
                                for (row_idx, r) in routes.iter().enumerate() {
                                    widgets::table_row_frame(
                                        ui,
                                        full_w,
                                        false,
                                        row_idx % 2 == 1,
                                        pal,
                                        |ui, inner_w| {
                                            let cols = widgets::table_column_widths(
                                                inner_w, 12.0, &weights,
                                            );
                                            widgets::table_cell_center(ui, cols[0], |ui| {
                                                ui.label(
                                                    RichText::new(&r.id)
                                                        .monospace()
                                                        .color(pal.text_primary)
                                                        .size(12.0),
                                                );
                                            });
                                            widgets::table_cell_center(ui, cols[1], |ui| {
                                                ui.label(
                                                    RichText::new(r.context.to_string())
                                                        .monospace()
                                                        .color(pal.text_secondary)
                                                        .size(12.0),
                                                );
                                            });
                                            widgets::table_cell_center(ui, cols[2], |ui| {
                                                ui.label(
                                                    RichText::new(r.output_cap.to_string())
                                                        .monospace()
                                                        .color(pal.text_secondary)
                                                        .size(12.0),
                                                );
                                            });
                                        },
                                    );
                                }
                            });
                        }

                        ui.add_space(10.0);
                        let counts =
                            widgets::diff_counts(current_json.as_deref(), proposed_json.as_deref());
                        widgets::header_row(ui, |ui| {
                            ui.label(
                                RichText::new("Planned File Diff")
                                    .color(pal.text_primary)
                                    .strong()
                                    .size(13.0),
                            );
                            if !counts.is_empty() {
                                widgets::status_pill(
                                    ui,
                                    &format!("+{} / -{}", counts.added, counts.removed),
                                    pal.accent,
                                    false,
                                    pal,
                                );
                            }
                        });
                        ui.add_space(4.0);
                        let _ = widgets::text_diff_view(
                            ui,
                            current_json.as_deref(),
                            proposed_json.as_deref(),
                            pal,
                        );
                    }
                    IntegrationDelivery::GuidedManual(mode) => {
                        render_guided_manual_card(ctx, ui, mode, pal);
                    }
                }
            });

            if let Some((action, options)) = confirm_meta.clone()
                && !is_manual
            {
                widgets::modal_footer(
                    ui,
                    |ui| {
                        if is_noop {
                            ui.label(
                                RichText::new("No changes are needed for this integration.")
                                    .color(pal.text_muted)
                                    .size(12.0),
                            );
                        }
                    },
                    |ui| {
                        let (lbl, icon, btn_tone) = match action {
                            ProviderAction::Uninstall => {
                                ("Confirm Uninstall", Icon::Trash, ButtonTone::Danger)
                            }
                            ProviderAction::Rollback => {
                                ("Confirm Rollback", Icon::Rollback, ButtonTone::Primary)
                            }
                            ProviderAction::Install => {
                                ("Confirm Install", Icon::Check, ButtonTone::Primary)
                            }
                            ProviderAction::Update => {
                                ("Confirm Update", Icon::Update, ButtonTone::Primary)
                            }
                            _ => ("Confirm", Icon::Check, ButtonTone::Primary),
                        };
                        if widgets::action_button(ui, icon, lbl, btn_tone, !is_noop, pal).clicked()
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::CommitIntegration {
                                action,
                                options,
                            }));
                        }
                        if widgets::action_button(
                            ui,
                            Icon::Close,
                            "Cancel",
                            ButtonTone::Default,
                            true,
                            pal,
                        )
                        .clicked()
                        {
                            *close = true;
                        }
                    },
                );
            }
        },
    );

    if should_close {
        state.settings.pending_integration_confirm = None;
        state.settings.integration_preview = None;
    }
}

fn render_pin_confirm_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let Some((pid, is_pin)) = state.settings.pending_pin_confirm.clone() else {
        return;
    };
    let plugin = state
        .settings
        .discovered_plugins
        .iter()
        .find(|p| p.id == pid)
        .cloned();
    let tone = if is_pin {
        ModalTone::Warning
    } else {
        ModalTone::Danger
    };
    let title = if is_pin {
        "Approve Plugin"
    } else {
        "Revoke Plugin Approval"
    };

    let should_close = widgets::modal_dialog(
        ctx,
        "settings_pin_modal",
        ModalSize::Compact,
        tone,
        pal,
        |ui, layout, close| {
            let badge_label = plugin
                .as_ref()
                .map(|p| p.display_title().to_owned())
                .unwrap_or_else(|| pid.clone());
            widgets::modal_header(ui, title, tone, pal, close, |ui| {
                ui.add_space(6.0);
                widgets::status_pill(ui, &badge_label, tone.title_color(pal), false, pal);
                if let Some(ref p) = plugin
                    && let Some(ref ver) = p.version
                {
                    ui.label(
                        RichText::new(format!("{} · v{ver}", p.id))
                            .monospace()
                            .color(pal.text_muted)
                            .size(11.5),
                    );
                }
            });
            ui.add_space(6.0);

            let body_h = layout.scroll_height(220.0, 140.0, 340.0);
            widgets::modal_scroll_body(ui, "settings_pin_modal_scroll", body_h, |ui| {
                if let Some(ref p) = plugin {
                    widgets::card(ui, pal, |ui| {
                        if let Some(ref desc) = p.description {
                            ui.label(RichText::new(desc).color(pal.text_secondary).size(12.0));
                            ui.add_space(8.0);
                        }
                        Grid::new("settings_pin_meta_grid")
                            .num_columns(2)
                            .spacing([12.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(RichText::new("Type").color(pal.text_muted).size(12.0));
                                if let Some(kind) = p.kind.as_deref().or(p.pinned_kind.as_deref()) {
                                    widgets::plugin_kind_pill(ui, kind, pal);
                                } else {
                                    ui.label(
                                        RichText::new("unknown")
                                            .monospace()
                                            .color(pal.text_primary)
                                            .size(12.0),
                                    );
                                }
                                ui.end_row();

                                if let Some(ref author) = p.author {
                                    ui.label(
                                        RichText::new("Author").color(pal.text_muted).size(12.0),
                                    );
                                    ui.label(
                                        RichText::new(author).color(pal.text_primary).size(12.0),
                                    );
                                    ui.end_row();
                                }

                                if let Some(ref url) = p.homepage {
                                    ui.label(
                                        RichText::new("Homepage").color(pal.text_muted).size(12.0),
                                    );
                                    ui.hyperlink_to(
                                        RichText::new(url).color(pal.accent).size(11.5),
                                        url,
                                    );
                                    ui.end_row();
                                }

                                if let Some(ref exe) = p.executable {
                                    ui.label(
                                        RichText::new("Binary").color(pal.text_muted).size(12.0),
                                    );
                                    ui.label(
                                        RichText::new(exe)
                                            .monospace()
                                            .color(pal.text_primary)
                                            .size(12.0),
                                    );
                                    ui.end_row();
                                }

                                if let Some(ref sha) = p.executable_sha256 {
                                    ui.label(
                                        RichText::new("Binary SHA-256")
                                            .color(pal.text_muted)
                                            .size(12.0),
                                    );
                                    ui.label(
                                        RichText::new(format!("{}…", &sha[..20.min(sha.len())]))
                                            .monospace()
                                            .color(pal.text_secondary)
                                            .size(11.5),
                                    )
                                    .on_hover_text(sha);
                                    ui.end_row();
                                }

                                if let Some(ref msha) = p.manifest_sha256 {
                                    ui.label(
                                        RichText::new("Manifest SHA-256")
                                            .color(pal.text_muted)
                                            .size(12.0),
                                    );
                                    ui.label(
                                        RichText::new(format!("{}…", &msha[..20.min(msha.len())]))
                                            .monospace()
                                            .color(pal.text_secondary)
                                            .size(11.5),
                                    )
                                    .on_hover_text(msha);
                                    ui.end_row();
                                }
                            });

                        if !p.capabilities.is_empty() {
                            ui.add_space(8.0);
                            widgets::field_label(ui, "CAPABILITIES", pal);
                            widgets::capability_chip_strip(ui, &p.capabilities, pal);
                        }
                    });
                    ui.add_space(8.0);
                }

                let explanation = if is_pin {
                    "Pinned plugins execute as trusted local user-level code. ModelRelay records the manifest and binary SHA-256 hashes and refuses to launch the plugin if either file changes."
                } else {
                    "Revoking approval removes this plugin's pin entry so ModelRelay will no longer launch it until you approve it again."
                };
                ui.label(
                    RichText::new(explanation)
                        .color(pal.text_secondary)
                        .size(12.5),
                );
            });

            widgets::modal_footer(
                ui,
                |_| {},
                |ui| {
                    let (lbl, icon, btn_tone) = if is_pin {
                        ("Approve Plugin", Icon::Shield, ButtonTone::Primary)
                    } else {
                        ("Revoke Approval", Icon::Trash, ButtonTone::Danger)
                    };
                    if widgets::action_button(ui, icon, lbl, btn_tone, true, pal).clicked() {
                        actions.push(UiAction::Enqueue(WorkerCommand::PinPlugin {
                            plugin_id: pid.clone(),
                            pin: is_pin,
                        }));
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Close,
                        "Cancel",
                        ButtonTone::Default,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        *close = true;
                    }
                },
            );
        },
    );

    if should_close {
        state.settings.pending_pin_confirm = None;
    }
}

fn render_autostart_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let Some(confirm) = state.settings.autostart.pending_confirm.clone() else {
        return;
    };
    let preview = &confirm.preview;
    let (title, tone, btn_label, btn_icon, btn_tone) = match confirm.action {
        AutostartAction::Install => (
            "Confirm Login Companion Install",
            ModalTone::Warning,
            "Confirm & Install",
            Icon::Check,
            ButtonTone::Primary,
        ),
        AutostartAction::Update => (
            "Confirm Login Companion Update",
            ModalTone::Warning,
            "Confirm & Update",
            Icon::Update,
            ButtonTone::Primary,
        ),
        AutostartAction::Uninstall => (
            if preview.status == AutostartStatusKind::RemovedExternally {
                "Clear Stale Login Companion Receipt"
            } else {
                "Confirm Login Companion Uninstall"
            },
            ModalTone::Danger,
            if preview.status == AutostartStatusKind::RemovedExternally {
                "Confirm Clear Receipt"
            } else {
                "Confirm Uninstall"
            },
            Icon::Trash,
            ButtonTone::Danger,
        ),
        AutostartAction::Rollback => (
            "Confirm Login Companion Rollback",
            ModalTone::Warning,
            "Confirm Rollback",
            Icon::Rollback,
            ButtonTone::Primary,
        ),
        AutostartAction::Plan | AutostartAction::Status => return,
    };

    let should_close = widgets::modal_dialog(
        ctx,
        "settings_autostart_modal",
        ModalSize::Medium,
        tone,
        pal,
        |ui, layout, close| {
            widgets::modal_header(ui, title, tone, pal, close, |ui| {
                ui.add_space(6.0);
                widgets::status_pill(ui, &preview.platform, pal.accent, false, pal);
            });
            ui.add_space(6.0);

            let body_h = layout.scroll_height(240.0, 140.0, 380.0);
            widgets::modal_scroll_body(ui, "settings_autostart_modal_scroll", body_h, |ui| {
                widgets::field_label(ui, "TARGET REGISTRATION", pal);
                ui.label(
                    RichText::new(&preview.target)
                        .monospace()
                        .color(pal.text_primary)
                        .strong()
                        .size(12.0),
                );
                ui.add_space(10.0);

                widgets::field_label(ui, "CURRENT ENTRY", pal);
                ui.label(
                    RichText::new(preview.current_entry.as_deref().unwrap_or("<none>"))
                        .monospace()
                        .color(pal.text_secondary)
                        .size(11.5),
                );
                if let Some(ref sha) = preview.current_sha256 {
                    ui.label(
                        RichText::new(format!("SHA-256: {sha}"))
                            .monospace()
                            .color(pal.text_muted)
                            .size(10.5),
                    );
                }

                ui.add_space(10.0);
                widgets::field_label(ui, "PROPOSED ENTRY", pal);
                ui.label(
                    RichText::new(preview.proposed_entry.as_deref().unwrap_or("<remove>"))
                        .monospace()
                        .color(pal.text_primary)
                        .size(11.5),
                );
                if let Some(ref sha) = preview.proposed_sha256 {
                    ui.label(
                        RichText::new(format!("SHA-256: {sha}"))
                            .monospace()
                            .color(pal.text_muted)
                            .size(10.5),
                    );
                }

                if let Some(ref adv) = preview.advisory {
                    ui.add_space(10.0);
                    Frame::new()
                        .fill(pal.tint(pal.pending, 14))
                        .stroke(Stroke::new(1.0_f32, pal.pending))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(adv).color(pal.pending).size(11.5));
                        });
                }
            });

            widgets::modal_footer(
                ui,
                |ui| {
                    if preview.is_noop {
                        ui.label(
                            RichText::new("No changes are needed.")
                                .color(pal.text_muted)
                                .size(12.0),
                        );
                    }
                },
                |ui| {
                    if widgets::action_button(
                        ui,
                        btn_icon,
                        btn_label,
                        btn_tone,
                        !preview.is_noop,
                        pal,
                    )
                    .clicked()
                    {
                        state.settings.autostart.loading = true;
                        actions.push(UiAction::Enqueue(WorkerCommand::CommitAutostart {
                            action: confirm.action,
                            options: confirm.options.clone(),
                        }));
                    }
                    if widgets::action_button(
                        ui,
                        Icon::Close,
                        "Cancel",
                        ButtonTone::Default,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        *close = true;
                    }
                },
            );
        },
    );

    if should_close {
        state.settings.autostart.pending_confirm = None;
    }
}

fn build_provider_opts(s: &crate::state::SettingsState) -> ProviderOptions {
    ProviderOptions {
        plugin: s.selected_integration.clone(),
        target: s.integration_target,
        config: (!s.integration_config_path.trim().is_empty())
            .then(|| PathBuf::from(s.integration_config_path.trim())),
        relay_url: s.integration_relay_url.trim().to_owned(),
        mcp_role: (!s.integration_mcp_role.trim().is_empty())
            .then(|| s.integration_mcp_role.trim().to_owned()),
        plugins_dir: None,
        installation_dir: None,
        modelrelay_exe: None,
    }
}

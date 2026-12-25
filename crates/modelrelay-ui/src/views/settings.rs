//! Tab 3 — `Settings`: 4 sections (`Relay & Profiles`, `Backend & Desktop`, `Integrations`,
//! `Plugins & Pins`), declarative `settings_schema` form + raw-JSON fallback, safe
//! stop-if-idle/backup/apply flow, and drift-checked 1-step operator config rollback.
use crate::{
    prefs::ThemePreference,
    state::{
        AppState, ConfigApplyMode, HashTarget, ProfileDraft, SettingsSectionTab, UiAction,
        WorkerCommand,
    },
    theme::Palette,
    views::schema_form,
};
use egui::{CornerRadius, Frame, Grid, Margin, RichText, Stroke, Ui};
use modelrelay_ops::{
    config_mgr::{ModelDoc, RoleDoc, RouteDoc},
    plugins::PluginPinStatus,
    provider::{
        Action as ProviderAction, IntegrationDelivery, Options as ProviderOptions,
        Target as ProviderTarget,
    },
};
use modelrelay_plugin_sdk::provider::McpDeliveryMode;
use modelrelay_tray_platform::FilePicker;
use std::path::PathBuf;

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

    ui.horizontal(|ui| {
        ui.heading("Settings");
        ui.add_space(10.0);
        if ui.small_button("Reload").clicked() {
            state.settings.dirty = false;
            actions.push(UiAction::Enqueue(WorkerCommand::LoadSettingsData));
        }
        if ui.small_button("Run Initial Setup Wizard…").clicked() {
            actions.push(UiAction::OpenSetupWizard);
        }
    });
    ui.add_space(6.0);

    // Sub-section tab bar
    ui.horizontal(|ui| {
        for sec in [
            SettingsSectionTab::RelayProfiles,
            SettingsSectionTab::BackendDesktop,
            SettingsSectionTab::Integrations,
            SettingsSectionTab::PluginsPins,
        ] {
            if ui
                .selectable_label(state.settings.section == sec, sec.label())
                .clicked()
            {
                state.settings.section = sec;
            }
        }
    });
    ui.separator();
    ui.add_space(6.0);

    match state.settings.section {
        SettingsSectionTab::RelayProfiles => {
            render_relay_profiles(ui, state, pal, &mut out);
        }
        SettingsSectionTab::BackendDesktop => {
            render_backend_desktop(ui, state, pal, picker, actions);
        }
        SettingsSectionTab::Integrations => {
            render_integrations(ctx, ui, state, pal, picker, actions);
        }
        SettingsSectionTab::PluginsPins => {
            render_plugins_pins(ui, state, pal, actions);
        }
    }

    // Safe Apply & 1-Step Rollback Footer (for Sections 1 & 2)
    if matches!(
        state.settings.section,
        SettingsSectionTab::RelayProfiles | SettingsSectionTab::BackendDesktop
    ) {
        ui.add_space(12.0);
        render_config_apply_footer(ui, state, pal, actions);
    }

    out
}

fn render_relay_profiles(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    out: &mut SettingsOutput,
) {
    // Cosmetic UI preferences (config/ui.json)
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Listener & Appearance (config/ui.json)").strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Theme:");
                for (pref, lbl) in [
                    (ThemePreference::System, "System"),
                    (ThemePreference::Dark, "Dark"),
                    (ThemePreference::Light, "Light"),
                ] {
                    if ui
                        .selectable_label(state.prefs.theme == pref, lbl)
                        .clicked()
                        && state.prefs.theme != pref
                    {
                        out.theme_changed = Some(pref);
                    }
                }
                ui.add_space(16.0);
                ui.label("Default loopback port (127.0.0.1):");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.settings.port_text)
                            .desired_width(72.0),
                    )
                    .changed()
                    && let Ok(p) = state.settings.port_text.trim().parse::<u16>()
                {
                    out.port_changed = Some(p);
                }
            });
        });

    ui.add_space(8.0);

    // Models
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Models").strong());
                if ui.small_button("+ Add Model").clicked() {
                    let idx = state.settings.models.len() + 1;
                    state.settings.models.push(ModelDoc {
                        id: format!("model-{idx}"),
                        key: String::new(),
                    });
                    state.settings.dirty = true;
                }
            });
            let mut remove_idx = None;
            for (idx, m) in state.settings.models.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label("ID:");
                    if ui
                        .add(egui::TextEdit::singleline(&mut m.id).desired_width(120.0))
                        .changed()
                    {
                        state.settings.dirty = true;
                    }
                    ui.label("Backend Key:");
                    if ui
                        .add(egui::TextEdit::singleline(&mut m.key).desired_width(280.0))
                        .changed()
                    {
                        state.settings.dirty = true;
                    }
                    if ui.small_button("Remove").clicked() {
                        remove_idx = Some(idx);
                    }
                });
            }
            if let Some(i) = remove_idx {
                state.settings.models.remove(i);
                state.settings.dirty = true;
            }
        });

    ui.add_space(8.0);

    // Profiles + Declarative settings_schema form
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Profiles").strong());
                if ui.small_button("+ Add Profile").clicked() {
                    let idx = state.settings.profiles.len() + 1;
                    let model = state
                        .settings
                        .models
                        .first()
                        .map(|m| m.id.clone())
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
            ui.horizontal(|ui| {
                for (i, p) in state.settings.profiles.iter().enumerate() {
                    if ui
                        .selectable_label(state.settings.selected_profile == i, &p.id)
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
                ui.add_space(6.0);
                let mut changed = false;
                Grid::new("profile_fields_grid")
                    .num_columns(4)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Profile ID:");
                        changed |= ui
                            .add(egui::TextEdit::singleline(&mut prof.id).desired_width(140.0))
                            .changed();
                        ui.label("Model ID:");
                        changed |= ui
                            .add(egui::TextEdit::singleline(&mut prof.model).desired_width(140.0))
                            .changed();
                        ui.end_row();

                        ui.label("Context:");
                        changed |= ui
                            .add(egui::DragValue::new(&mut prof.context).range(1024..=1_048_576))
                            .changed();
                        ui.label("Max Parallel:");
                        changed |= ui
                            .add(egui::DragValue::new(&mut prof.max_parallel).range(1..=8))
                            .changed();
                        ui.end_row();

                        ui.label("Switch Grace (ms):");
                        changed |= ui
                            .add(
                                egui::DragValue::new(&mut prof.switch_grace_ms).range(0..=300_000),
                            )
                            .changed();
                        ui.label("Unified KV Cache:");
                        changed |= ui.checkbox(&mut prof.unified_kv_cache, "").changed();
                        ui.end_row();
                    });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Backend Profile Settings").strong());
                    if ui.checkbox(&mut prof.use_raw_json, "Raw JSON mode").changed() && !prof.use_raw_json
                        && let Ok(serde_json::Value::Object(map)) =
                            serde_json::from_str::<serde_json::Value>(&prof.raw_json)
                    {
                        prof.settings_map = map;
                    }
                    if !prof.use_raw_json {
                        ui.checkbox(&mut state.settings.show_advanced_schema, "Show advanced");
                    }
                });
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
                    let errs = schema_form::validate_schema_object(schema, &prof.settings_map);
                    for err in errs {
                        ui.label(RichText::new(err).color(pal.error).size(11.5));
                    }
                } else {
                    ui.label(
                        RichText::new(
                            "Backend plugin did not advertise settings_schema; switch to Raw JSON mode to edit plugin settings.",
                        )
                        .color(pal.text_muted)
                        .size(11.5),
                    );
                }

                if changed {
                    state.settings.dirty = true;
                }
            }
        });

    ui.add_space(8.0);

    // Routes & Roles
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Routes (with optional input_limit)").strong());
                if ui.small_button("+ Add Route").clicked() {
                    let prof = state
                        .settings
                        .profiles
                        .first()
                        .map(|p| p.id.clone())
                        .unwrap_or_default();
                    state.settings.routes.push(RouteDoc {
                        id: format!("route-{}", state.settings.routes.len() + 1),
                        profile: prof,
                        input_limit: None,
                        output_cap: 8192,
                    });
                    state.settings.dirty = true;
                }
            });
            let mut del_route = None;
            for (idx, r) in state.settings.routes.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label("Route:");
                    if ui
                        .add(egui::TextEdit::singleline(&mut r.id).desired_width(110.0))
                        .changed()
                    {
                        state.settings.dirty = true;
                    }
                    ui.label("Profile:");
                    if ui
                        .add(egui::TextEdit::singleline(&mut r.profile).desired_width(110.0))
                        .changed()
                    {
                        state.settings.dirty = true;
                    }
                    let mut has_input_limit = r.input_limit.is_some();
                    if ui.checkbox(&mut has_input_limit, "Input limit").changed() {
                        r.input_limit = has_input_limit.then_some(32_768);
                        state.settings.dirty = true;
                    }
                    if let Some(ref mut lim) = r.input_limit
                        && ui
                            .add(egui::DragValue::new(lim).range(512..=1_048_576))
                            .changed()
                    {
                        state.settings.dirty = true;
                    }
                    ui.label("Output cap:");
                    if ui
                        .add(egui::DragValue::new(&mut r.output_cap).range(256..=131_072))
                        .changed()
                    {
                        state.settings.dirty = true;
                    }
                    if ui.small_button("×").clicked() {
                        del_route = Some(idx);
                    }
                });
            }
            if let Some(i) = del_route {
                state.settings.routes.remove(i);
                state.settings.dirty = true;
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Roles").strong());
                if ui.small_button("+ Add Role").clicked() {
                    let route = state
                        .settings
                        .routes
                        .first()
                        .map(|r| r.id.clone())
                        .unwrap_or_default();
                    state.settings.roles.push(RoleDoc {
                        id: format!("role-{}", state.settings.roles.len() + 1),
                        route,
                    });
                    state.settings.dirty = true;
                }
            });
            let mut del_role = None;
            for (idx, role) in state.settings.roles.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label("Role:");
                    if ui
                        .add(egui::TextEdit::singleline(&mut role.id).desired_width(130.0))
                        .changed()
                    {
                        state.settings.dirty = true;
                    }
                    ui.label("Route:");
                    if ui
                        .add(egui::TextEdit::singleline(&mut role.route).desired_width(130.0))
                        .changed()
                    {
                        state.settings.dirty = true;
                    }
                    if ui.small_button("×").clicked() {
                        del_role = Some(idx);
                    }
                });
            }
            if let Some(i) = del_role {
                state.settings.roles.remove(i);
                state.settings.dirty = true;
            }
        });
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

    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Backend Plugin & Endpoint").strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Backend plugin:");
                let mut selected = state.settings.backend_plugin.clone();
                egui::ComboBox::from_id_salt("settings_backend_plugin")
                    .selected_text(if selected.is_empty() {
                        "(none pinned)"
                    } else {
                        selected.as_str()
                    })
                    .show_ui(ui, |ui| {
                        for bp in &backend_plugins {
                            ui.selectable_value(&mut selected, bp.id.clone(), &bp.id);
                        }
                    });
                if selected != state.settings.backend_plugin {
                    state.settings.backend_plugin = selected.clone();
                    if let Some(bp) = backend_plugins.iter().find(|p| p.id == selected)
                        && let Some(ref sha) = bp.pinned_executable_sha256
                    {
                        state.settings.backend_sha256 = sha.clone();
                    }
                    state.settings.dirty = true;
                    actions.push(UiAction::Enqueue(WorkerCommand::LoadBackendSchema {
                        plugin_id: selected,
                    }));
                }
            });
            ui.horizontal(|ui| {
                ui.label("Pinned SocketAddr (IP:port):");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut state.settings.endpoint_text)
                            .desired_width(200.0),
                    )
                    .changed()
                {
                    state.settings.dirty = true;
                }
            });

            ui.add_space(6.0);
            let mut allow_remote = state.settings.allow_remote_backend;
            if ui
                .checkbox(
                    &mut allow_remote,
                    "Allow non-loopback backend endpoint (allow_remote_backend)",
                )
                .changed()
            {
                state.settings.set_allow_remote_backend(allow_remote);
            }
            if state.settings.allow_remote_backend {
                Frame::new()
                    .stroke(Stroke::new(1.0, pal.pending))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(
                                "Warning: backend traffic is unencrypted HTTP/WebSocket. Use only over a trusted LAN or private VPN (never the public internet). Local desktop launch/close policy is automatically disabled.",
                            )
                            .color(pal.pending)
                            .size(11.5),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label("One-time hostname helper:");
                            ui.add(
                                egui::TextEdit::singleline(&mut state.settings.hostname_input)
                                    .desired_width(180.0)
                                    .hint_text("workstation.lan:1234"),
                            );
                            if ui.button("Resolve hostname → IP").clicked() {
                                actions.push(UiAction::Enqueue(WorkerCommand::ResolveHostname {
                                    hostname: state.settings.hostname_input.clone(),
                                    default_port: 1234,
                                }));
                            }
                        });
                        if let Some((ok, ref msg)) = state.settings.resolved_ip_msg {
                            ui.label(
                                RichText::new(msg)
                                    .color(if ok { pal.running } else { pal.error })
                                    .size(11.5),
                            );
                        }
                    });
            }
        });

    ui.add_space(8.0);

    // Local Desktop Policy (disabled when remote backend is enabled)
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Local Desktop Launch & Close Policy (Loopback Only)").strong());
            if state.settings.allow_remote_backend {
                ui.label(
                    RichText::new(
                        "Disabled while allow_remote_backend is enabled (cannot manage a desktop process on a remote host).",
                    )
                    .color(pal.text_muted),
                );
                return;
            }
            if ui
                .checkbox(
                    &mut state.settings.desktop_enabled,
                    "Enable managed local desktop binary (pinned SHA-256)",
                )
                .changed()
            {
                state.settings.dirty = true;
            }
            if state.settings.desktop_enabled {
                ui.horizontal(|ui| {
                    ui.label("Executable:");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.settings.desktop_image)
                                .desired_width(300.0),
                        )
                        .changed()
                    {
                        state.settings.dirty = true;
                    }
                    if ui.button("Pick .exe…").clicked()
                        && let Some(path) =
                            picker.pick_file("Select backend desktop executable", "Executable", &["exe"])
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::HashExecutable {
                            path,
                            target: HashTarget::SettingsDesktop,
                        }));
                    }
                });
                ui.label(
                    RichText::new(format!("Pinned SHA-256: {}", state.settings.desktop_sha256))
                        .color(pal.text_muted)
                        .size(11.0),
                );
                ui.horizontal(|ui| {
                    ui.label("Launch flags (--flag only):");
                    if ui
                        .add(
                            egui::TextEdit::singleline(&mut state.settings.desktop_launch_args)
                                .desired_width(240.0),
                        )
                        .changed()
                    {
                        state.settings.dirty = true;
                    }
                });
                if ui
                    .checkbox(
                        &mut state.settings.desktop_close_enabled,
                        "Configure verified close/probe policy",
                    )
                    .changed()
                {
                    state.settings.dirty = true;
                }
                if state.settings.desktop_close_enabled {
                    ui.horizontal(|ui| {
                        ui.label("Probe executable:");
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut state.settings.desktop_probe_image)
                                    .desired_width(260.0),
                            )
                            .changed()
                        {
                            state.settings.dirty = true;
                        }
                        if ui.button("Pick probe…").clicked()
                            && let Some(path) =
                                picker.pick_file("Select probe executable", "Executable", &["exe"])
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::HashExecutable {
                                path,
                                target: HashTarget::SettingsProbe,
                            }));
                        }
                    });
                    ui.label(
                        RichText::new(format!(
                            "Probe SHA-256: {}",
                            state.settings.desktop_probe_sha256
                        ))
                        .color(pal.text_muted)
                        .size(11.0),
                    );
                    ui.horizontal(|ui| {
                        ui.label("Probe args:");
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut state.settings.desktop_probe_args)
                                    .desired_width(180.0),
                            )
                            .changed()
                        {
                            state.settings.dirty = true;
                        }
                        ui.label("Window class:");
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut state.settings.desktop_window_class)
                                    .desired_width(160.0),
                            )
                            .changed()
                        {
                            state.settings.dirty = true;
                        }
                    });
                }
            }
        });
}

fn render_integrations(
    ctx: &egui::Context,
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

    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("LLM Providers (provider capability) & MCP Registration (mcp_config capability)").strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Pinned LLM Providers:");
                for p in &provider_plugins {
                    if ui
                        .selectable_label(state.settings.selected_integration == p.id, &p.id)
                        .clicked()
                    {
                        state.settings.selected_integration = p.id.clone();
                        state.settings.integration_preview = None;
                    }
                }
                if provider_plugins.is_empty() {
                    ui.label(RichText::new("(none pinned)").color(pal.text_muted));
                }
            });
            ui.horizontal(|ui| {
                ui.label("Pinned MCP Hosts:");
                for p in &mcp_plugins {
                    if ui
                        .selectable_label(state.settings.selected_integration == p.id, &p.id)
                        .clicked()
                    {
                        state.settings.selected_integration = p.id.clone();
                        state.settings.integration_preview = None;
                    }
                }
                if mcp_plugins.is_empty() {
                    ui.label(RichText::new("(none pinned)").color(pal.text_muted));
                }
            });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Target:");
                for (t, lbl) in [
                    (ProviderTarget::All, "All"),
                    (ProviderTarget::Provider, "Provider only"),
                    (ProviderTarget::Mcp, "MCP only"),
                ] {
                    ui.selectable_value(&mut state.settings.integration_target, t, lbl);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Relay URL:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.settings.integration_relay_url)
                        .desired_width(220.0),
                );
                ui.label("MCP role:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.settings.integration_mcp_role)
                        .desired_width(110.0)
                        .hint_text("optional"),
                );
            });
            ui.horizontal(|ui| {
                ui.label("Custom config path:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.settings.integration_config_path)
                        .desired_width(260.0)
                        .hint_text("optional override"),
                );
                if ui.small_button("Browse…").clicked()
                    && let Some(p) = picker.pick_file("Select integration config", "JSON", &["json"])
                {
                    state.settings.integration_config_path = p.display().to_string();
                }
            });

            ui.add_space(6.0);
            let has_sel = !state.settings.selected_integration.is_empty();
            let opts = build_provider_opts(&state.settings);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(has_sel, egui::Button::new("Plan / Inspect"))
                    .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::PrepareIntegration {
                        action: ProviderAction::Plan,
                        options: opts.clone(),
                        for_confirm: false,
                        for_setup: false,
                    }));
                }
                if ui
                    .add_enabled(has_sel, egui::Button::new("Install / Update…"))
                    .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::PrepareIntegration {
                        action: ProviderAction::Update,
                        options: opts.clone(),
                        for_confirm: true,
                        for_setup: false,
                    }));
                }
                if ui
                    .add_enabled(has_sel, egui::Button::new("Rollback…"))
                    .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::PrepareIntegration {
                        action: ProviderAction::Rollback,
                        options: opts.clone(),
                        for_confirm: true,
                        for_setup: false,
                    }));
                }
                if ui
                    .add_enabled(has_sel, egui::Button::new("Uninstall…"))
                    .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::PrepareIntegration {
                        action: ProviderAction::Uninstall,
                        options: opts,
                        for_confirm: true,
                        for_setup: false,
                    }));
                }
            });
        });

    if let Some((ok, ref msg)) = state.settings.integration_msg {
        ui.add_space(6.0);
        ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
    }

    if let Some(preview) = state.settings.integration_preview.clone() {
        ui.add_space(8.0);
        if let Some(ref adv) = preview.duplicate_mcp_advisory {
            Frame::new()
                .stroke(Stroke::new(1.0, pal.pending))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&adv.message).color(pal.pending));
                    if ui
                        .small_button(
                            "Switch this provider to target: provider (remove duplicate MCP)…",
                        )
                        .clicked()
                    {
                        state.settings.integration_target = ProviderTarget::Provider;
                        let opts = build_provider_opts(&state.settings);
                        actions.push(UiAction::Enqueue(WorkerCommand::PrepareIntegration {
                            action: ProviderAction::Update,
                            options: opts,
                            for_confirm: true,
                            for_setup: false,
                        }));
                    }
                });
            ui.add_space(6.0);
        }

        Frame::new()
            .fill(pal.bg_card)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match &preview.delivery {
                    IntegrationDelivery::ManagedFile {
                        config_path,
                        owned,
                        transaction,
                        reversible,
                        managed_keys,
                        routes,
                        proposed_json,
                        is_noop,
                        ..
                    } => {
                        ui.label(
                            RichText::new(format!(
                                "Managed File — {} ({})",
                                preview.plugin,
                                config_path.display()
                            ))
                            .strong(),
                        );
                        ui.label(format!(
                            "Owned: {owned} | Tx #{transaction} | Reversible: {reversible} | No-op: {is_noop} | Keys: {}",
                            managed_keys.join(", ")
                        ));
                        if !routes.is_empty() {
                            ui.label(
                                RichText::new(format!(
                                    "Synced authoritative routes ({}): {}",
                                    routes.len(),
                                    routes
                                        .iter()
                                        .map(|r| format!("{} (ctx {}, out {})", r.id, r.context, r.output_cap))
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                ))
                                .color(pal.text_muted)
                                .size(11.5),
                            );
                        }
                        if let Some(json_str) = proposed_json {
                            let mut shown = json_str.clone();
                            ui.add(
                                egui::TextEdit::multiline(&mut shown)
                                    .code_editor()
                                    .desired_rows(6)
                                    .desired_width(ui.available_width()),
                            );
                        }
                    }
                    IntegrationDelivery::GuidedManual(mode) => {
                        render_guided_manual_card(ctx, ui, mode, pal);
                    }
                }
            });
    }

    if let Some(confirm) = state.settings.pending_integration_confirm.clone() {
        ui.add_space(8.0);
        Frame::new()
            .stroke(Stroke::new(1.5, pal.pending))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "Confirm {:?} for integration '{}'",
                        confirm.action, confirm.preview.plugin
                    ))
                    .color(pal.pending)
                    .strong(),
                );
                let is_manual = matches!(
                    confirm.preview.delivery,
                    IntegrationDelivery::GuidedManual(_)
                );
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(!is_manual, egui::Button::new("Confirm Commit"))
                        .clicked()
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::CommitIntegration {
                            action: confirm.action,
                            options: confirm.options.clone(),
                        }));
                    }
                    if ui.button("Cancel").clicked() {
                        state.settings.pending_integration_confirm = None;
                    }
                });
            });
    }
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
        ui.label(
            RichText::new("Read-only guided registration (no external app databases modified).")
                .color(pal.text_muted)
                .size(11.5),
        );
        ui.add_space(4.0);
        for (i, step) in steps.iter().enumerate() {
            ui.label(format!("{}. {step}", i + 1));
        }
        if !command_args.is_empty() {
            ui.add_space(4.0);
            ui.label(format!("Command: {}", command_args.join(" ")));
        }
        if let Some(cmd) = cli_command {
            ui.horizontal(|ui| {
                ui.label(RichText::new(cmd).monospace());
                if ui.small_button("Copy CLI").clicked() {
                    ctx.copy_text(cmd.clone());
                }
            });
        }
        if let Some(snippet) = snippet_json
            && !snippet.is_empty()
        {
            ui.add_space(4.0);
            let mut copy_buf = snippet.clone();
            ui.add(
                egui::TextEdit::multiline(&mut copy_buf)
                    .code_editor()
                    .desired_rows(6)
                    .desired_width(ui.available_width()),
            );
            if ui.small_button("Copy JSON snippet").clicked() {
                ctx.copy_text(snippet.clone());
            }
        }
        if let Some(hint) = verify_hint
            && !hint.is_empty()
        {
            ui.label(RichText::new(hint).color(pal.text_muted).size(11.5));
        }
    }
}

fn render_plugins_pins(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    ui.label(
        RichText::new(
            "Inert directory inspection of plugins/*/plugin.json (zero executables launched).",
        )
        .color(pal.text_muted)
        .size(11.5),
    );
    ui.add_space(6.0);

    if let Some((ok, ref msg)) = state.settings.plugins_msg {
        ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
        ui.add_space(4.0);
    }

    if let Some((ref pid, is_pin)) = state.settings.pending_pin_confirm.clone() {
        Frame::new()
            .stroke(Stroke::new(1.5, pal.pending))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(format!(
                        "Confirm {} plugin '{pid}' in plugins/pins.json?",
                        if is_pin { "pinning" } else { "unpinning" }
                    ))
                    .color(pal.pending)
                    .strong(),
                );
                ui.horizontal(|ui| {
                    if ui.button("Confirm").clicked() {
                        actions.push(UiAction::Enqueue(WorkerCommand::PinPlugin {
                            plugin_id: pid.clone(),
                            pin: is_pin,
                        }));
                    }
                    if ui.button("Cancel").clicked() {
                        state.settings.pending_pin_confirm = None;
                    }
                });
            });
        ui.add_space(6.0);
    }

    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            Grid::new("plugins_pins_grid")
                .num_columns(6)
                .striped(true)
                .spacing([10.0, 6.0])
                .show(ui, |ui| {
                    for hdr in [
                        "ID",
                        "Kind",
                        "Capabilities",
                        "Status",
                        "Exe SHA-256",
                        "Action",
                    ] {
                        ui.label(RichText::new(hdr).strong());
                    }
                    ui.end_row();
                    let list = state.settings.discovered_plugins.clone();
                    for p in list {
                        ui.label(&p.id);
                        ui.label(p.kind.as_deref().unwrap_or("-"));
                        ui.label(p.capabilities.join(", "));
                        let (st_lbl, st_col) = match p.status {
                            PluginPinStatus::PinnedAndVerified => {
                                ("Pinned & Verified", pal.running)
                            }
                            PluginPinStatus::Unpinned => ("Unpinned", pal.stopped),
                            PluginPinStatus::HashMismatch => ("Hash Mismatch", pal.error),
                            PluginPinStatus::Missing => ("Missing", pal.error),
                            PluginPinStatus::InvalidManifest => ("Invalid Manifest", pal.error),
                        };
                        ui.label(RichText::new(st_lbl).color(st_col));
                        ui.label(
                            p.executable_sha256
                                .as_deref()
                                .map(|h| format!("{}…", &h[..12.min(h.len())]))
                                .unwrap_or_else(|| "-".into()),
                        );
                        ui.horizontal(|ui| match p.status {
                            PluginPinStatus::Unpinned | PluginPinStatus::HashMismatch => {
                                let lbl = if p.status == PluginPinStatus::HashMismatch {
                                    "Re-pin…"
                                } else {
                                    "Pin…"
                                };
                                if ui.small_button(lbl).clicked() {
                                    state.settings.pending_pin_confirm = Some((p.id.clone(), true));
                                }
                            }
                            PluginPinStatus::PinnedAndVerified | PluginPinStatus::Missing => {
                                if ui.small_button("Unpin…").clicked() {
                                    state.settings.pending_pin_confirm =
                                        Some((p.id.clone(), false));
                                }
                            }
                            PluginPinStatus::InvalidManifest => {
                                ui.label(
                                    RichText::new(p.detail.as_deref().unwrap_or("invalid"))
                                        .color(pal.error)
                                        .size(11.0),
                                );
                            }
                        });
                        ui.end_row();
                    }
                });
        });
}

fn render_config_apply_footer(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("Safe Apply & 1-Step Config Rollback").strong());
                if state.settings.dirty {
                    ui.label(RichText::new("(unsaved changes)").color(pal.pending));
                }
            });
            if let Some((ok, ref msg)) = state.settings.config_msg {
                ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
            }

            let apply_mode = state.config_apply_mode();
            if let ConfigApplyMode::Disabled(reason) = apply_mode {
                ui.label(RichText::new(reason).color(pal.pending).size(11.5));
            }

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if ui.button("Validate & Review Diff").clicked() {
                    match state.settings.build_draft() {
                        Ok((relay, desktop)) => {
                            actions.push(UiAction::Enqueue(WorkerCommand::PlanConfig {
                                relay,
                                allow_remote_backend: state.settings.allow_remote_backend,
                                desktop,
                                for_setup: false,
                            }));
                        }
                        Err(e) => {
                            state.settings.config_msg = Some((false, e));
                        }
                    }
                }
                if ui
                    .add_enabled(
                        state.can_rollback_config(),
                        egui::Button::new("Rollback Previous Config…"),
                    )
                    .clicked()
                {
                    state.settings.pending_rollback_confirm = true;
                }
            });

            if state.settings.pending_rollback_confirm {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Restore prior config/relay.json and config/pins.json?")
                            .color(pal.pending),
                    );
                    if ui.button("Confirm Rollback").clicked() {
                        actions.push(UiAction::Enqueue(WorkerCommand::RollbackConfig));
                    }
                    if ui.button("Cancel").clicked() {
                        state.settings.pending_rollback_confirm = false;
                    }
                });
            }

            if let Some(plan) = state.settings.pending_plan.clone() {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!(
                        "Validated diff — relay SHA-256 {}… | pins SHA-256 {}… | no-op: {}",
                        &plan.proposed_relay.sha256[..12],
                        &plan.proposed_pins.sha256[..12],
                        plan.is_noop
                    ))
                    .size(11.5),
                );
                let mut preview_text = plan.proposed_relay.text.clone();
                ui.add(
                    egui::TextEdit::multiline(&mut preview_text)
                        .code_editor()
                        .desired_rows(5)
                        .desired_width(ui.available_width()),
                );
                ui.add_space(4.0);
                match apply_mode {
                    ConfigApplyMode::DirectStopped => {
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(!plan.is_noop, egui::Button::new("Backup & Apply"))
                                .clicked()
                            {
                                actions.push(UiAction::Enqueue(WorkerCommand::ApplyConfig {
                                    plan,
                                    stop_run_id: None,
                                    start_after_port: None,
                                    for_setup: false,
                                    setup_provider: None,
                                }));
                            }
                            if ui.button("Discard Preview").clicked() {
                                state.settings.pending_plan = None;
                            }
                        });
                    }
                    ConfigApplyMode::StopThenApply(run_id) => {
                        ui.checkbox(
                            &mut state.settings.start_after_apply,
                            "Start relay after applying",
                        );
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    !plan.is_noop,
                                    egui::Button::new("Stop Relay, Backup & Apply"),
                                )
                                .clicked()
                            {
                                actions.push(UiAction::Enqueue(WorkerCommand::ApplyConfig {
                                    plan,
                                    stop_run_id: Some(run_id),
                                    start_after_port: state
                                        .settings
                                        .start_after_apply
                                        .then_some(state.port),
                                    for_setup: false,
                                    setup_provider: None,
                                }));
                            }
                            if ui.button("Discard Preview").clicked() {
                                state.settings.pending_plan = None;
                            }
                        });
                    }
                    ConfigApplyMode::Disabled(_) => {}
                }
            }
        });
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

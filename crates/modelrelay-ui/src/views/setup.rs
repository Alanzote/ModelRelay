//! Guided 4-step `Initial Setup` wizard (`Plugins & Backend`, `Starter Profiles`,
//! `Optional Integrations & MCP Owner`, `Review & Apply`).
//!
//! Strictly capability-driven and vendor-agnostic; never auto-loads a model when idle.
use crate::{
    state::{AppState, HashTarget, McpOwnerChoice, UiAction, WorkerCommand},
    theme::Palette,
    views::settings::render_guided_manual_card,
};
use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use modelrelay_ops::{
    plugins::PluginPinStatus,
    provider::{Action as ProviderAction, IntegrationDelivery, Options as ProviderOptions},
};
use modelrelay_tray_platform::FilePicker;
use std::net::SocketAddr;

pub fn render_setup_wizard(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    ui.horizontal(|ui| {
        ui.heading(format!("Initial Setup — Step {} of 4", state.setup.step));
        ui.add_space(12.0);
        if ui.small_button("Exit Wizard").clicked() {
            actions.push(UiAction::CloseSetupWizard);
        }
    });
    ui.label(
        RichText::new(
            "Review plugins, connect your backend, validate starter profiles, and optionally configure integrations. Applying setup never auto-loads a model.",
        )
        .color(pal.text_muted)
        .size(11.5),
    );
    ui.add_space(8.0);

    match state.setup.step {
        1 => render_step1(ui, state, pal, picker, actions),
        2 => render_step2(ui, state, pal, actions),
        3 => render_step3(ctx, ui, state, pal, actions),
        _ => render_step4(ui, state, pal, actions),
    }
}

fn render_step1(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Step 1 — Plugins & Backend Connection").strong().size(14.0));
            ui.add_space(4.0);

            // Inert plugin review + quick pinning
            let plugins = state.settings.discovered_plugins.clone();
            if plugins.is_empty() {
                ui.label(
                    RichText::new("No plugins found under plugins/. Place reviewed plugins beside ModelRelay and click Refresh.")
                        .color(pal.error),
                );
            } else {
                for p in &plugins {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{} ({}) [{}]",
                            p.id,
                            p.kind.as_deref().unwrap_or("?"),
                            p.capabilities.join(", ")
                        ));
                        if p.status == PluginPinStatus::PinnedAndVerified {
                            ui.label(RichText::new("Pinned").color(pal.running));
                        } else if matches!(
                            p.status,
                            PluginPinStatus::Unpinned | PluginPinStatus::HashMismatch
                        ) && ui.small_button("Review & Pin").clicked()
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::PinPlugin {
                                plugin_id: p.id.clone(),
                                pin: true,
                            }));
                        }
                    });
                }
            }

            ui.add_space(8.0);
            let pinned_backends: Vec<String> = plugins
                .iter()
                .filter(|p| {
                    p.kind.as_deref() == Some("backend")
                        && p.status == PluginPinStatus::PinnedAndVerified
                })
                .map(|p| p.id.clone())
                .collect();
            if state.setup.backend_plugin.is_empty()
                && let Some(first) = pinned_backends.first()
            {
                state.setup.backend_plugin = first.clone();
            }

            ui.horizontal(|ui| {
                ui.label("Backend plugin:");
                egui::ComboBox::from_id_salt("setup_backend_plugin")
                    .selected_text(if state.setup.backend_plugin.is_empty() {
                        "(pin a backend above)"
                    } else {
                        state.setup.backend_plugin.as_str()
                    })
                    .show_ui(ui, |ui| {
                        for id in &pinned_backends {
                            ui.selectable_value(&mut state.setup.backend_plugin, id.clone(), id);
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.label("Endpoint (IP:port):");
                ui.add(
                    egui::TextEdit::singleline(&mut state.setup.endpoint_text).desired_width(180.0),
                );
                if ui
                    .checkbox(
                        &mut state.setup.allow_remote_backend,
                        "Allow non-loopback (LAN/VPN)",
                    )
                    .changed()
                    && state.setup.allow_remote_backend
                {
                    state.setup.desktop_enabled = false;
                    state.setup.desktop_image.clear();
                    state.setup.desktop_sha256.clear();
                }
            });
            if state.setup.allow_remote_backend {
                ui.label(
                    RichText::new(
                        "Warning: unencrypted HTTP/WebSocket traffic — trusted LAN/VPN only. Local desktop management disabled.",
                    )
                    .color(pal.pending)
                    .size(11.5),
                );
            } else {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut state.setup.desktop_enabled, "Optional local desktop binary");
                    if state.setup.desktop_enabled {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.setup.desktop_image)
                                .desired_width(240.0),
                        );
                        if ui.small_button("Browse…").clicked()
                            && let Some(p) =
                                picker.pick_file("Select backend executable", "Executable", &["exe"])
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::HashExecutable {
                                path: p,
                                target: HashTarget::SetupDesktop,
                            }));
                        }
                    }
                });
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let valid_ep = state.setup.endpoint_text.trim().parse::<SocketAddr>().ok();
                if ui
                    .add_enabled(
                        !state.setup.backend_plugin.is_empty() && valid_ep.is_some(),
                        egui::Button::new("Discover Models (Read-Only Probe)"),
                    )
                    .clicked()
                    && let Some(ep) = valid_ep
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::DiscoverModels {
                        plugin_id: state.setup.backend_plugin.clone(),
                        endpoint: ep,
                        allow_remote_backend: state.setup.allow_remote_backend,
                    }));
                }
                if let Some((ok, ref msg)) = state.setup.discovery_msg {
                    ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
                }
            });
            if !state.setup.discovered_models.is_empty() {
                ui.horizontal(|ui| {
                    ui.label("Discovered:");
                    egui::ComboBox::from_id_salt("setup_discovered_models")
                        .selected_text(&state.setup.model_key)
                        .show_ui(ui, |ui| {
                            for m in &state.setup.discovered_models {
                                ui.selectable_value(
                                    &mut state.setup.model_key,
                                    m.key.clone(),
                                    format!("{} ({})", m.display_name, m.key),
                                );
                            }
                        });
                });
            }
            ui.horizontal(|ui| {
                ui.label("Model key:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.setup.model_key)
                        .desired_width(300.0)
                        .hint_text("Enter backend model key or discover above"),
                );
            });
        });

    ui.add_space(10.0);
    let can_next =
        !state.setup.backend_plugin.is_empty() && !state.setup.model_key.trim().is_empty();
    if ui
        .add_enabled(can_next, egui::Button::new("Next: Starter Profiles →"))
        .clicked()
    {
        state.setup.step = 2;
        actions.push(UiAction::Enqueue(WorkerCommand::LoadStarterPresets {
            plugin_id: state.setup.backend_plugin.clone(),
        }));
    }
}

fn render_step2(ui: &mut Ui, state: &mut AppState, pal: &Palette, actions: &mut Vec<UiAction>) {
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Step 2 — Starter Profiles & Routes")
                    .strong()
                    .size(14.0),
            );
            ui.add_space(4.0);
            if state.setup.presets.is_empty() {
                ui.label(
                    RichText::new(
                        "Loading starter presets from backend plugin (or none advertised).",
                    )
                    .color(pal.text_muted),
                );
            } else {
                let presets = state.setup.presets.clone();
                for (i, pr) in presets.iter().enumerate() {
                    if ui
                        .selectable_label(
                            state.setup.selected_preset == i,
                            format!("{} — {}", pr.name, pr.description),
                        )
                        .clicked()
                    {
                        state.setup.apply_starter_preset(i);
                    }
                }
            }

            ui.add_space(6.0);
            for p in &mut state.setup.profiles {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&p.id).strong());
                    ui.label("Context:");
                    ui.add(egui::DragValue::new(&mut p.context).range(1024..=1_048_576));
                    ui.label("Max parallel:");
                    ui.add(egui::DragValue::new(&mut p.max_parallel).range(1..=8));
                });
            }

            ui.add_space(6.0);
            if ui.button("Validate Profiles Against Backend").clicked() {
                match state
                    .setup
                    .build_setup_draft(&state.settings.discovered_plugins)
                {
                    Ok((relay, desktop)) => {
                        actions.push(UiAction::Enqueue(WorkerCommand::PlanConfig {
                            relay,
                            allow_remote_backend: state.setup.allow_remote_backend,
                            desktop,
                            for_setup: true,
                        }));
                    }
                    Err(e) => {
                        state.setup.step2_msg = Some((false, e));
                    }
                }
            }
            if let Some((ok, ref msg)) = state.setup.step2_msg {
                ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
            }
        });

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if ui.button("← Back").clicked() {
            state.setup.step = 1;
        }
        if ui
            .add_enabled(
                state.setup.validated_plan.is_some(),
                egui::Button::new("Next: Integrations (Optional) →"),
            )
            .clicked()
        {
            state.setup.step = 3;
        }
    });
}

fn render_step3(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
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
            ui.label(
                RichText::new("Step 3 — Integrations: LLM Provider & Single MCP Owner (Optional)")
                    .strong()
                    .size(14.0),
            );
            ui.add_space(6.0);

            ui.label(RichText::new("LLM Provider:").strong());
            ui.horizontal(|ui| {
                ui.selectable_value(&mut state.setup.selected_provider, None, "Skip");
                for p in &provider_plugins {
                    ui.selectable_value(
                        &mut state.setup.selected_provider,
                        Some(p.id.clone()),
                        &p.id,
                    );
                }
            });

            ui.add_space(6.0);
            ui.label(RichText::new("MCP Owner (single selection prevents duplicates):").strong());
            ui.radio_value(
                &mut state.setup.mcp_owner,
                McpOwnerChoice::Skip,
                "Skip MCP setup",
            );
            for p in &mcp_plugins {
                let is_platform = p.kind.as_deref() == Some("platform")
                    || !p.capabilities.iter().any(|c| c == "provider");
                let choice = if is_platform {
                    McpOwnerChoice::SharedPlatform(p.id.clone())
                } else {
                    McpOwnerChoice::StandaloneProvider(p.id.clone())
                };
                let label = if is_platform {
                    format!(
                        "{} (shared host — scopes LLM provider to provider-only)",
                        p.id
                    )
                } else {
                    format!("{} (standalone provider + MCP)", p.id)
                };
                ui.radio_value(&mut state.setup.mcp_owner, choice, label);
            }

            ui.add_space(6.0);
            let target = state.setup.effective_provider_target();
            ui.label(
                RichText::new(format!("Effective LLM provider target: {target:?}"))
                    .color(pal.text_muted)
                    .size(11.5),
            );
            if let McpOwnerChoice::SharedPlatform(ref host_id) = state.setup.mcp_owner
                && ui
                    .small_button(format!("Preview {host_id} MCP instructions"))
                    .clicked()
            {
                actions.push(UiAction::Enqueue(WorkerCommand::PrepareIntegration {
                    action: ProviderAction::Plan,
                    options: ProviderOptions {
                        plugin: host_id.clone(),
                        target: modelrelay_ops::provider::Target::Mcp,
                        config: None,
                        relay_url: format!("http://127.0.0.1:{}/v1", state.port),
                        mcp_role: None,
                        plugins_dir: None,
                        installation_dir: None,
                        modelrelay_exe: None,
                    },
                    for_confirm: false,
                    for_setup: true,
                }));
            }

            if let Some((ok, ref msg)) = state.setup.step3_msg {
                ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
            }
            if let Some(ref prev) = state.setup.step3_preview
                && let IntegrationDelivery::GuidedManual(ref mode) = prev.delivery
            {
                ui.add_space(6.0);
                render_guided_manual_card(ctx, ui, mode, pal);
            }
        });

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if ui.button("← Back").clicked() {
            state.setup.step = 2;
        }
        if ui.button("Next: Review & Apply →").clicked() {
            state.setup.step = 4;
        }
    });
}

fn render_step4(ui: &mut Ui, state: &mut AppState, pal: &Palette, actions: &mut Vec<UiAction>) {
    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Step 4 — Review & Apply Setup")
                    .strong()
                    .size(14.0),
            );
            ui.add_space(4.0);
            if let Some(ref plan) = state.setup.validated_plan {
                ui.label(format!(
                    "config/relay.json SHA-256: {}…",
                    &plan.proposed_relay.sha256[..16]
                ));
                ui.label(format!(
                    "config/pins.json SHA-256:  {}…",
                    &plan.proposed_pins.sha256[..16]
                ));
                if let Some(ref prov) = state.setup.selected_provider {
                    ui.label(format!(
                        "Optional provider integration: {prov} (target: {:?})",
                        state.setup.effective_provider_target()
                    ));
                }
                let mut text = plan.proposed_relay.text.clone();
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .code_editor()
                        .desired_rows(7)
                        .desired_width(ui.available_width()),
                );
            } else {
                ui.label(
                    RichText::new("Return to Step 2 and validate profiles before applying.")
                        .color(pal.error),
                );
            }
            if let Some((ok, ref msg)) = state.setup.result_msg {
                ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
            }
        });

    ui.add_space(10.0);
    ui.horizontal(|ui| {
        if ui.button("← Back").clicked() {
            state.setup.step = 3;
        }
        if let Some(plan) = state.setup.validated_plan.clone() {
            let setup_provider =
                state
                    .setup
                    .selected_provider
                    .as_ref()
                    .map(|prov| ProviderOptions {
                        plugin: prov.clone(),
                        target: state.setup.effective_provider_target(),
                        config: None,
                        relay_url: format!("http://127.0.0.1:{}/v1", state.port),
                        mcp_role: None,
                        plugins_dir: None,
                        installation_dir: None,
                        modelrelay_exe: None,
                    });
            if ui
                .add_enabled(state.pending.is_none(), egui::Button::new("Apply Setup"))
                .clicked()
            {
                actions.push(UiAction::Enqueue(WorkerCommand::ApplyConfig {
                    plan,
                    stop_run_id: None,
                    start_after_port: None,
                    for_setup: true,
                    setup_provider,
                }));
            }
        }
    });
}

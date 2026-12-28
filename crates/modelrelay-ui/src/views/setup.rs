//! Contextual 4-step `Initial Setup` wizard (`Backend`, `Profiles`, `Integrations`,
//! `Review & Apply`) with a horizontal stepper bar and friendly user guidance.
//!
//! Strictly capability-driven and vendor-agnostic; never auto-loads a model when idle.
use crate::{
    icons::Icon,
    state::{AppState, HashTarget, McpOwnerChoice, UiAction, WorkerCommand},
    theme::Palette,
    views::settings::render_guided_manual_card,
    widgets::{self, ButtonTone, ModalSize, ModalTone},
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};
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
    // Header row: single-line title + Exit button, full-width subtitle below.
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Initial Setup")
                .color(pal.text_primary)
                .strong()
                .size(18.0),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::action_button(
                ui,
                Icon::Close,
                "Exit Wizard",
                ButtonTone::Default,
                true,
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::CloseSetupWizard);
            }
        });
    });
    ui.label(
        RichText::new(
            "Connect your local backend, choose starter profiles, and optionally link your editor or agent tools. Setup never loads a model automatically.",
        )
        .color(pal.text_muted)
        .size(12.0),
    );

    ui.add_space(12.0);

    // 4-step horizontal stepper bar
    ui.columns(4, |cols| {
        widgets::stepper_item(&mut cols[0], 1, "Backend", state.setup.step, pal);
        widgets::stepper_item(&mut cols[1], 2, "Profiles", state.setup.step, pal);
        widgets::stepper_item(&mut cols[2], 3, "Integrations", state.setup.step, pal);
        widgets::stepper_item(&mut cols[3], 4, "Review & Apply", state.setup.step, pal);
    });

    ui.add_space(12.0);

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
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Plugins & Backend Connection")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Approve the plugins you want ModelRelay to use, then point to your model backend.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);

        let plugins = state.settings.discovered_plugins.clone();
        if plugins.is_empty() {
            ui.label(
                RichText::new(
                    "No plugins were found in the plugins/ folder. Place plugins alongside ModelRelay and click Refresh.",
                )
                .color(pal.error)
                .size(12.5),
            );
        } else {
            for p in &plugins {
                Frame::new()
                    .fill(pal.bg_inset)
                    .stroke(Stroke::new(1.0, pal.border_soft))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        widgets::header_row(ui, |ui| {
                            ui.label(
                                RichText::new(p.display_title())
                                    .color(pal.text_primary)
                                    .strong()
                                    .size(13.0),
                            );
                            if let Some(kind) = p.kind.as_deref().or(p.pinned_kind.as_deref()) {
                                widgets::plugin_kind_pill(ui, kind, pal);
                            }
                            let mut meta = Vec::new();
                            if p.display_name.as_deref().is_some_and(|n| n != p.id) {
                                meta.push(p.id.clone());
                            }
                            if let Some(ref ver) = p.version {
                                meta.push(format!("v{ver}"));
                            }
                            if !meta.is_empty() {
                                ui.label(
                                    RichText::new(meta.join(" · "))
                                        .monospace()
                                        .color(pal.text_muted)
                                        .size(11.0),
                                );
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if p.status == PluginPinStatus::PinnedAndVerified {
                                    widgets::status_pill(ui, "Approved", pal.running, true, pal);
                                } else if matches!(
                                    p.status,
                                    PluginPinStatus::Unpinned | PluginPinStatus::HashMismatch
                                ) && widgets::action_button(
                                    ui,
                                    Icon::Shield,
                                    "Approve",
                                    ButtonTone::Primary,
                                    true,
                                    pal,
                                )
                                .clicked()
                                {
                                    actions.push(UiAction::Enqueue(WorkerCommand::PinPlugin {
                                        plugin_id: p.id.clone(),
                                        pin: true,
                                    }));
                                }
                            });
                        });
                        if let Some(ref desc) = p.description {
                            ui.add_space(3.0);
                            ui.label(RichText::new(desc).color(pal.text_secondary).size(11.5));
                        }
                        if !p.capabilities.is_empty() {
                            ui.add_space(5.0);
                            widgets::capability_chip_strip(ui, &p.capabilities, pal);
                        }
                    });
                ui.add_space(6.0);
            }
        }

        ui.add_space(8.0);
        let pinned_backends: Vec<_> = plugins
            .iter()
            .filter(|p| {
                p.kind.as_deref() == Some("backend")
                    && p.status == PluginPinStatus::PinnedAndVerified
            })
            .cloned()
            .collect();
        if state.setup.backend_plugin.is_empty()
            && let Some(first) = pinned_backends.first()
        {
            state.setup.backend_plugin = first.id.clone();
        }

        let mut selected_backend = state.setup.backend_plugin.clone();
        let selected_backend_label = if selected_backend.is_empty() {
            "(approve a backend above)".to_owned()
        } else {
            pinned_backends
                .iter()
                .find(|p| p.id == selected_backend)
                .map(|p| p.display_label_with_id())
                .unwrap_or_else(|| selected_backend.clone())
        };
        ui.horizontal(|ui| {
            ui.label("Backend plugin:");
            egui::ComboBox::from_id_salt("setup_backend_plugin")
                .selected_text(selected_backend_label)
                .show_ui(ui, |ui| {
                    for bp in &pinned_backends {
                        ui.selectable_value(
                            &mut selected_backend,
                            bp.id.clone(),
                            bp.display_label_with_id(),
                        );
                    }
                });
        });
        if selected_backend != state.setup.backend_plugin {
            state.setup.backend_plugin = selected_backend.clone();
            actions.push(UiAction::Enqueue(WorkerCommand::LoadBackendSchema {
                plugin_id: selected_backend,
            }));
        }
        let endpoint_hint = state
            .settings
            .backend_schema
            .as_ref()
            .and_then(|s| s.default_endpoint)
            .map(|e| e.to_string())
            .unwrap_or_else(|| "127.0.0.1:<port>".to_owned());
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Backend address (IP:port):");
            ui.add(
                egui::TextEdit::singleline(&mut state.setup.endpoint_text)
                    .desired_width(190.0)
                    .hint_text(&endpoint_hint),
            );
            if ui
                .checkbox(
                    &mut state.setup.allow_remote_backend,
                    "Allow remote LAN/VPN backend",
                )
                .changed()
                && state.setup.allow_remote_backend
            {
                state.setup.desktop_enabled = false;
                state.setup.desktop_image.clear();
                state.setup.desktop_sha256.clear();
            }
        });
        let desktop_preset = state
            .settings
            .backend_schema
            .as_ref()
            .and_then(|s| s.desktop_preset.clone());
        let default_ep = state
            .settings
            .backend_schema
            .as_ref()
            .and_then(|s| s.default_endpoint);
        let supports_desktop = state
            .settings
            .backend_schema
            .as_ref()
            .is_none_or(|s| s.supports_local_desktop);
        if state.setup.allow_remote_backend {
            ui.label(
                RichText::new(
                    "Note: remote backend connections are unencrypted — use only on a trusted LAN or private VPN. Local app auto-launch is disabled.",
                )
                .color(pal.pending)
                .size(12.0),
            );
        } else if supports_desktop || state.setup.desktop_enabled {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.checkbox(
                    &mut state.setup.desktop_enabled,
                    "Optional: auto-start & stop local backend app",
                );
                if let Some(ref preset) = desktop_preset
                    && widgets::action_button(
                        ui,
                        Icon::Search,
                        "Auto-Detect",
                        ButtonTone::Default,
                        true,
                        pal,
                    )
                    .on_hover_text(
                        "Automatically find the backend app and CLI and fill in auto-start/stop settings",
                    )
                    .clicked()
                {
                    let ep = state
                        .setup
                        .endpoint_text
                        .trim()
                        .parse::<SocketAddr>()
                        .ok()
                        .or(default_ep);
                    actions.push(UiAction::Enqueue(WorkerCommand::AutoDetectDesktop {
                        preset: preset.clone(),
                        endpoint: ep,
                        for_setup: true,
                    }));
                }
            });
            if state.setup.desktop_enabled {
                ui.horizontal(|ui| {
                    ui.label("App executable:");
                    ui.add(
                        egui::TextEdit::singleline(&mut state.setup.desktop_image)
                            .desired_width(280.0),
                    );
                    if widgets::action_button(
                        ui,
                        Icon::Folder,
                        "Browse…",
                        ButtonTone::Default,
                        true,
                        pal,
                    )
                    .clicked()
                        && let Some(p) =
                            picker.pick_file("Select backend executable", "Executable", &["exe"])
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::HashExecutable {
                            path: p,
                            target: HashTarget::SetupDesktop,
                        }));
                    }
                });
            }
            if let Some((ok, ref msg)) = state.setup.desktop_detect_msg {
                ui.label(
                    RichText::new(msg)
                        .color(if ok { pal.running } else { pal.error })
                        .size(12.0),
                );
            }
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let valid_ep = state.setup.endpoint_text.trim().parse::<SocketAddr>().ok();
            if widgets::action_button(
                ui,
                Icon::Search,
                "Discover Models",
                ButtonTone::Primary,
                !state.setup.backend_plugin.is_empty() && valid_ep.is_some(),
                pal,
            )
            .on_hover_text("Checks installed models on your backend without loading any")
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
            ui.add_space(4.0);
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
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Model key:");
            ui.add(
                egui::TextEdit::singleline(&mut state.setup.model_key)
                    .desired_width(320.0)
                    .hint_text("Enter a model key or discover available models above"),
            );
        });
    });

    ui.add_space(12.0);
    let can_next =
        !state.setup.backend_plugin.is_empty() && !state.setup.model_key.trim().is_empty();
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Step 1 of 4 — Select an approved backend and model key to continue.")
                .color(pal.text_muted)
                .size(12.0),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::action_button(
                ui,
                Icon::ChevronRight,
                "Next: Profiles",
                ButtonTone::Primary,
                can_next,
                pal,
            )
            .clicked()
            {
                state.setup.step = 2;
                actions.push(UiAction::Enqueue(WorkerCommand::LoadStarterPresets {
                    plugin_id: state.setup.backend_plugin.clone(),
                }));
            }
        });
    });
}

fn render_step2(ui: &mut Ui, state: &mut AppState, pal: &Palette, actions: &mut Vec<UiAction>) {
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Starter Profiles & Routes")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Pick a recommended starter preset and adjust context length or concurrency if needed.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);
        if state.setup.presets.is_empty() {
            ui.label(
                RichText::new("Loading starter presets from the selected backend plugin...")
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

        ui.add_space(8.0);
        for p in &mut state.setup.profiles {
            let mut cap_changed = false;
            ui.horizontal(|ui| {
                ui.label(RichText::new(&p.id).monospace().strong());
                ui.add_space(8.0);
                ui.label("Context:");
                cap_changed |= ui
                    .add(egui::DragValue::new(&mut p.context).range(1024..=1_048_576))
                    .changed();
                ui.add_space(8.0);
                ui.label("Max parallel:");
                cap_changed |= ui
                    .add(egui::DragValue::new(&mut p.max_parallel).range(1..=4))
                    .changed();
            });
            if cap_changed {
                if p.max_parallel > 1 {
                    p.unified_kv_cache = true;
                }
                if !p.use_raw_json
                    && let Some(ref schema) = state.settings.backend_schema
                    && crate::views::schema_form::sync_bound_profile_fields(
                        schema,
                        &mut p.settings_map,
                        p.context,
                        p.max_parallel,
                        p.unified_kv_cache,
                    )
                {
                    p.sync_raw_from_map();
                }
            }
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if widgets::action_button(
                ui,
                Icon::Check,
                "Validate Profiles",
                ButtonTone::Primary,
                true,
                pal,
            )
            .clicked()
            {
                match state
                    .setup
                    .build_setup_draft(&state.settings.discovered_plugins)
                {
                    Ok((relay, desktop)) => {
                        actions.push(UiAction::Enqueue(WorkerCommand::PlanConfig {
                            relay,
                            allow_remote_backend: state.setup.allow_remote_backend,
                            cancel_mode: modelrelay_core::CancelMode::Drain,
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
    });

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if widgets::action_button(
            ui,
            Icon::ChevronLeft,
            "Back",
            ButtonTone::Default,
            true,
            pal,
        )
        .clicked()
        {
            state.setup.step = 1;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::action_button(
                ui,
                Icon::ChevronRight,
                "Next: Integrations",
                ButtonTone::Primary,
                state.setup.validated_plan.is_some(),
                pal,
            )
            .clicked()
            {
                state.setup.step = 3;
            }
        });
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

    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Optional Integrations")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Optionally connect an LLM client and pick one MCP host so tools are registered cleanly without duplicates.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);

        ui.label(RichText::new("LLM Provider:").strong());
        ui.horizontal(|ui| {
            ui.selectable_value(&mut state.setup.selected_provider, None, "Skip");
            for p in &provider_plugins {
                let resp = ui.selectable_value(
                    &mut state.setup.selected_provider,
                    Some(p.id.clone()),
                    p.display_title(),
                );
                if let Some(ref desc) = p.description {
                    resp.on_hover_text(desc);
                }
            }
        });

        ui.add_space(8.0);
        ui.label(RichText::new("MCP Host (choose one):").strong());
        ui.radio_value(
            &mut state.setup.mcp_owner,
            McpOwnerChoice::Skip,
            "Skip MCP setup for now",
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
                    "{} (shared host — avoids duplicate MCP entries)",
                    p.display_title()
                )
            } else {
                format!("{} (provider + MCP)", p.display_title())
            };
            let resp = ui.radio_value(&mut state.setup.mcp_owner, choice, label);
            if let Some(ref desc) = p.description {
                resp.on_hover_text(desc);
            }
        }

        if let McpOwnerChoice::SharedPlatform(ref host_id) = state.setup.mcp_owner {
            let host_title = mcp_plugins
                .iter()
                .find(|p| p.id == *host_id)
                .map(|p| p.display_title())
                .unwrap_or(host_id.as_str());
            ui.add_space(6.0);
            if widgets::action_button(
                ui,
                Icon::Eye,
                &format!("View {host_title} setup steps"),
                ButtonTone::Default,
                true,
                pal,
            )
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
        }

        if let Some((ok, ref msg)) = state.setup.step3_msg {
            ui.add_space(6.0);
            ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
        }
    });

    // Show guided manual host instructions in a centered responsive modal instead of expanding inline.
    if let Some(prev) = state.setup.step3_preview.clone()
        && let IntegrationDelivery::GuidedManual(mode) = prev.delivery
    {
        let should_close = widgets::modal_dialog(
            ctx,
            "setup_guided_manual_modal",
            ModalSize::Medium,
            ModalTone::Accent,
            pal,
            |ui, layout, close| {
                widgets::modal_header(
                    ui,
                    "Guided Integration Setup",
                    ModalTone::Accent,
                    pal,
                    close,
                    |ui| {
                        ui.add_space(6.0);
                        widgets::status_pill(ui, &prev.plugin, pal.accent, false, pal);
                    },
                );
                ui.add_space(6.0);
                let body_h = layout.scroll_height(200.0, 160.0, 420.0);
                widgets::modal_scroll_body(ui, "setup_guided_manual_scroll", body_h, |ui| {
                    render_guided_manual_card(ctx, ui, &mode, pal);
                });
            },
        );
        if should_close {
            state.setup.step3_preview = None;
        }
    }

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if widgets::action_button(
            ui,
            Icon::ChevronLeft,
            "Back",
            ButtonTone::Default,
            true,
            pal,
        )
        .clicked()
        {
            state.setup.step = 2;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::action_button(
                ui,
                Icon::ChevronRight,
                "Next: Review & Apply",
                ButtonTone::Primary,
                true,
                pal,
            )
            .clicked()
            {
                state.setup.step = 4;
            }
        });
    });
}

fn render_step4(ui: &mut Ui, state: &mut AppState, pal: &Palette, actions: &mut Vec<UiAction>) {
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Review & Apply Setup")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new("Confirm the generated relay configuration below before saving.")
                .color(pal.text_muted)
                .size(12.0),
        );
        ui.add_space(8.0);

        if let Some(ref plan) = state.setup.validated_plan {
            if let Some(ref prov) = state.setup.selected_provider {
                ui.label(
                    RichText::new(format!(
                        "Selected integration: {prov} ({:?})",
                        state.setup.effective_provider_target()
                    ))
                    .color(pal.text_secondary)
                    .size(12.5),
                );
                ui.add_space(4.0);
            }
            let mut text = plan.proposed_relay.text.clone();
            ui.add(
                egui::TextEdit::multiline(&mut text)
                    .code_editor()
                    .desired_rows(9)
                    .desired_width(ui.available_width()),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(format!(
                    "Config checksum: {}…",
                    &plan.proposed_relay.sha256[..16]
                ))
                .monospace()
                .color(pal.text_muted)
                .size(11.0),
            );
        } else {
            ui.label(
                RichText::new("Return to Step 2 and click Validate Profiles before applying.")
                    .color(pal.error),
            );
        }
        if let Some((ok, ref msg)) = state.setup.result_msg {
            ui.add_space(6.0);
            ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
        }
    });

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        if widgets::action_button(
            ui,
            Icon::ChevronLeft,
            "Back",
            ButtonTone::Default,
            true,
            pal,
        )
        .clicked()
        {
            state.setup.step = 3;
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
                if widgets::action_button(
                    ui,
                    Icon::Check,
                    "Apply Setup",
                    ButtonTone::Primary,
                    state.pending.is_none(),
                    pal,
                )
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
    });
}

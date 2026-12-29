//! Contextual 5-step `Initial Setup` wizard (`Backend`, `Models`, `Integrations`,
//! `App & Updates`, `Review`) following the Settings pinned-header / scrollable-body /
//! pinned-footer layout pattern and reusing shared Settings components.
//!
//! Strictly capability-driven and vendor-agnostic; never auto-loads a model when idle.
use crate::{
    MAX_LOGIN_DELAY_SECS,
    icons::Icon,
    state::{AppState, HashTarget, McpOwnerChoice, UiAction, WorkerCommand},
    theme::Palette,
    views::settings::{
        input_with_button_row, render_desktop_verify_selector, render_guided_manual_card,
    },
    widgets::{self, ButtonTone, ModalSize, ModalTone},
    window::MAIN_FOOTER_HEIGHT,
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};
use modelrelay_core::{
    DesktopVerifyMode, MAX_UPDATE_CHECK_INTERVAL_HOURS, MIN_UPDATE_CHECK_INTERVAL_HOURS,
    UpdateChannel,
};
use modelrelay_ops::{
    autostart::{AutostartStatusKind, Options as AutostartOptions},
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
    // 1. Pinned Top Header: title + Exit Wizard + subtitle + 4-step horizontal stepper.
    egui::TopBottomPanel::top("mr_setup_header")
        .resizable(false)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(pal.bg_canvas)
                .inner_margin(Margin {
                    left: 20,
                    right: 20,
                    top: 16,
                    bottom: 12,
                }),
        )
        .show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Initial Setup")
                        .color(pal.text_primary)
                        .strong()
                        .size(18.0),
                );
                if state.settings.loaded.is_some() {
                    ui.add_space(6.0);
                    widgets::status_pill(ui, "Reconfiguring", pal.pending, false, pal);
                }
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
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Connect your backend, choose a model and starter profiles, and optionally configure integrations, login startup, and update checks. Setup never loads a model automatically.",
                    )
                    .color(pal.text_muted)
                    .size(12.0),
                )
                .wrap(),
            );
            ui.add_space(10.0);
            ui.columns(5, |cols| {
                widgets::stepper_item(&mut cols[0], 1, "Backend", state.setup.step, pal);
                widgets::stepper_item(&mut cols[1], 2, "Models", state.setup.step, pal);
                widgets::stepper_item(&mut cols[2], 3, "Integrations", state.setup.step, pal);
                widgets::stepper_item(&mut cols[3], 4, "App & Updates", state.setup.step, pal);
                widgets::stepper_item(&mut cols[4], 5, "Review", state.setup.step, pal);
            });
            let r = ui.max_rect();
            ui.painter().hline(
                (r.left() - 20.0)..=(r.right() + 20.0),
                r.bottom() + 12.0,
                Stroke::new(1.0_f32, pal.border),
            );
        });

    // 2. Pinned Bottom Footer (aligned with MAIN_FOOTER_HEIGHT).
    egui::TopBottomPanel::bottom("mr_setup_footer")
        .resizable(false)
        .exact_height(MAIN_FOOTER_HEIGHT)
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
            render_setup_footer(ui, state, pal, actions);
        });

    // 3. Scrollable Middle Content Area.
    egui::CentralPanel::default()
        .frame(
            Frame::new()
                .fill(pal.bg_canvas)
                .inner_margin(Margin::symmetric(20, 16)),
        )
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| match state.setup.step {
                1 => render_step1(ui, state, pal, picker, actions),
                2 => render_step2(ui, state, pal, actions),
                3 => render_step3(ctx, ui, state, pal, actions),
                4 => render_step4_app_updates(ui, state, pal),
                _ => render_step5_review(ui, state, pal),
            });
        });
}

fn render_setup_footer(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let avail = ui.available_size();
    ui.allocate_ui_with_layout(avail, Layout::left_to_right(Align::Center), |ui| {
        match state.setup.step {
            1 => {
                let valid_ep = state
                    .setup
                    .endpoint_text
                    .trim()
                    .parse::<SocketAddr>()
                    .is_ok();
                let can_next = !state.setup.backend_plugin.is_empty() && valid_ep;
                let hint = if state.setup.backend_plugin.is_empty() {
                    "Step 1 of 5 — Approve and select a backend plugin to continue."
                } else if !valid_ep {
                    "Step 1 of 5 — Enter a valid IP:port backend address to continue."
                } else {
                    "Step 1 of 5 — Backend connection ready."
                };
                ui.label(RichText::new(hint).color(pal.text_muted).size(12.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::action_button(
                        ui,
                        Icon::ChevronRight,
                        "Next: Models & Profiles",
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
                        actions.push(UiAction::Enqueue(WorkerCommand::LoadOverviewExtras));
                    }
                });
            }
            2 => {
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
                    state.setup.auto_advance_step2 = false;
                    state.setup.step = 1;
                }
                ui.add_space(10.0);
                let can_next = !state.setup.backend_plugin.is_empty()
                    && !state.setup.model_key.trim().is_empty()
                    && !state.setup.profiles.is_empty()
                    && !state.setup.validating_step2;
                let hint = if state.setup.validating_step2 {
                    "Step 2 of 5 — Validating profiles against backend plugin…"
                } else if state.setup.model_key.trim().is_empty() {
                    "Step 2 of 5 — Discover or enter a model key to continue."
                } else if state.setup.profiles.is_empty() {
                    "Step 2 of 5 — Waiting for starter profiles from backend plugin."
                } else if state.setup.validated_plan.is_some() {
                    "Step 2 of 5 — Profiles validated."
                } else {
                    "Step 2 of 5 — Profiles are validated automatically when you continue."
                };
                ui.label(RichText::new(hint).color(pal.text_muted).size(12.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let next_label = if state.setup.validating_step2 {
                        "Validating…"
                    } else {
                        "Next: Integrations"
                    };
                    if widgets::action_button(
                        ui,
                        Icon::ChevronRight,
                        next_label,
                        ButtonTone::Primary,
                        can_next,
                        pal,
                    )
                    .clicked()
                    {
                        if state.setup.validated_plan.is_some() {
                            state.setup.step = 3;
                        } else {
                            match state
                                .setup
                                .build_setup_draft(&state.settings.discovered_plugins)
                            {
                                Ok((relay, desktop)) => {
                                    state.setup.validating_step2 = true;
                                    state.setup.auto_advance_step2 = true;
                                    state.setup.step2_msg = None;
                                    actions.push(UiAction::Enqueue(WorkerCommand::PlanConfig {
                                        relay,
                                        allow_remote_backend: state.setup.allow_remote_backend,
                                        cancel_mode: modelrelay_core::CancelMode::Drain,
                                        desktop,
                                        update: Some(state.setup.update_policy.clone()),
                                        for_setup: true,
                                    }));
                                }
                                Err(e) => {
                                    state.setup.step2_msg = Some((false, e));
                                }
                            }
                        }
                    }
                });
            }
            3 => {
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
                ui.add_space(10.0);
                let guided_mcp_ok = !matches!(
                    state.setup.mcp_owner,
                    McpOwnerChoice::SharedPlatform(_)
                ) || state.setup.guided_mcp_confirmed;
                let hint = if !guided_mcp_ok {
                    "Complete and confirm the manual MCP setup steps above to continue."
                } else {
                    "Step 3 of 5 — Integrations are optional and can be changed anytime in Settings."
                };
                ui.label(
                    RichText::new(hint)
                        .color(if guided_mcp_ok {
                            pal.text_muted
                        } else {
                            pal.pending
                        })
                        .size(12.0),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::action_button(
                        ui,
                        Icon::ChevronRight,
                        "Next: App & Updates",
                        ButtonTone::Primary,
                        guided_mcp_ok,
                        pal,
                    )
                    .clicked()
                    {
                        state.setup.step = 4;
                        if state.settings.autostart.preview.is_none() {
                            actions.push(UiAction::Enqueue(WorkerCommand::LoadAutostartStatus));
                        }
                    }
                });
            }
            4 => {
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
                ui.add_space(10.0);
                let hint = if state.setup.validating_step2 {
                    "Step 4 of 5 — Updating configuration plan…"
                } else {
                    "Step 4 of 5 — Optional; both defaults stay off and can be changed in Settings."
                };
                ui.label(RichText::new(hint).color(pal.text_muted).size(12.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let needs_replan = state.setup.validated_plan.is_none()
                        || state.setup.planned_update_policy.as_ref()
                            != Some(&state.setup.update_policy);
                    let next_label = if state.setup.validating_step2 {
                        "Preparing…"
                    } else {
                        "Next: Review & Apply"
                    };
                    if widgets::action_button(
                        ui,
                        Icon::ChevronRight,
                        next_label,
                        ButtonTone::Primary,
                        !state.setup.validating_step2,
                        pal,
                    )
                    .clicked()
                    {
                        if !needs_replan {
                            state.setup.step = 5;
                        } else {
                            match state
                                .setup
                                .build_setup_draft(&state.settings.discovered_plugins)
                            {
                                Ok((relay, desktop)) => {
                                    state.setup.validating_step2 = true;
                                    state.setup.auto_advance_step4 = true;
                                    actions.push(UiAction::Enqueue(WorkerCommand::PlanConfig {
                                        relay,
                                        allow_remote_backend: state.setup.allow_remote_backend,
                                        cancel_mode: modelrelay_core::CancelMode::Drain,
                                        desktop,
                                        update: Some(state.setup.update_policy.clone()),
                                        for_setup: true,
                                    }));
                                }
                                Err(e) => {
                                    state.setup.step2_msg = Some((false, e));
                                    state.setup.step = 2;
                                }
                            }
                        }
                    }
                });
            }
            _ => {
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
                    state.setup.step = 4;
                }
                let has_existing = state.settings.loaded.is_some();
                let overwrite_ok = !has_existing || state.setup.overwrite_confirmed;
                let guided_mcp_ok = !matches!(
                    state.setup.mcp_owner,
                    McpOwnerChoice::SharedPlatform(_)
                ) || state.setup.guided_mcp_confirmed;
                let can_apply = state.setup.validated_plan.is_some()
                    && overwrite_ok
                    && guided_mcp_ok
                    && state.pending.is_none();
                ui.add_space(10.0);
                let hint = if state.setup.validated_plan.is_none() {
                    "Return to Step 2 so profiles can be validated."
                } else if !guided_mcp_ok {
                    "Return to Step 3 and confirm the manual MCP setup steps."
                } else if !overwrite_ok {
                    "Confirm overwriting your existing configuration above."
                } else {
                    "Step 5 of 5 — Ready to save configuration (relay stays stopped)."
                };
                ui.label(
                    RichText::new(hint)
                        .color(if can_apply { pal.text_muted } else { pal.pending })
                        .size(12.0),
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let build_provider = |state: &AppState| {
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
                            })
                    };
                    let build_autostart = |state: &AppState| -> Option<AutostartOptions> {
                        if !state.setup.autostart_enable || !can_opt_in_autostart(state) {
                            return None;
                        }
                        Some(AutostartOptions {
                            installation_dir: None,
                            start_relay: state.setup.autostart_start_relay,
                            port: state.setup.autostart_start_relay.then_some(state.port),
                            delay_secs: state.setup.autostart_delay_secs.min(MAX_LOGIN_DELAY_SECS),
                            ..AutostartOptions::default()
                        })
                    };
                    if let Some(plan) = state.setup.validated_plan.clone() {
                        if widgets::action_button(
                            ui,
                            Icon::Check,
                            "Apply Setup",
                            ButtonTone::Primary,
                            can_apply,
                            pal,
                        )
                        .clicked()
                        {
                            state.setup.open_benchmarks_after_apply = false;
                            let setup_provider = build_provider(state);
                            let setup_autostart = build_autostart(state);
                            actions.push(UiAction::Enqueue(WorkerCommand::ApplyConfig {
                                plan: plan.clone(),
                                stop_run_id: None,
                                start_after_port: None,
                                for_setup: true,
                                setup_provider,
                                setup_autostart,
                            }));
                        }
                        if widgets::action_button(
                            ui,
                            Icon::Benchmarks,
                            "Apply & Open Benchmarks",
                            ButtonTone::Default,
                            can_apply,
                            pal,
                        )
                        .on_hover_text(
                            "Save this starter configuration and jump straight to the Benchmarks tab to auto-tune GPU parameters (opt-in; never auto-runs).",
                        )
                        .clicked()
                        {
                            state.setup.open_benchmarks_after_apply = true;
                            let setup_provider = build_provider(state);
                            let setup_autostart = build_autostart(state);
                            actions.push(UiAction::Enqueue(WorkerCommand::ApplyConfig {
                                plan,
                                stop_run_id: None,
                                start_after_port: None,
                                for_setup: true,
                                setup_provider,
                                setup_autostart,
                            }));
                        }
                    }
                });
            }
        }
    });
}

fn render_step1(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    // Card 1: Installed Plugins
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("1. Approve Plugins")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Review and approve the plugins you want ModelRelay to trust. Unapproved plugins are never executed.",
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
            for (idx, p) in plugins.iter().enumerate() {
                if idx > 0 {
                    ui.add_space(6.0);
                }
                Frame::new()
                    .fill(pal.bg_canvas)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), 26.0),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                ui.set_min_height(26.0);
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
                                ui.add_space(8.0);
                                let left_w = ui.available_width().max(80.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(left_w, 26.0),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.set_min_height(26.0);
                                        ui.set_max_width(left_w);
                                        ui.label(
                                            RichText::new(p.display_title())
                                                .color(pal.text_primary)
                                                .strong()
                                                .size(13.0),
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
                                            let font = egui::FontId::proportional(11.5);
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
                        if let Some(ref desc) = p.description {
                            ui.add_space(3.0);
                            ui.label(RichText::new(desc).color(pal.text_secondary).size(11.5));
                        }
                        if !p.capabilities.is_empty() {
                            ui.add_space(5.0);
                            widgets::capability_chip_strip(ui, &p.capabilities, pal);
                        }
                    });
            }
        }
    });

    ui.add_space(12.0);

    // Card 2: Backend Connection & Local App Supervision
    let plugins = state.settings.discovered_plugins.clone();
    let pinned_backends: Vec<_> = plugins
        .iter()
        .filter(|p| {
            p.kind.as_deref() == Some("backend") && p.status == PluginPinStatus::PinnedAndVerified
        })
        .cloned()
        .collect();
    if state.setup.backend_plugin.is_empty()
        && let Some(first) = pinned_backends.first()
    {
        state.setup.backend_plugin = first.id.clone();
        actions.push(UiAction::Enqueue(WorkerCommand::LoadBackendSchema {
            plugin_id: first.id.clone(),
        }));
    }

    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("2. Backend Connection")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Choose your approved backend plugin and its loopback (or trusted LAN/VPN) endpoint.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(10.0);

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
        let endpoint_hint = state
            .settings
            .backend_schema
            .as_ref()
            .and_then(|s| s.default_endpoint)
            .map(|e| e.to_string())
            .unwrap_or_else(|| "127.0.0.1:1234".to_owned());
        if state.setup.endpoint_text.is_empty()
            && let Some(ep) = state
                .settings
                .backend_schema
                .as_ref()
                .and_then(|s| s.default_endpoint)
        {
            state.setup.endpoint_text = ep.to_string();
        }

        ui.columns(2, |cols| {
            widgets::field_label(&mut cols[0], "BACKEND PLUGIN", pal);
            egui::ComboBox::from_id_salt("setup_backend_plugin")
                .width((cols[0].available_width() - 8.0).max(160.0))
                .selected_text(selected_backend_label)
                .show_ui(&mut cols[0], |ui| {
                    for bp in &pinned_backends {
                        ui.selectable_value(
                            &mut selected_backend,
                            bp.id.clone(),
                            bp.display_label_with_id(),
                        );
                    }
                });

            widgets::field_label(&mut cols[1], "BACKEND ENDPOINT (IP:PORT)", pal);
            if cols[1]
                .add_sized(
                    [cols[1].available_width(), 28.0],
                    egui::TextEdit::singleline(&mut state.setup.endpoint_text)
                        .font(egui::TextStyle::Monospace)
                        .vertical_align(Align::Center)
                        .hint_text(&endpoint_hint),
                )
                .changed()
            {
                state.setup.validated_plan = None;
                state.setup.discovery_unreachable = false;
            }
        });
        if selected_backend != state.setup.backend_plugin {
            state.setup.backend_plugin = selected_backend.clone();
            state.setup.validated_plan = None;
            state.setup.discovery_unreachable = false;
            actions.push(UiAction::Enqueue(WorkerCommand::LoadBackendSchema {
                plugin_id: selected_backend,
            }));
        }

        ui.add_space(8.0);
        if ui
            .checkbox(
                &mut state.setup.allow_remote_backend,
                "Allow remote LAN/VPN backend (non-loopback IP)",
            )
            .changed()
        {
            state.setup.validated_plan = None;
            if state.setup.allow_remote_backend {
                state.setup.desktop_enabled = false;
                state.setup.desktop_image.clear();
                state.setup.desktop_sha256.clear();
            }
        }
        if state.setup.allow_remote_backend {
            ui.label(
                RichText::new(
                    "Note: remote backend traffic is unencrypted HTTP/WebSocket — use only on a trusted LAN or private VPN. Local app auto-launch is disabled.",
                )
                .color(pal.pending)
                .size(11.5),
            );
        }
    });

    // Card 3: Optional Local App Supervision (only when loopback)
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

    if !state.setup.allow_remote_backend && (supports_desktop || state.setup.desktop_enabled) {
        ui.add_space(12.0);
        widgets::card(ui, pal, |ui| {
            widgets::header_row(ui, |ui| {
                ui.label(
                    RichText::new("3. Local Backend Supervision (Optional)")
                        .color(pal.text_primary)
                        .strong()
                        .size(14.5),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
                            "Automatically locate the local backend app & CLI and populate launch/shutdown policy",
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
            });
            ui.label(
                RichText::new(
                    "Optionally let ModelRelay start your local backend app when needed and stop only processes it launched.",
                )
                .color(pal.text_muted)
                .size(12.0),
            );
            ui.add_space(6.0);
            if ui
                .checkbox(
                    &mut state.setup.desktop_enabled,
                    "Auto-start & gracefully stop local backend app",
                )
                .changed()
            {
                state.setup.validated_plan = None;
            }
            if let Some((ok, ref msg)) = state.setup.desktop_detect_msg {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(msg)
                        .color(if ok { pal.running } else { pal.error })
                        .size(12.0),
                );
            }
            if state.setup.desktop_enabled {
                ui.add_space(8.0);
                Frame::new()
                    .fill(pal.bg_canvas)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if render_desktop_verify_selector(ui, &mut state.setup.desktop_verify, pal)
                        {
                            state.setup.validated_plan = None;
                        }
                        ui.add_space(10.0);
                        widgets::field_label(ui, "APP EXECUTABLE", pal);
                        let (img_changed, browse_clicked) = input_with_button_row(
                            ui,
                            &mut state.setup.desktop_image,
                            "Select local backend executable",
                            true,
                            Icon::Folder,
                            "Browse…",
                            104.0,
                            pal,
                        );
                        if img_changed {
                            state.setup.validated_plan = None;
                        }
                        if browse_clicked
                            && let Some(p) = picker.pick_file(
                                "Select backend executable",
                                "Executable",
                                &["exe"],
                            )
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::HashExecutable {
                                path: p,
                                target: HashTarget::SetupDesktop,
                            }));
                        }
                        if state.setup.desktop_verify == DesktopVerifyMode::Sha256
                            && !state.setup.desktop_sha256.is_empty()
                        {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "SHA-256: {}…",
                                    &state.setup.desktop_sha256
                                        [..16.min(state.setup.desktop_sha256.len())]
                                ))
                                .monospace()
                                .color(pal.text_muted)
                                .size(11.0),
                            );
                        }
                    });
            }
        });
    }
}

fn render_step2(ui: &mut Ui, state: &mut AppState, pal: &Palette, actions: &mut Vec<UiAction>) {
    // Card 1: Model Discovery & Selection (compact Settings-style row)
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("1. Model Discovery & Selection")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Query installed local models from your backend or type the exact model key manually.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(10.0);

        let valid_ep = state.setup.endpoint_text.trim().parse::<SocketAddr>().ok();
        let can_discover = !state.setup.backend_plugin.is_empty()
            && valid_ep.is_some()
            && !state.setup.discovery_busy;
        let mut discover_clicked = false;

        if !state.setup.discovered_models.is_empty() {
            widgets::field_label(ui, "DISCOVERED LOCAL MODELS", pal);
            ui.horizontal(|ui| {
                let btn_w = 112.0;
                let gap = ui.spacing().item_spacing.x;
                let combo_w = (ui.available_width() - btn_w - gap).clamp(180.0, 440.0);
                let mut chosen = state.setup.model_key.clone();
                let selected_label = state
                    .setup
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
                    .unwrap_or_else(|| {
                        if chosen.is_empty() {
                            "(choose a discovered model)".to_owned()
                        } else {
                            chosen.clone()
                        }
                    });
                egui::ComboBox::from_id_salt("setup_discovered_models")
                    .width(combo_w)
                    .selected_text(selected_label)
                    .show_ui(ui, |ui| {
                        for m in &state.setup.discovered_models {
                            let label = if m.display_name == m.key {
                                m.key.clone()
                            } else {
                                format!("{} ({})", m.display_name, m.key)
                            };
                            ui.selectable_value(&mut chosen, m.key.clone(), label);
                        }
                    });
                if chosen != state.setup.model_key {
                    state.setup.model_key = chosen;
                    state.setup.validated_plan = None;
                    state.setup.step2_msg = None;
                }
                let btn_label = if state.setup.discovery_busy {
                    "Working…"
                } else {
                    "Discover"
                };
                if widgets::action_button_sized(
                    ui,
                    Icon::Search,
                    btn_label,
                    ButtonTone::Default,
                    can_discover,
                    Some(btn_w),
                    28.0,
                    pal,
                )
                .on_hover_text(
                    "Re-query installed local models from your backend without loading any",
                )
                .clicked()
                {
                    discover_clicked = true;
                }
            });
            if !state.setup.model_key.trim().is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Selected model key: {} · saved as model ID `baseline` (editable later in Settings).",
                        state.setup.model_key.trim()
                    ))
                    .color(pal.text_muted)
                    .size(11.5),
                );
            }
        } else {
            widgets::field_label(ui, "MODEL KEY", pal);
            ui.horizontal(|ui| {
                let btn_w = 148.0;
                let gap = ui.spacing().item_spacing.x;
                let input_w = (ui.available_width() - btn_w - gap).clamp(160.0, 440.0);
                if ui
                    .add_sized(
                        [input_w, 28.0],
                        egui::TextEdit::singleline(&mut state.setup.model_key)
                            .font(egui::TextStyle::Monospace)
                            .vertical_align(Align::Center)
                            .hint_text("Exact backend model key (or click Discover Models)"),
                    )
                    .changed()
                {
                    state.setup.validated_plan = None;
                    state.setup.step2_msg = None;
                }
                let btn_label = if state.setup.discovery_busy {
                    "Working…"
                } else {
                    "Discover Models"
                };
                if widgets::action_button_sized(
                    ui,
                    Icon::Search,
                    btn_label,
                    ButtonTone::Primary,
                    can_discover,
                    Some(btn_w),
                    28.0,
                    pal,
                )
                .on_hover_text(
                    "Queries installed local models from your backend without loading any",
                )
                .clicked()
                {
                    discover_clicked = true;
                }
            });
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Saved under model ID `baseline` for initial setup. You can add or rename model IDs later in Settings.",
                )
                .color(pal.text_muted)
                .size(11.5),
            );
        }

        if discover_clicked && let Some(ep) = valid_ep {
            actions.push(UiAction::Enqueue(WorkerCommand::DiscoverModels {
                plugin_id: state.setup.backend_plugin.clone(),
                endpoint: ep,
                allow_remote_backend: state.setup.allow_remote_backend,
                for_setup: true,
            }));
        }

        if state.setup.discovery_busy {
            if let Some((_, ref msg)) = state.setup.discovery_msg {
                ui.add_space(6.0);
                ui.label(RichText::new(msg).color(pal.accent).size(12.0));
            }
        } else if state.setup.discovery_unreachable {
            let ep_display = state.setup.endpoint_text.trim();
            let draft_desktop = state.setup.build_desktop_policy();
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
                            "Open your backend app and click Discover again — or type the exact model key manually above (profile validation works offline).",
                        )
                        .color(pal.text_secondary)
                        .size(12.0),
                    );
                    if let Some((false, ref detail)) = state.setup.discovery_msg
                        && !detail.to_ascii_lowercase().contains("catalog connection failed")
                    {
                        ui.add_space(3.0);
                        ui.label(RichText::new(detail).color(pal.error).size(11.5));
                    }
                    if let (Some(desktop), Some(ep)) = (draft_desktop, valid_ep)
                        && ep.ip().is_loopback()
                    {
                        ui.add_space(8.0);
                        if widgets::action_button(
                            ui,
                            Icon::Play,
                            "Launch Backend & Discover",
                            ButtonTone::Primary,
                            !state.setup.discovery_busy,
                            pal,
                        )
                        .on_hover_text(
                            "Verifies your Step 1 local backend executable, starts it without loading any model, and queries installed models. Leaves the backend open.",
                        )
                        .clicked()
                        {
                            actions.push(UiAction::Enqueue(
                                WorkerCommand::LaunchBackendAndDiscover {
                                    plugin_id: state.setup.backend_plugin.clone(),
                                    endpoint: ep,
                                    desktop,
                                    for_setup: true,
                                },
                            ));
                        }
                    }
                });
        } else if let Some((ok, ref msg)) = state.setup.discovery_msg {
            ui.add_space(6.0);
            ui.label(
                RichText::new(msg)
                    .color(if ok { pal.running } else { pal.error })
                    .size(12.0),
            );
        }
    });

    ui.add_space(12.0);

    // Card 2: Hardware-Tier Starter Profiles & Parameters
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("2. Starter Hardware Profiles")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(ref host) = state.host_info
                    && let Some(ref gpu) = host.gpu_name
                {
                    let vram_str = host
                        .gpu_vram_total_bytes
                        .map(|b| {
                            format!(" · {:.1} GiB VRAM", (b as f64) / (1024.0 * 1024.0 * 1024.0))
                        })
                        .unwrap_or_default();
                    widgets::status_pill(ui, &format!("{gpu}{vram_str}"), pal.accent, false, pal);
                }
            });
        });
        ui.label(
            RichText::new(
                "Starter presets provide safe, model-agnostic defaults (leaving GPU offload and model-specific parameters to your backend). You can auto-tune parameters afterward with the Benchmarks tab.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);

        let recommended_idx = state
            .setup
            .recommended_preset_index(state.host_info.as_ref());
        if state.setup.presets.is_empty() {
            ui.label(
                RichText::new("Loading starter presets from the selected backend plugin…")
                    .color(pal.text_muted)
                    .size(12.0),
            );
        } else {
            let presets = state.setup.presets.clone();
            for (i, pr) in presets.iter().enumerate() {
                let selected = state.setup.selected_preset == i;
                let is_rec = recommended_idx == Some(i);
                let stroke_col = if selected { pal.accent } else { pal.border };
                let fill_col = if selected {
                    pal.tint(pal.accent, if pal.dark { 18 } else { 12 })
                } else {
                    pal.bg_canvas
                };
                if i > 0 {
                    ui.add_space(6.0);
                }
                let resp = Frame::new()
                    .fill(fill_col)
                    .stroke(Stroke::new(1.0_f32, stroke_col))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if ui
                                .radio(selected, RichText::new(&pr.name).strong().size(13.0))
                                .clicked()
                            {
                                state.setup.apply_starter_preset(i);
                            }
                            if is_rec {
                                ui.add_space(4.0);
                                widgets::status_pill(
                                    ui,
                                    "Recommended for GPU",
                                    pal.running,
                                    false,
                                    pal,
                                );
                            }
                        });
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(&pr.description)
                                .color(pal.text_secondary)
                                .size(11.5),
                        );
                    })
                    .response
                    .interact(egui::Sense::click());
                if resp.clicked() {
                    state.setup.apply_starter_preset(i);
                }
            }
        }

        if !state.setup.profiles.is_empty() {
            ui.add_space(12.0);
            widgets::field_label(ui, "CUSTOMIZE SELECTED PROFILES", pal);
            let weights = [0.22, 0.28, 0.22, 0.28];
            let mut any_changed = false;
            widgets::table_frame(ui, pal, |ui, full_w| {
                widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                    let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                    for (idx, hdr) in ["Profile", "Context", "Max Parallel", "Switch Grace"]
                        .iter()
                        .enumerate()
                    {
                        widgets::table_cell_center(ui, cols[idx], |ui| {
                            ui.label(
                                RichText::new(*hdr)
                                    .color(pal.text_muted)
                                    .strong()
                                    .size(12.0),
                            );
                        });
                    }
                });
                for (row_idx, p) in state.setup.profiles.iter_mut().enumerate() {
                    let mut cap_changed = false;
                    widgets::table_row_frame(
                        ui,
                        full_w,
                        false,
                        row_idx % 2 == 1,
                        pal,
                        |ui, inner_w| {
                            let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                            widgets::table_cell_center(ui, cols[0], |ui| {
                                ui.label(
                                    RichText::new(&p.id)
                                        .monospace()
                                        .strong()
                                        .color(pal.text_primary)
                                        .size(12.5),
                                );
                            });
                            widgets::table_cell_center(ui, cols[1], |ui| {
                                cap_changed |= ui
                                    .add_sized(
                                        [cols[1], 26.0],
                                        egui::DragValue::new(&mut p.context)
                                            .range(1024..=1_048_576)
                                            .speed(1024.0)
                                            .suffix(" tokens"),
                                    )
                                    .changed();
                            });
                            widgets::table_cell_center(ui, cols[2], |ui| {
                                cap_changed |= ui
                                    .add_sized(
                                        [cols[2], 26.0],
                                        egui::DragValue::new(&mut p.max_parallel)
                                            .range(1..=4)
                                            .suffix(" slots"),
                                    )
                                    .changed();
                            });
                            widgets::table_cell_center(ui, cols[3], |ui| {
                                cap_changed |= ui
                                    .add_sized(
                                        [cols[3], 26.0],
                                        egui::DragValue::new(&mut p.switch_grace_ms)
                                            .range(0..=300_000)
                                            .speed(100.0)
                                            .suffix(" ms"),
                                    )
                                    .changed();
                            });
                        },
                    );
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
                        any_changed = true;
                    }
                }
            });
            if any_changed {
                state.setup.validated_plan = None;
                state.setup.step2_msg = None;
            }
        }

        if state.setup.validating_step2 {
            ui.add_space(8.0);
            ui.label(
                RichText::new("Validating profiles against backend plugin…")
                    .color(pal.accent)
                    .size(12.0),
            );
        } else if let Some((ok, ref msg)) = state.setup.step2_msg {
            ui.add_space(8.0);
            ui.label(
                RichText::new(msg)
                    .color(if ok { pal.running } else { pal.error })
                    .size(12.0),
            );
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

    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("1. LLM Provider Configuration")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Optionally write ModelRelay's routes into a supported client provider configuration.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut state.setup.selected_provider, None, "Skip for now");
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
    });

    ui.add_space(12.0);

    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("2. MCP Server Host (Choose One)")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Select one owner for `modelrelay mcp` to prevent duplicate tool registrations.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(8.0);
        let prev_owner = state.setup.mcp_owner.clone();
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
                    "{} (shared host — manual MCP setup required)",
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
        if state.setup.mcp_owner != prev_owner {
            state.setup.guided_mcp_confirmed = false;
            state.setup.step3_preview = None;
        }

        if let McpOwnerChoice::SharedPlatform(ref host_id) = state.setup.mcp_owner {
            let host_title = mcp_plugins
                .iter()
                .find(|p| p.id == *host_id)
                .map(|p| p.display_title())
                .unwrap_or(host_id.as_str());
            ui.add_space(10.0);
            Frame::new()
                .fill(pal.tint(pal.pending, 18))
                .stroke(Stroke::new(1.0_f32, pal.pending))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("Manual MCP setup required in {host_title}"))
                            .color(pal.pending)
                            .strong()
                            .size(13.0),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "ModelRelay does not edit {host_title}'s private configuration files. Complete the manual MCP registration steps in {host_title} on your end — otherwise {host_title} will fail to find the ModelRelay MCP server."
                        ))
                        .color(pal.text_secondary)
                        .size(12.0),
                    );
                    ui.add_space(8.0);
                    if widgets::action_button(
                        ui,
                        Icon::Eye,
                        &format!("View {host_title} setup steps"),
                        ButtonTone::Primary,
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
                    ui.add_space(8.0);
                    ui.checkbox(
                        &mut state.setup.guided_mcp_confirmed,
                        RichText::new(format!(
                            "I have completed the manual MCP setup steps in {host_title}."
                        ))
                        .color(pal.text_primary)
                        .size(12.0),
                    );
                });
        }

        if let Some((ok, ref msg)) = state.setup.step3_msg {
            ui.add_space(6.0);
            ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
        }
    });

    // Show guided manual host instructions in a centered responsive modal.
    if let Some(prev) = state.setup.step3_preview.clone()
        && let IntegrationDelivery::GuidedManual(mode) = prev.delivery
    {
        let should_close = widgets::modal_dialog(
            ctx,
            "setup_guided_manual_modal",
            ModalSize::Wide,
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
                ui.add_space(8.0);
                let body_h = layout.scroll_height(150.0, 260.0, 560.0);
                widgets::modal_scroll_body(ui, "setup_guided_manual_scroll", body_h, |ui| {
                    render_guided_manual_card(ctx, ui, &mode, pal);
                });
            },
        );
        if should_close {
            state.setup.step3_preview = None;
        }
    }
}

fn can_opt_in_autostart(state: &AppState) -> bool {
    !matches!(
        state.settings.autostart.preview.as_ref().map(|p| p.status),
        Some(
            AutostartStatusKind::Installed
                | AutostartStatusKind::ConflictExternal
                | AutostartStatusKind::UnsupportedPlatform
        )
    )
}

fn render_step4_app_updates(ui: &mut Ui, state: &mut AppState, pal: &Palette) {
    // Card 1: Automatic Update Checks (stored in config/pins.json)
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("1. Release Update Checks")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.add_space(6.0);
            widgets::status_pill(
                ui,
                if state.setup.update_policy.auto_check {
                    "Auto-check on"
                } else {
                    "Manual only"
                },
                if state.setup.update_policy.auto_check {
                    pal.accent
                } else {
                    pal.text_muted
                },
                false,
                pal,
            );
        });
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Checks are manual by default (zero unsolicited network traffic). Even if periodic checks are enabled, downloads and installs always verify Ed25519 signatures and require explicit confirmation.",
                )
                .color(pal.text_muted)
                .size(12.0),
            )
            .wrap(),
        );
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Channel")
                    .color(pal.text_secondary)
                    .size(12.0),
            );
            ui.add_space(6.0);
            for (ch, label) in [
                (UpdateChannel::Stable, "Stable"),
                (UpdateChannel::Prerelease, "Pre-release"),
            ] {
                let selected = state.setup.update_policy.channel == ch;
                if ui.selectable_label(selected, label).clicked() && !selected {
                    state.setup.update_policy.channel = ch;
                }
            }
            ui.add_space(14.0);
            ui.checkbox(
                &mut state.setup.update_policy.auto_check,
                "Check for updates automatically",
            );
            if state.setup.update_policy.auto_check {
                ui.add_space(8.0);
                ui.label(RichText::new("Every").color(pal.text_muted).size(12.0));
                ui.add(
                    egui::DragValue::new(&mut state.setup.update_policy.check_interval_hours)
                        .range(MIN_UPDATE_CHECK_INTERVAL_HOURS..=MAX_UPDATE_CHECK_INTERVAL_HOURS)
                        .suffix(" h"),
                );
            }
        });
    });

    ui.add_space(12.0);

    // Card 2: Login Companion (separate transactional HKCU\...\Run opt-in)
    widgets::card(ui, pal, |ui| {
        let preview_status = state.settings.autostart.preview.as_ref().map(|p| p.status);
        let (pill_label, pill_color) = match preview_status {
            Some(AutostartStatusKind::Installed) => ("Already enabled", pal.running),
            Some(AutostartStatusKind::ConflictExternal) => ("External entry", pal.pending),
            Some(AutostartStatusKind::UnsupportedPlatform) => ("Unsupported OS", pal.text_muted),
            _ if state.setup.autostart_enable => ("Will install", pal.accent),
            _ => ("Optional", pal.text_muted),
        };
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("2. Login Companion")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.add_space(6.0);
            widgets::status_pill(ui, pill_label, pill_color, false, pal);
        });
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Optionally launch the sleeping tray companion when you sign in (per-user, zero admin elevation, reversible in Settings → App & Updates, never auto-loads a model).",
                )
                .color(pal.text_muted)
                .size(12.0),
            )
            .wrap(),
        );
        ui.add_space(10.0);

        match preview_status {
            Some(AutostartStatusKind::Installed) => {
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Login Companion is already configured on this machine and will be preserved unchanged. You can update or uninstall it anytime in Settings → App & Updates.",
                        )
                        .color(pal.text_secondary)
                        .size(12.0),
                    )
                    .wrap(),
                );
            }
            Some(AutostartStatusKind::ConflictExternal) => {
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "An unmanaged startup entry already exists. Setup will not overwrite it — inspect or resolve it anytime in Settings → App & Updates.",
                        )
                        .color(pal.pending)
                        .size(12.0),
                    )
                    .wrap(),
                );
            }
            Some(AutostartStatusKind::UnsupportedPlatform) => {
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Login Companion is not yet supported on this operating system.",
                        )
                        .color(pal.text_muted)
                        .size(12.0),
                    )
                    .wrap(),
                );
            }
            _ => {
                ui.checkbox(
                    &mut state.setup.autostart_enable,
                    "Launch tray companion when I sign in",
                );
                if state.setup.autostart_enable {
                    ui.add_space(6.0);
                    ui.indent("setup_autostart_opts", |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(
                                &mut state.setup.autostart_start_relay,
                                "Start ModelRelay automatically on sign-in",
                            )
                            .on_hover_text(
                                "Starts the verified background relay listener on sign-in without loading any model.",
                            );
                            if state.setup.autostart_start_relay {
                                ui.add_space(10.0);
                                ui.label(
                                    RichText::new("Startup delay")
                                        .color(pal.text_muted)
                                        .size(12.0),
                                );
                                ui.add(
                                    egui::DragValue::new(&mut state.setup.autostart_delay_secs)
                                        .range(0..=MAX_LOGIN_DELAY_SECS)
                                        .suffix(" s"),
                                );
                            }
                        });
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(
                                    "Installed per-user after configuration saves cleanly. If your OS already has an unrelated entry, config still succeeds and you can review it in Settings → App & Updates.",
                                )
                                .color(pal.text_muted)
                                .size(11.5),
                            )
                            .wrap(),
                        );
                    });
                }
            }
        }
    });
}

fn render_step5_review(ui: &mut Ui, state: &mut AppState, pal: &Palette) {
    // Overwrite warning when a valid configuration already exists.
    if let Some(ref existing) = state.settings.loaded {
        Frame::new()
            .fill(pal.tint(pal.pending, 18))
            .stroke(Stroke::new(1.0_f32, pal.pending))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new("Existing configuration will be replaced")
                        .color(pal.pending)
                        .strong()
                        .size(13.5),
                );
                ui.add_space(3.0);
                ui.label(
                    RichText::new(format!(
                        "Applying this wizard will replace your current config/relay.json ({} profile(s), {} route(s)) and config/pins.json. A timestamped backup is created automatically so you can roll back in one click from Settings.",
                        existing.relay.profiles.len(),
                        existing.relay.routes.len()
                    ))
                    .color(pal.text_secondary)
                    .size(12.0),
                );
                ui.add_space(6.0);
                ui.checkbox(
                    &mut state.setup.overwrite_confirmed,
                    RichText::new("I understand this replaces my current relay configuration.")
                        .color(pal.text_primary)
                        .size(12.0),
                );
            });
        ui.add_space(12.0);
    }

    if state.setup.validated_plan.is_none() {
        widgets::card(ui, pal, |ui| {
            ui.label(
                RichText::new(
                    "Return to Step 2 and continue so profiles are validated before applying.",
                )
                .color(pal.error)
                .size(12.5),
            );
        });
        return;
    }

    let plugin_title = |id: &str| -> String {
        state
            .settings
            .discovered_plugins
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.display_label_with_id())
            .unwrap_or_else(|| id.to_owned())
    };

    let backend_title = plugin_title(&state.setup.backend_plugin);
    let approved_plugins: Vec<String> = state
        .settings
        .discovered_plugins
        .iter()
        .filter(|p| p.status == PluginPinStatus::PinnedAndVerified)
        .map(|p| p.display_title().to_owned())
        .collect();
    let approved_summary = if approved_plugins.is_empty() {
        "None".to_owned()
    } else {
        format!(
            "{} verified ({})",
            approved_plugins.len(),
            approved_plugins.join(", ")
        )
    };
    let desktop_summary = if state.setup.allow_remote_backend {
        "Disabled (remote backend)".to_owned()
    } else if state.setup.desktop_enabled && !state.setup.desktop_image.trim().is_empty() {
        let mode = match state.setup.desktop_verify {
            DesktopVerifyMode::Sha256 => "SHA-256 pin",
            DesktopVerifyMode::Authenticode => "Authenticode signature",
        };
        format!("{} ({mode})", state.setup.desktop_image.trim())
    } else {
        "External (manual backend start/stop)".to_owned()
    };

    // Card 1: Backend & Plugins (matches Step 1)
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Backend & Plugins")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Backend connection, local app supervision, and approved plugins from Step 1.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(10.0);

        egui::Grid::new("setup_review_backend_grid")
            .num_columns(2)
            .spacing([18.0, 6.0])
            .show(ui, |ui| {
                let rows = [
                    ("Backend plugin", backend_title),
                    (
                        "Backend endpoint",
                        format!(
                            "{} ({})",
                            state.setup.endpoint_text.trim(),
                            if state.setup.allow_remote_backend {
                                "remote LAN/VPN"
                            } else {
                                "loopback"
                            }
                        ),
                    ),
                    ("Local app supervision", desktop_summary),
                    ("Approved plugins", approved_summary),
                ];
                for (k, v) in rows {
                    ui.label(RichText::new(k).color(pal.text_muted).size(12.0));
                    ui.label(RichText::new(v).color(pal.text_primary).size(12.0));
                    ui.end_row();
                }
            });
    });

    ui.add_space(12.0);

    // Card 2: Models & Profiles (matches Step 2)
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Models & Profiles")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new(
                "Selected model key and validated hardware profiles & routes from Step 2. No models will be loaded automatically.",
            )
            .color(pal.text_muted)
            .size(12.0),
        );
        ui.add_space(10.0);

        egui::Grid::new("setup_review_model_grid")
            .num_columns(2)
            .spacing([18.0, 6.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Model key").color(pal.text_muted).size(12.0));
                ui.label(
                    RichText::new(state.setup.model_key.trim())
                        .monospace()
                        .strong()
                        .color(pal.text_primary)
                        .size(12.5),
                );
                ui.end_row();
            });
        ui.add_space(10.0);

        widgets::table_frame(ui, pal, |ui, full_w| {
            let weights = [0.20, 0.20, 0.16, 0.14, 0.15, 0.15];
            widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                for (idx, hdr) in [
                    "Route",
                    "Profile",
                    "Context",
                    "Max Parallel",
                    "Input Limit",
                    "Output Cap",
                ]
                .iter()
                .enumerate()
                {
                    widgets::table_cell_center(ui, cols[idx], |ui| {
                        ui.label(
                            RichText::new(*hdr)
                                .color(pal.text_muted)
                                .strong()
                                .size(12.0),
                        );
                    });
                }
            });
            for (row_idx, route) in state.setup.routes.iter().enumerate() {
                let prof = state.setup.profiles.iter().find(|p| p.id == route.profile);
                widgets::table_row_frame(
                    ui,
                    full_w,
                    false,
                    row_idx % 2 == 1,
                    pal,
                    |ui, inner_w| {
                        let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                        widgets::table_cell_center(ui, cols[0], |ui| {
                            ui.label(RichText::new(&route.id).monospace().strong().size(12.0));
                        });
                        widgets::table_cell_center(ui, cols[1], |ui| {
                            ui.label(RichText::new(&route.profile).monospace().size(12.0));
                        });
                        widgets::table_cell_center(ui, cols[2], |ui| {
                            ui.label(
                                RichText::new(
                                    prof.map(|p| p.context.to_string())
                                        .unwrap_or_else(|| "-".into()),
                                )
                                .monospace()
                                .size(12.0),
                            );
                        });
                        widgets::table_cell_center(ui, cols[3], |ui| {
                            ui.label(
                                RichText::new(
                                    prof.map(|p| p.max_parallel.to_string())
                                        .unwrap_or_else(|| "-".into()),
                                )
                                .monospace()
                                .size(12.0),
                            );
                        });
                        widgets::table_cell_center(ui, cols[4], |ui| {
                            ui.label(
                                RichText::new(
                                    route
                                        .input_limit
                                        .map(|v| v.to_string())
                                        .unwrap_or_else(|| "default".into()),
                                )
                                .monospace()
                                .color(pal.text_secondary)
                                .size(12.0),
                            );
                        });
                        widgets::table_cell_center(ui, cols[5], |ui| {
                            ui.label(
                                RichText::new(route.output_cap.to_string())
                                    .monospace()
                                    .size(12.0),
                            );
                        });
                    },
                );
            }
        });
    });

    ui.add_space(12.0);

    // Card 3: Integrations (matches Step 3)
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("Integrations")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new("Client provider configuration and MCP server ownership from Step 3.")
                .color(pal.text_muted)
                .size(12.0),
        );
        ui.add_space(10.0);

        let provider_summary = match (&state.setup.selected_provider, &state.setup.mcp_owner) {
            (Some(prov), McpOwnerChoice::StandaloneProvider(owner)) if prov == owner => {
                format!("{} (provider + MCP)", plugin_title(prov))
            }
            (Some(prov), _) => format!("{} (provider only)", plugin_title(prov)),
            (None, _) => "Skipped (configure anytime in Settings)".to_owned(),
        };
        let mcp_summary = match &state.setup.mcp_owner {
            McpOwnerChoice::Skip => "Skipped (configure anytime in Settings)".to_owned(),
            McpOwnerChoice::SharedPlatform(host) => {
                let status = if state.setup.guided_mcp_confirmed {
                    "manual setup confirmed"
                } else {
                    "manual setup pending confirmation"
                };
                format!("{} (guided shared host — {status})", plugin_title(host))
            }
            McpOwnerChoice::StandaloneProvider(owner) => {
                format!("{} (managed MCP)", plugin_title(owner))
            }
        };

        egui::Grid::new("setup_review_integrations_grid")
            .num_columns(2)
            .spacing([18.0, 6.0])
            .show(ui, |ui| {
                ui.label(
                    RichText::new("LLM provider")
                        .color(pal.text_muted)
                        .size(12.0),
                );
                ui.label(
                    RichText::new(provider_summary)
                        .color(pal.text_primary)
                        .size(12.0),
                );
                ui.end_row();

                ui.label(
                    RichText::new("MCP server host")
                        .color(pal.text_muted)
                        .size(12.0),
                );
                ui.label(
                    RichText::new(mcp_summary)
                        .color(pal.text_primary)
                        .size(12.0),
                );
                ui.end_row();
            });
    });

    ui.add_space(12.0);

    // Card 4: App & Updates (matches Step 4)
    widgets::card(ui, pal, |ui| {
        ui.label(
            RichText::new("App & Updates")
                .color(pal.text_primary)
                .strong()
                .size(14.5),
        );
        ui.label(
            RichText::new("Release update check policy and login startup preference from Step 4.")
                .color(pal.text_muted)
                .size(12.0),
        );
        ui.add_space(10.0);

        let ch_lbl = match state.setup.update_policy.channel {
            UpdateChannel::Stable => "Stable",
            UpdateChannel::Prerelease => "Pre-release",
        };
        let update_summary = if state.setup.update_policy.auto_check {
            format!(
                "{ch_lbl} · check every {} h (downloads require confirmation)",
                state.setup.update_policy.check_interval_hours
            )
        } else {
            format!("{ch_lbl} · manual check only (zero unsolicited network traffic)")
        };
        let autostart_summary = match state.settings.autostart.preview.as_ref().map(|p| p.status) {
            Some(AutostartStatusKind::Installed) => {
                "Already enabled (preserved unchanged)".to_owned()
            }
            Some(AutostartStatusKind::ConflictExternal) => {
                "External entry detected (left untouched)".to_owned()
            }
            Some(AutostartStatusKind::UnsupportedPlatform) => "Not supported on this OS".to_owned(),
            _ if state.setup.autostart_enable => {
                if state.setup.autostart_start_relay {
                    format!(
                        "Install on sign-in (tray + start relay on port {} after {} s)",
                        state.port,
                        state.setup.autostart_delay_secs.min(MAX_LOGIN_DELAY_SECS)
                    )
                } else {
                    "Install on sign-in (sleeping tray only)".to_owned()
                }
            }
            _ => "Skipped (configure anytime in Settings → App & Updates)".to_owned(),
        };

        egui::Grid::new("setup_review_app_updates_grid")
            .num_columns(2)
            .spacing([18.0, 6.0])
            .show(ui, |ui| {
                ui.label(
                    RichText::new("Release updates")
                        .color(pal.text_muted)
                        .size(12.0),
                );
                ui.label(
                    RichText::new(update_summary)
                        .color(pal.text_primary)
                        .size(12.0),
                );
                ui.end_row();

                ui.label(
                    RichText::new("Login companion")
                        .color(pal.text_muted)
                        .size(12.0),
                );
                ui.label(
                    RichText::new(autostart_summary)
                        .color(pal.text_primary)
                        .size(12.0),
                );
                ui.end_row();
            });
    });

    ui.add_space(12.0);

    // Card 5: Dedicated Raw Configuration & Checksum section
    if let Some(ref plan) = state.setup.validated_plan {
        widgets::card(ui, pal, |ui| {
            widgets::header_row(ui, |ui| {
                ui.label(
                    RichText::new("Raw Configuration & Checksum")
                        .color(pal.text_primary)
                        .strong()
                        .size(14.5),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let short_sha =
                        &plan.proposed_relay.sha256[..16.min(plan.proposed_relay.sha256.len())];
                    widgets::status_pill(
                        ui,
                        &format!("sha256:{short_sha}…"),
                        pal.text_secondary,
                        false,
                        pal,
                    );
                });
            });
            ui.label(
                RichText::new(format!(
                    "Validated config/relay.json digest: {}",
                    plan.proposed_relay.sha256
                ))
                .monospace()
                .color(pal.text_muted)
                .size(11.0),
            );
            ui.add_space(6.0);
            egui::CollapsingHeader::new(
                RichText::new("Inspect raw relay.json")
                    .color(pal.text_secondary)
                    .size(12.0),
            )
            .id_salt("setup_review_raw_relay_json")
            .default_open(state.setup.show_raw_review_json)
            .show(ui, |ui| {
                let mut text = plan.proposed_relay.text.clone();
                ui.add(
                    egui::TextEdit::multiline(&mut text)
                        .code_editor()
                        .desired_rows(10)
                        .desired_width(ui.available_width()),
                );
            });

            if let Some((ok, ref msg)) = state.setup.result_msg {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(msg)
                        .color(if ok { pal.running } else { pal.error })
                        .size(12.0),
                );
            }
        });
    }
}

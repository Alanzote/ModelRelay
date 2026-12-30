//! Consent-gated Release & Update UI surfaces: Settings card, Overview banners,
//! and viewport-responsive Update & Rollback confirmation modals (100% vendor-neutral).
use crate::{
    icons::Icon,
    state::{AppState, SettingsSectionTab, Tab, UiAction, WorkerCommand},
    theme::Palette,
    widgets::{self, ButtonTone, ModalSize, ModalTone},
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, ProgressBar, RichText, Stroke, Ui};
use modelrelay_core::{
    MAX_UPDATE_CHECK_INTERVAL_HOURS, MIN_UPDATE_CHECK_INTERVAL_HOURS, UpdateChannel,
};
use modelrelay_ops::update::UpdateAvailability;

/// Render the Updates policy & action card inside Settings -> App & Updates.
pub fn render_updates_card(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    widgets::card(ui, pal, |ui| {
        let status = state.updates.status.as_ref();
        let avail_ver = state.updates.available_update_version().map(str::to_owned);
        let (pill_owned, pill_color) = if status.and_then(|s| s.pending_lock.as_ref()).is_some() {
            ("Pending Lock".to_owned(), pal.error)
        } else if let Some(ref ver) = avail_ver {
            (format!("v{ver} available"), pal.accent)
        } else if state.updates.busy {
            ("Working…".to_owned(), pal.pending)
        } else {
            (
                format!("v{}", modelrelay_core::version::VERSION),
                pal.running,
            )
        };

        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Release Updates")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            ui.add_space(6.0);
            widgets::status_pill(ui, &pill_owned, pill_color, false, pal);
        });
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Checks are manual by default (zero unsolicited network traffic). Downloads and installs always verify Ed25519 signatures and SHA-256 digests and require explicit confirmation.",
                )
                .color(pal.text_muted)
                .size(12.0),
            )
            .wrap(),
        );

        ui.add_space(10.0);
        Frame::new()
            .fill(pal.bg_canvas)
            .stroke(Stroke::new(1.0_f32, pal.border))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let mut job = egui::text::LayoutJob::default();
                let font = egui::FontId::proportional(12.0);
                let fmt_muted = egui::TextFormat::simple(font.clone(), pal.text_muted);
                let fmt_primary = egui::TextFormat::simple(font.clone(), pal.text_primary);
                let fmt_secondary = egui::TextFormat::simple(font, pal.text_secondary);
                job.append("Installed: ", 0.0, fmt_muted.clone());
                job.append(
                    &format!("v{}", modelrelay_core::version::BUILD_VERSION),
                    0.0,
                    fmt_primary,
                );
                if let Some(st) = status {
                    let receipt_lbl = if st.managed_receipt {
                        format!("Receipt tx #{}", st.transaction)
                    } else {
                        "First-time adoption ready".to_owned()
                    };
                    job.append("  ·  ", 0.0, fmt_muted.clone());
                    job.append(&receipt_lbl, 0.0, fmt_secondary.clone());
                    job.append("  ·  ", 0.0, fmt_muted);
                    job.append(
                        &format!("{} trusted key(s)", st.trusted_keys_configured),
                        0.0,
                        fmt_secondary,
                    );
                }
                ui.add(egui::Label::new(job).wrap());
            });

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
                let selected = state.settings.update_policy.channel == ch;
                if ui.selectable_label(selected, label).clicked() && !selected {
                    state.settings.update_policy.channel = ch;
                    state.settings.dirty = true;
                }
            }
            ui.add_space(14.0);
            if ui
                .checkbox(
                    &mut state.settings.update_policy.auto_check,
                    "Check for updates automatically",
                )
                .changed()
            {
                state.settings.dirty = true;
            }
            if state.settings.update_policy.auto_check {
                ui.add_space(8.0);
                ui.label(RichText::new("Every").color(pal.text_muted).size(12.0));
                let resp = ui.add(
                    egui::DragValue::new(&mut state.settings.update_policy.check_interval_hours)
                        .range(MIN_UPDATE_CHECK_INTERVAL_HOURS..=MAX_UPDATE_CHECK_INTERVAL_HOURS)
                        .suffix(" h"),
                );
                if resp.changed() {
                    state.settings.dirty = true;
                }
            }
        });

        if let Some((ok, ref msg)) = state.updates.msg {
            ui.add_space(8.0);
            ui.add(
                egui::Label::new(
                    RichText::new(msg)
                        .color(if ok { pal.running } else { pal.error })
                        .size(12.0),
                )
                .wrap(),
            );
        }

        ui.add_space(12.0);
        ui.horizontal_wrapped(|ui| {
            let busy = state.updates.busy;
            if widgets::action_button(
                ui,
                Icon::Refresh,
                "Check Now",
                ButtonTone::Default,
                !busy,
                pal,
            )
            .clicked()
            {
                state.updates.busy = true;
                state.updates.msg = None;
                actions.push(UiAction::Enqueue(WorkerCommand::CheckForUpdates {
                    channel: Some(state.settings.update_policy.channel),
                }));
            }
            if avail_ver.is_some()
                && widgets::action_button(
                    ui,
                    Icon::Update,
                    "Review Update…",
                    ButtonTone::Primary,
                    !busy,
                    pal,
                )
                .clicked()
            {
                actions.push(UiAction::OpenUpdateModal);
            }
            if status.is_some_and(|s| s.rollback_available)
                && widgets::action_button(
                    ui,
                    Icon::Rollback,
                    "Rollback Last Update…",
                    ButtonTone::Default,
                    !busy,
                    pal,
                )
                .clicked()
            {
                state.updates.busy = true;
                state.updates.msg = None;
                actions.push(UiAction::Enqueue(WorkerCommand::PlanUpdateRollback));
            }
        });
    });
}

/// Subtle non-blocking Overview banners for available updates and read-only downstream drift.
pub fn render_overview_banners(
    ui: &mut Ui,
    state: &AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    if let Some(ver) = state.updates.available_update_version() {
        Frame::new()
            .fill(pal.tint(pal.accent, 16))
            .stroke(Stroke::new(1.0_f32, pal.accent))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Verified update available: v{ver}"))
                            .color(pal.text_primary)
                            .strong()
                            .size(12.5),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if widgets::action_button(
                            ui,
                            Icon::Update,
                            "Review Update…",
                            ButtonTone::Primary,
                            !state.updates.busy,
                            pal,
                        )
                        .clicked()
                        {
                            actions.push(UiAction::OpenUpdateModal);
                        }
                    });
                });
            });
        ui.add_space(10.0);
    }

    if !state.updates.advisories_dismissed && !state.updates.advisories.is_empty() {
        let mut parts = Vec::new();
        if !state.updates.advisories.outdated_providers.is_empty() {
            parts.push(format!(
                "{} provider integration(s) have config updates",
                state.updates.advisories.outdated_providers.len()
            ));
        }
        if !state.updates.advisories.outdated_projects.is_empty() {
            parts.push(format!(
                "{} managed project(s) have outdated role skills",
                state.updates.advisories.outdated_projects.len()
            ));
        }
        Frame::new()
            .fill(pal.tint(pal.pending, 14))
            .stroke(Stroke::new(1.0_f32, pal.pending))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Downstream updates available (never mutated automatically): {}.",
                            parts.join(" · ")
                        ))
                        .color(pal.text_primary)
                        .size(12.0),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !state.updates.advisories.outdated_projects.is_empty()
                            && widgets::action_button(
                                ui,
                                Icon::Projects,
                                "Projects",
                                ButtonTone::Default,
                                true,
                                pal,
                            )
                            .clicked()
                        {
                            actions.push(UiAction::OpenTab(Tab::Projects));
                        }
                        if !state.updates.advisories.outdated_providers.is_empty()
                            && widgets::action_button(
                                ui,
                                Icon::Plug,
                                "Integrations",
                                ButtonTone::Default,
                                true,
                                pal,
                            )
                            .clicked()
                        {
                            actions.push(UiAction::OpenSettingsSection(
                                SettingsSectionTab::Integrations,
                            ));
                        }
                    });
                });
            });
        ui.add_space(10.0);
    }
}

/// Render the viewport-responsive Update Review & Rollback confirmation modals.
pub fn render_update_modals(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    if state.updates.modal_open {
        let plan_opt = state.updates.plan.clone();
        let busy = state.updates.busy;
        let progress = state.updates.progress.clone();
        let err_msg = state
            .updates
            .msg
            .as_ref()
            .filter(|(ok, _)| !*ok)
            .map(|(_, m)| m.clone());

        let title = plan_opt
            .as_ref()
            .map(|p| {
                format!(
                    "Update ModelRelay: v{} → v{}",
                    p.check.current_version, p.check.available_version
                )
            })
            .unwrap_or_else(|| "Review Release Update".to_owned());

        let dismissed = widgets::modal_dialog(
            ctx,
            "mr_update_modal",
            ModalSize::Wide,
            ModalTone::Accent,
            pal,
            |ui, layout, close_requested| {
                widgets::modal_header(ui, &title, ModalTone::Accent, pal, close_requested, |_| {});
                ui.add_space(6.0);

                let scroll_h = layout.scroll_height(240.0, 160.0, 560.0);
                widgets::modal_scroll_body(ui, "mr_update_modal_scroll", scroll_h, |ui| {
                    if let Some(ref prog) = progress {
                        ui.label(
                            RichText::new(&prog.message)
                                .color(pal.text_primary)
                                .strong()
                                .size(12.5),
                        );
                        ui.add_space(6.0);
                        let frac = match (prog.downloaded_bytes, prog.total_bytes) {
                            (Some(d), Some(t)) if t > 0 => (d as f32 / t as f32).clamp(0.0, 1.0),
                            _ => 0.0,
                        };
                        ui.add(ProgressBar::new(frac).animate(true));
                        ui.add_space(8.0);
                    }
                    if let Some(ref err) = err_msg {
                        ui.label(RichText::new(err).color(pal.error).size(12.0));
                        ui.add_space(6.0);
                    }
                    let Some(ref plan) = plan_opt else {
                        ui.label(
                            RichText::new("Preparing signed update plan and safety checks…")
                                .color(pal.text_muted)
                                .size(12.5),
                        );
                        return;
                    };

                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "Channel: {} · Signed by {} · Archive: {} ({} KB)",
                                plan.check.channel.as_str(),
                                plan.check.signing_key_id,
                                plan.archive_name,
                                plan.archive_size / 1024
                            ))
                            .color(pal.text_secondary)
                            .size(11.5),
                        );
                        ui.hyperlink_to("View release notes online", &plan.check.release_url);
                    });

                    if !plan.blockers.is_empty() {
                        ui.add_space(8.0);
                        Frame::new()
                            .fill(pal.tint(pal.error, 14))
                            .stroke(Stroke::new(1.0_f32, pal.error))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new("Blocked — resolve before updating:")
                                        .color(pal.error)
                                        .strong()
                                        .size(12.0),
                                );
                                for b in &plan.blockers {
                                    ui.label(
                                        RichText::new(format!("• {b}")).color(pal.error).size(12.0),
                                    );
                                }
                            });
                    }

                    if !plan.warnings.is_empty() {
                        ui.add_space(8.0);
                        for w in &plan.warnings {
                            ui.label(
                                RichText::new(format!("Note: {w}"))
                                    .color(pal.pending)
                                    .size(12.0),
                            );
                        }
                    }

                    if !plan.plugin_diffs.is_empty() {
                        ui.add_space(10.0);
                        widgets::field_label(ui, "TRACKED PLUGINS", pal);
                        for p in &plan.plugin_diffs {
                            let cur = p.current_version.as_deref().unwrap_or("—");
                            let tag = if p.changed { "updated" } else { "unchanged" };
                            ui.label(
                                RichText::new(format!(
                                    "• {} ({}): v{cur} → v{} [{tag}]",
                                    p.id, p.kind, p.target_version
                                ))
                                .monospace()
                                .color(pal.text_secondary)
                                .size(11.5),
                            );
                        }
                    }

                    if !plan.pin_reconciliation.is_empty() {
                        ui.add_space(8.0);
                        widgets::field_label(ui, "ATOMIC PIN RECONCILIATION", pal);
                        for line in &plan.pin_reconciliation {
                            ui.label(
                                RichText::new(format!("• {line}"))
                                    .monospace()
                                    .color(pal.text_muted)
                                    .size(11.0),
                            );
                        }
                    }

                    if !plan.check.release_notes.trim().is_empty() {
                        ui.add_space(10.0);
                        widgets::field_label(ui, "RELEASE NOTES", pal);
                        Frame::new()
                            .fill(pal.bg_canvas)
                            .stroke(Stroke::new(1.0_f32, pal.border))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(
                                    RichText::new(&plan.check.release_notes)
                                        .color(pal.text_secondary)
                                        .size(12.0),
                                );
                            });
                    }
                });

                widgets::modal_footer(
                    ui,
                    |_| {},
                    |ui| {
                        let can_confirm = !busy
                            && plan_opt.as_ref().is_some_and(|p| {
                                p.can_apply && p.check.availability != UpdateAvailability::UpToDate
                            });
                        if widgets::action_button(
                            ui,
                            Icon::Update,
                            "Download & Apply Update",
                            ButtonTone::Primary,
                            can_confirm,
                            pal,
                        )
                        .clicked()
                        {
                            state.updates.busy = true;
                            state.updates.msg = None;
                            actions.push(UiAction::Enqueue(WorkerCommand::ApplyUpdate {
                                channel: Some(state.settings.update_policy.channel),
                            }));
                        }
                        if widgets::action_button(
                            ui,
                            Icon::Close,
                            "Close",
                            ButtonTone::Default,
                            !busy,
                            pal,
                        )
                        .clicked()
                        {
                            *close_requested = true;
                        }
                    },
                );
            },
        );

        if dismissed && !state.updates.busy {
            state.updates.modal_open = false;
            state.updates.progress = None;
        }
    }

    if state.updates.rollback_modal_open {
        let rb_opt = state.updates.rollback_plan.clone();
        let busy = state.updates.busy;

        let dismissed = widgets::modal_dialog(
            ctx,
            "mr_update_rollback_modal",
            ModalSize::Medium,
            ModalTone::Warning,
            pal,
            |ui, layout, close_requested| {
                widgets::modal_header(
                    ui,
                    "Confirm Update Rollback",
                    ModalTone::Warning,
                    pal,
                    close_requested,
                    |_| {},
                );
                ui.add_space(6.0);

                let body_h = layout.scroll_height(210.0, 120.0, 380.0);
                widgets::modal_scroll_body(ui, "mr_update_rollback_scroll", body_h, |ui| {
                    if let Some(ref rb) = rb_opt {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "Restore ModelRelay from v{} back to v{} (tx #{}, {} file(s))?",
                                    rb.current_version,
                                    rb.target_version,
                                    rb.transaction,
                                    rb.file_count
                                ))
                                .color(pal.text_primary)
                                .size(12.5),
                            )
                            .wrap(),
                        );
                        if !rb.blockers.is_empty() {
                            ui.add_space(8.0);
                            for b in &rb.blockers {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("• {b}")).color(pal.error).size(12.0),
                                    )
                                    .wrap(),
                                );
                            }
                        }
                    } else {
                        ui.label(
                            RichText::new("Inspecting rollback backup…")
                                .color(pal.text_muted)
                                .size(12.5),
                        );
                    }
                });

                widgets::modal_footer(
                    ui,
                    |_| {},
                    |ui| {
                        let can_rb = !busy && rb_opt.as_ref().is_some_and(|r| r.can_rollback);
                        if widgets::action_button(
                            ui,
                            Icon::Rollback,
                            "Confirm Rollback",
                            ButtonTone::Primary,
                            can_rb,
                            pal,
                        )
                        .clicked()
                        {
                            state.updates.busy = true;
                            state.updates.msg = None;
                            actions.push(UiAction::Enqueue(WorkerCommand::ApplyUpdateRollback));
                        }
                        if widgets::action_button(
                            ui,
                            Icon::Close,
                            "Cancel",
                            ButtonTone::Default,
                            !busy,
                            pal,
                        )
                        .clicked()
                        {
                            *close_requested = true;
                        }
                    },
                );
            },
        );

        if dismissed && !state.updates.busy {
            state.updates.rollback_modal_open = false;
        }
    }
}

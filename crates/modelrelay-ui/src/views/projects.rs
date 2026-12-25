//! Tab 2 — `Projects`: managed project skills, collapsible Add Project drawer,
//! active-batch safety locks, read-only plan preview, and 2-click confirmation.
use crate::{
    icons::Icon,
    state::{AppState, UiAction, WorkerCommand},
    theme::Palette,
    widgets::{self, ButtonTone},
};
use egui::{Align, Color32, CornerRadius, Frame, Id, Layout, Margin, Modal, RichText, Stroke, Ui};
use modelrelay_ops::{
    plugins::PluginPinStatus,
    skills::{
        AVAILABLE_VERSION, Action as SkillsAction, Options as SkillsOptions, SkillDriftState,
        SkillsPreview,
    },
};
use modelrelay_tray_platform::FilePicker;
use std::path::PathBuf;

pub fn render_projects(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    let drawer_open = state.projects.is_add_drawer_open();
    let binding_plugins: Vec<String> = state
        .settings
        .discovered_plugins
        .iter()
        .filter(|p| {
            p.status == PluginPinStatus::PinnedAndVerified
                && p.capabilities.iter().any(|c| c == "skill_binding")
        })
        .map(|p| p.id.clone())
        .collect();
    let layout_plugins: Vec<String> = state
        .settings
        .discovered_plugins
        .iter()
        .filter(|p| {
            p.status == PluginPinStatus::PinnedAndVerified
                && p.capabilities.iter().any(|c| c == "skills_layout")
        })
        .map(|p| p.id.clone())
        .collect();

    // Header row: fixed-height single-line title + actions, full-width subtitle below (never overlaps).
    widgets::header_row(ui, |ui| {
        ui.label(
            RichText::new("Projects")
                .color(pal.text_primary)
                .strong()
                .size(18.0),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if widgets::icon_button(
                ui,
                Icon::Refresh,
                "Refresh projects",
                !state.projects.loading,
                28.0,
                pal,
            )
            .clicked()
            {
                actions.push(UiAction::Enqueue(WorkerCommand::LoadProjects));
                actions.push(UiAction::Enqueue(WorkerCommand::RefreshProjectsBadge));
            }
            let add_lbl = if drawer_open {
                "Close Add"
            } else {
                "Add Project"
            };
            let add_icon = if drawer_open { Icon::Close } else { Icon::Plus };
            let add_tone = if drawer_open {
                ButtonTone::Default
            } else {
                ButtonTone::Primary
            };
            if widgets::action_button(ui, add_icon, add_lbl, add_tone, true, pal).clicked() {
                state.projects.add_drawer_open = Some(!drawer_open);
            }
        });
    });
    ui.label(
        RichText::new(
            "Manage ModelRelay skills across your local repositories. Updates pause automatically while an agent batch is running.",
        )
        .color(pal.text_muted)
        .size(12.0),
    );

    ui.add_space(12.0);

    // Collapsible Add Project drawer
    if drawer_open {
        if state.projects.add_binding.is_empty()
            && let Some(first) = binding_plugins.first()
        {
            state.projects.add_binding = first.clone();
        }
        if state.projects.add_provider.is_empty()
            && let Some(first) = layout_plugins.first()
        {
            state.projects.add_provider = first.clone();
        }

        widgets::card(ui, pal, |ui| {
            ui.label(
                RichText::new("Add a Project")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.0),
            );
            ui.label(
                RichText::new(
                    "Choose a local Git repository to preview or install ModelRelay skills.",
                )
                .color(pal.text_muted)
                .size(12.0),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Folder:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.projects.add_project_path)
                        .desired_width(340.0)
                        .hint_text("Select a local Git repository folder"),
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
                    && let Some(folder) = picker.pick_folder("Select project directory")
                {
                    state.projects.add_project_path = folder.display().to_string();
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Skill binding:");
                egui::ComboBox::from_id_salt("projects_add_binding")
                    .selected_text(if state.projects.add_binding.is_empty() {
                        "(auto)"
                    } else {
                        state.projects.add_binding.as_str()
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.projects.add_binding,
                            String::new(),
                            "(auto)",
                        );
                        for id in &binding_plugins {
                            ui.selectable_value(&mut state.projects.add_binding, id.clone(), id);
                        }
                    });
                ui.add_space(8.0);
                ui.label("Layout:");
                egui::ComboBox::from_id_salt("projects_add_provider")
                    .selected_text(if state.projects.add_provider.is_empty() {
                        "(auto)"
                    } else {
                        state.projects.add_provider.as_str()
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.projects.add_provider,
                            String::new(),
                            "(auto)",
                        );
                        for id in &layout_plugins {
                            ui.selectable_value(&mut state.projects.add_provider, id.clone(), id);
                        }
                    });
                ui.add_space(8.0);
                let path_ready = !state.projects.add_project_path.trim().is_empty();
                if widgets::action_button(
                    ui,
                    Icon::Eye,
                    "Plan",
                    ButtonTone::Default,
                    path_ready,
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::PrepareSkills {
                        action: SkillsAction::Plan,
                        options: build_skill_opts(
                            PathBuf::from(state.projects.add_project_path.trim()),
                            &state.projects.add_binding,
                            &state.projects.add_provider,
                        ),
                        for_confirm: false,
                    }));
                }
                if widgets::action_button(
                    ui,
                    Icon::Update,
                    "Install…",
                    ButtonTone::Primary,
                    path_ready,
                    pal,
                )
                .clicked()
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::PrepareSkills {
                        action: SkillsAction::Install,
                        options: build_skill_opts(
                            PathBuf::from(state.projects.add_project_path.trim()),
                            &state.projects.add_binding,
                            &state.projects.add_provider,
                        ),
                        for_confirm: true,
                    }));
                }
            });
        });
        ui.add_space(10.0);
    }

    if let Some((ok, ref msg)) = state.projects.status_msg {
        ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
        ui.add_space(8.0);
    }

    if state.projects.projects.is_empty() {
        widgets::card(ui, pal, |ui| {
            ui.label(
                RichText::new("No projects managed yet.")
                    .color(pal.text_primary)
                    .strong()
                    .size(13.5),
            );
            ui.label(
                RichText::new("Use Add Project above to install ModelRelay skills into a local Git repository.")
                    .color(pal.text_muted)
                    .size(12.5),
            );
        });
    } else {
        let cards = state.projects.projects.clone();
        for proj in cards {
            let writes_blocked = proj.batch_guard.blocks_writes();
            let drift_blocked = !matches!(
                proj.drift_state,
                SkillDriftState::UpToDate | SkillDriftState::Uninstalled
            );
            let replacement_binding = proj.binding.as_deref().and_then(|cur| {
                if !binding_plugins.is_empty() && !binding_plugins.iter().any(|id| id == cur) {
                    binding_plugins.first().cloned()
                } else {
                    None
                }
            });
            let effective_binding = replacement_binding.clone().or_else(|| proj.binding.clone());
            let outdated = proj.drift_state == SkillDriftState::UpToDate
                && (proj.installed_version.as_deref() != Some(AVAILABLE_VERSION)
                    || replacement_binding.is_some());

            widgets::card(ui, pal, |ui| {
                ui.horizontal(|ui| {
                    let name = proj
                        .project
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("Project");
                    ui.label(
                        RichText::new(name)
                            .color(pal.text_primary)
                            .strong()
                            .size(14.5),
                    );

                    let (skill_lbl, skill_col) = match proj.drift_state {
                        SkillDriftState::UpToDate if outdated => (
                            format!("Update available ({AVAILABLE_VERSION})"),
                            pal.accent,
                        ),
                        SkillDriftState::UpToDate => ("Up to date".to_owned(), pal.running),
                        SkillDriftState::Drift => ("Local edits detected".to_owned(), pal.error),
                        SkillDriftState::MissingFiles => ("Missing files".to_owned(), pal.error),
                        SkillDriftState::PendingLock => ("Incomplete write".to_owned(), pal.error),
                        SkillDriftState::ProjectMissing => ("Folder missing".to_owned(), pal.error),
                        SkillDriftState::CorruptReceipt => {
                            ("Receipt unreadable".to_owned(), pal.error)
                        }
                        SkillDriftState::Uninstalled => ("Not installed".to_owned(), pal.stopped),
                    };
                    widgets::status_pill(ui, &skill_lbl, skill_col, false, pal);

                    if let Some(ref next_b) = replacement_binding {
                        widgets::status_pill(
                            ui,
                            &format!("Binding -> {next_b}"),
                            pal.pending,
                            false,
                            pal,
                        );
                    }

                    let folder_usable = !matches!(
                        proj.drift_state,
                        SkillDriftState::ProjectMissing | SkillDriftState::CorruptReceipt
                    );
                    if folder_usable {
                        let (guard_lbl, guard_col) = match &proj.batch_guard {
                            modelrelay_ops::BatchGuard::None => ("Ready".to_owned(), pal.running),
                            modelrelay_ops::BatchGuard::Closed { batch, .. } => {
                                (format!("Last batch {batch} closed"), pal.text_muted)
                            }
                            modelrelay_ops::BatchGuard::Active { batch, .. } => {
                                (format!("Active batch {batch} — updates locked"), pal.error)
                            }
                            modelrelay_ops::BatchGuard::CorruptOrUnverified { .. } => (
                                "Batch state unreadable — updates locked".to_owned(),
                                pal.error,
                            ),
                        };
                        widgets::status_pill(ui, &guard_lbl, guard_col, false, pal);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("rev #{}", proj.transaction))
                                .monospace()
                                .color(pal.text_muted)
                                .size(11.5),
                        );
                    });
                });

                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "{}  ·  version {}  ·  binding: {}",
                        proj.project.display(),
                        proj.installed_version.as_deref().unwrap_or("none"),
                        proj.binding.as_deref().unwrap_or("none"),
                    ))
                    .monospace()
                    .color(pal.text_muted)
                    .size(12.0),
                );

                ui.add_space(8.0);
                let can_forget = proj.drift_state != SkillDriftState::PendingLock;
                let missing_or_corrupt = matches!(
                    proj.drift_state,
                    SkillDriftState::ProjectMissing | SkillDriftState::CorruptReceipt
                );
                ui.horizontal(|ui| {
                    if missing_or_corrupt {
                        if widgets::action_button(
                            ui,
                            Icon::Trash,
                            "Remove from list…",
                            ButtonTone::Danger,
                            can_forget,
                            pal,
                        )
                        .on_hover_text(
                            "Remove this missing or unreadable entry from ModelRelay's list",
                        )
                        .clicked()
                        {
                            state.projects.pending_confirm = None;
                            state.projects.selected_preview = None;
                            state.projects.pending_forget = Some(proj.clone());
                        }
                    } else {
                        let plan_update_opts = SkillsOptions {
                            project: proj.project.clone(),
                            binding: effective_binding,
                            provider: proj.provider.clone(),
                            plugins_dir: None,
                            installation_dir: None,
                        };
                        let existing_opts = SkillsOptions {
                            project: proj.project.clone(),
                            binding: proj.binding.clone(),
                            provider: proj.provider.clone(),
                            plugins_dir: None,
                            installation_dir: None,
                        };
                        if widgets::action_button(
                            ui,
                            Icon::Eye,
                            "Plan",
                            ButtonTone::Default,
                            true,
                            pal,
                        )
                        .clicked()
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::PrepareSkills {
                                action: SkillsAction::Plan,
                                options: plan_update_opts.clone(),
                                for_confirm: false,
                            }));
                        }
                        if widgets::action_button(
                            ui,
                            Icon::Update,
                            "Update…",
                            if !writes_blocked && !drift_blocked && outdated {
                                ButtonTone::Primary
                            } else {
                                ButtonTone::Default
                            },
                            !writes_blocked && !drift_blocked && outdated,
                            pal,
                        )
                        .clicked()
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::PrepareSkills {
                                action: SkillsAction::Update,
                                options: plan_update_opts,
                                for_confirm: true,
                            }));
                        }
                        if widgets::action_button(
                            ui,
                            Icon::Rollback,
                            "Rollback…",
                            ButtonTone::Default,
                            !writes_blocked && !drift_blocked && proj.reversible,
                            pal,
                        )
                        .clicked()
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::PrepareSkills {
                                action: SkillsAction::Rollback,
                                options: existing_opts.clone(),
                                for_confirm: true,
                            }));
                        }
                        if widgets::action_button(
                            ui,
                            Icon::Trash,
                            "Uninstall…",
                            ButtonTone::Danger,
                            !writes_blocked && !drift_blocked && proj.installed_version.is_some(),
                            pal,
                        )
                        .clicked()
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::PrepareSkills {
                                action: SkillsAction::Uninstall,
                                options: existing_opts,
                                for_confirm: true,
                            }));
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if widgets::action_button(
                                ui,
                                Icon::Close,
                                "Remove from list…",
                                ButtonTone::Default,
                                can_forget,
                                pal,
                            )
                            .on_hover_text(
                                "Stop tracking this project in ModelRelay without deleting files inside the repository",
                            )
                            .clicked()
                            {
                                state.projects.pending_confirm = None;
                                state.projects.selected_preview = None;
                                state.projects.pending_forget = Some(proj.clone());
                            }
                        });
                    }
                });
            });
            ui.add_space(8.0);
        }
    }

    // Centered modal popup for confirmation, read-only Plan Preview, or Remove from list.
    render_forget_modal(ui.ctx(), state, pal, actions);
    render_skills_modal(ui.ctx(), state, pal, actions);
}

fn render_forget_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let Some(proj) = state.projects.pending_forget.clone() else {
        return;
    };
    let modal_frame = Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.5, pal.error))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(18));
    let backdrop = if pal.dark {
        Color32::from_black_alpha(185)
    } else {
        Color32::from_black_alpha(110)
    };
    let mut close_modal = false;
    let resp = Modal::new(Id::new("projects_forget_modal"))
        .frame(modal_frame)
        .backdrop_color(backdrop)
        .show(ctx, |ui| {
            ui.set_min_width(480.0);
            ui.set_max_width(580.0);

            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Remove Project from List")
                        .color(pal.error)
                        .strong()
                        .size(15.5),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(ui, Icon::Close, "Close", true, 26.0, pal).clicked() {
                        close_modal = true;
                    }
                });
            });
            ui.add_space(8.0);
            ui.label(
                RichText::new(proj.project.display().to_string())
                    .color(pal.text_primary)
                    .strong()
                    .monospace()
                    .size(12.5),
            );
            ui.add_space(8.0);
            let explanation = if proj.drift_state == SkillDriftState::ProjectMissing {
                "This project folder no longer exists on disk. Removing it clears the stale entry from ModelRelay."
            } else {
                "This removes the project from ModelRelay's list. Any skill files already inside the repository are left untouched, and you can re-add the project anytime using Add Project."
            };
            ui.label(
                RichText::new(explanation)
                    .color(pal.text_secondary)
                    .size(12.5),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::action_button(
                        ui,
                        Icon::Trash,
                        "Confirm Remove",
                        ButtonTone::Danger,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::ForgetProject {
                            state_dir: proj.state_dir.clone(),
                            project: proj.project.clone(),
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
                        close_modal = true;
                    }
                });
            });
        });
    if close_modal || resp.should_close() {
        state.projects.pending_forget = None;
    }
}

fn render_skills_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    let confirm = state.projects.pending_confirm.clone();
    let preview_only = if confirm.is_none() {
        state.projects.selected_preview.clone()
    } else {
        None
    };

    let (title, accent_col, preview, confirm_meta) = if let Some(c) = confirm {
        let (title, col) = match c.action {
            SkillsAction::Uninstall => ("Confirm Uninstall", pal.error),
            SkillsAction::Update => ("Confirm Update", pal.pending),
            SkillsAction::Install => ("Confirm Install", pal.pending),
            SkillsAction::Rollback => ("Confirm Rollback", pal.pending),
            _ => ("Confirm Skills Change", pal.pending),
        };
        (title, col, c.preview, Some((c.action, c.options)))
    } else if let Some(p) = preview_only {
        ("Plan Preview", pal.accent, p, None)
    } else {
        return;
    };

    let modal_frame = Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.5, accent_col))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(18));
    let backdrop = if pal.dark {
        Color32::from_black_alpha(185)
    } else {
        Color32::from_black_alpha(110)
    };

    let mut close_modal = false;
    let resp = Modal::new(Id::new("projects_skills_modal"))
        .frame(modal_frame)
        .backdrop_color(backdrop)
        .show(ctx, |ui| {
            ui.set_min_width(520.0);
            ui.set_max_width(640.0);

            // Modal header
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).color(accent_col).strong().size(15.5));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if widgets::icon_button(ui, Icon::Close, "Close", true, 26.0, pal).clicked() {
                        close_modal = true;
                    }
                });
            });
            ui.add_space(6.0);

            // Project & target summary
            let binding_summary = format_binding_summary(
                confirm_meta.as_ref().map(|(a, _)| *a),
                &preview,
            );
            let version_summary = format_version_summary(
                confirm_meta.as_ref().map(|(a, _)| *a),
                &preview,
            );
            ui.label(
                RichText::new(preview.project.display().to_string())
                    .color(pal.text_primary)
                    .strong()
                    .monospace()
                    .size(12.5),
            );
            ui.add_space(2.0);
            ui.label(
                RichText::new(format!(
                    "Folder: {}  ·  Binding: {}  ·  Version: {}",
                    preview.skills_dir_rel, binding_summary, version_summary
                ))
                .monospace()
                .color(pal.text_secondary)
                .size(12.0),
            );

            ui.add_space(12.0);

            // Planned file changes table right inside the modal (full-width proportional columns)
            widgets::table_frame(ui, pal, |ui, full_w| {
                widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                    let cols =
                        widgets::table_column_widths(inner_w, 12.0, &[0.32, 0.22, 0.22, 0.24]);
                    for (idx, hdr) in ["Role", "Current Status", "Planned Action", "Digest"]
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
                });
                for (row_idx, row) in preview.targets.iter().enumerate() {
                    widgets::table_row_frame(
                        ui,
                        full_w,
                        false,
                        row_idx % 2 == 1,
                        pal,
                        |ui, inner_w| {
                            let cols = widgets::table_column_widths(
                                inner_w,
                                12.0,
                                &[0.32, 0.22, 0.22, 0.24],
                            );
                            widgets::table_cell(ui, cols[0], |ui| {
                                ui.label(
                                    RichText::new(row.role)
                                        .color(pal.text_primary)
                                        .strong()
                                        .size(12.5),
                                );
                            });
                            widgets::table_cell(ui, cols[1], |ui| {
                                ui.label(
                                    RichText::new(row.status)
                                        .color(pal.text_secondary)
                                        .size(12.5),
                                );
                            });
                            let change_col = match row.change {
                                "remove" => pal.error,
                                "install" | "update" | "restore" => pal.accent,
                                _ => pal.text_muted,
                            };
                            widgets::table_cell(ui, cols[2], |ui| {
                                ui.label(
                                    RichText::new(row.change)
                                        .color(change_col)
                                        .strong()
                                        .size(12.5),
                                );
                            });
                            widgets::table_cell(ui, cols[3], |ui| {
                                ui.label(
                                    RichText::new(
                                        row.proposed_sha256
                                            .as_deref()
                                            .map(|h| format!("{}…", &h[..12.min(h.len())]))
                                            .unwrap_or_else(|| "-".into()),
                                    )
                                    .monospace()
                                    .color(pal.text_muted)
                                    .size(12.0),
                                );
                            });
                        },
                    );
                }
            });

            let blocked = preview.batch_guard.blocks_writes();
            if blocked {
                ui.add_space(10.0);
                ui.label(
                    RichText::new(
                        "Changes are locked while an agent batch is active in this project. Finish or close that batch first.",
                    )
                    .color(pal.error)
                    .size(12.5),
                );
            } else if preview.is_noop && confirm_meta.is_some() {
                ui.add_space(10.0);
                ui.label(
                    RichText::new("No changes are needed for this project.")
                        .color(pal.text_muted)
                        .size(12.5),
                );
            }

            ui.add_space(14.0);

            // Footer buttons
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if let Some((action, options)) = confirm_meta {
                        let (confirm_lbl, confirm_icon, confirm_tone) = match action {
                            SkillsAction::Uninstall => {
                                ("Confirm Uninstall", Icon::Trash, ButtonTone::Danger)
                            }
                            SkillsAction::Update => {
                                ("Confirm Update", Icon::Update, ButtonTone::Primary)
                            }
                            SkillsAction::Install => {
                                ("Confirm Install", Icon::Check, ButtonTone::Primary)
                            }
                            SkillsAction::Rollback => {
                                ("Confirm Rollback", Icon::Rollback, ButtonTone::Primary)
                            }
                            _ => ("Confirm", Icon::Check, ButtonTone::Primary),
                        };
                        if widgets::action_button(
                            ui,
                            confirm_icon,
                            confirm_lbl,
                            confirm_tone,
                            !blocked && !preview.is_noop,
                            pal,
                        )
                        .clicked()
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::CommitSkills {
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
                            close_modal = true;
                        }
                    } else if widgets::action_button(
                        ui,
                        Icon::Close,
                        "Close",
                        ButtonTone::Default,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        close_modal = true;
                    }
                });
            });
        });

    if close_modal || resp.should_close() {
        state.projects.pending_confirm = None;
        state.projects.selected_preview = None;
    }
}

fn format_binding_summary(action: Option<SkillsAction>, preview: &SkillsPreview) -> String {
    match action {
        Some(SkillsAction::Uninstall) => preview
            .installed_binding
            .as_deref()
            .map(|b| format!("{b} (removing)"))
            .unwrap_or_else(|| "removing".into()),
        _ => match (
            preview.installed_binding.as_deref(),
            preview.available_binding.as_deref(),
        ) {
            (Some(old), Some(new)) if old != new => format!("{old} -> {new}"),
            (_, Some(new)) => new.to_owned(),
            (Some(old), None) => old.to_owned(),
            (None, None) => "none".into(),
        },
    }
}

fn format_version_summary(action: Option<SkillsAction>, preview: &SkillsPreview) -> String {
    match action {
        Some(SkillsAction::Uninstall) => preview
            .installed_version
            .as_deref()
            .map(|v| format!("removing {v}"))
            .unwrap_or_else(|| "removing".into()),
        _ => match preview.installed_version.as_deref() {
            Some(old) if old != preview.available_version => {
                format!("{old} -> {}", preview.available_version)
            }
            Some(same) => same.to_owned(),
            None => preview.available_version.to_owned(),
        },
    }
}

fn build_skill_opts(project: PathBuf, binding: &str, provider: &str) -> SkillsOptions {
    SkillsOptions {
        project,
        binding: (!binding.trim().is_empty()).then(|| binding.trim().to_owned()),
        provider: (!provider.trim().is_empty()).then(|| provider.trim().to_owned()),
        plugins_dir: None,
        installation_dir: None,
    }
}

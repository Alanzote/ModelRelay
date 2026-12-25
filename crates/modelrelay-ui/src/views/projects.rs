//! Tab 2 — `Projects`: managed project skills, collapsible Add Project drawer,
//! active-batch safety locks, read-only plan preview, and 2-click confirmation.
use crate::{
    icons::Icon,
    state::{AppState, UiAction, WorkerCommand},
    theme::Palette,
    widgets::{self, ButtonTone},
};
use egui::{Align, CornerRadius, Frame, Grid, Layout, Margin, RichText, Stroke, Ui};
use modelrelay_ops::{
    plugins::PluginPinStatus,
    skills::{
        AVAILABLE_VERSION, Action as SkillsAction, Options as SkillsOptions, SkillDriftState,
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

    // Header row: single-line title + actions, full-width subtitle below (never overlaps).
    ui.horizontal(|ui| {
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

    // 2-click inline confirmation bar when a mutation preview is staged
    if let Some(confirm) = state.projects.pending_confirm.clone() {
        Frame::new()
            .fill(pal.tint(pal.pending, 16))
            .stroke(Stroke::new(1.5, pal.pending))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!(
                        "Confirm {:?} for {}",
                        confirm.action,
                        confirm.preview.project.display()
                    ))
                    .color(pal.pending)
                    .strong()
                    .size(14.0),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "Folder: {}  ·  Binding: {}  ·  Version: {}",
                        confirm.preview.skills_dir_rel,
                        confirm
                            .preview
                            .available_binding
                            .as_deref()
                            .unwrap_or("none"),
                        confirm.preview.available_version
                    ))
                    .monospace()
                    .color(pal.text_secondary)
                    .size(12.0),
                );
                let blocked = confirm.preview.batch_guard.blocks_writes();
                if blocked {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(
                            "Changes are locked while an agent batch is active in this project. Finish or close that batch first.",
                        )
                        .color(pal.error)
                        .size(12.5),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if widgets::action_button(
                        ui,
                        Icon::Check,
                        "Confirm",
                        ButtonTone::Primary,
                        !blocked && !confirm.preview.is_noop,
                        pal,
                    )
                    .clicked()
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::CommitSkills {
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
                        state.projects.pending_confirm = None;
                    }
                });
            });
        ui.add_space(10.0);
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
            let outdated = proj.drift_state == SkillDriftState::UpToDate
                && proj.installed_version.as_deref() != Some(AVAILABLE_VERSION);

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
                ui.horizontal(|ui| {
                    let base_opts = SkillsOptions {
                        project: proj.project.clone(),
                        binding: proj.binding.clone(),
                        provider: proj.provider.clone(),
                        plugins_dir: None,
                        installation_dir: None,
                    };
                    if widgets::action_button(ui, Icon::Eye, "Plan", ButtonTone::Default, true, pal)
                        .clicked()
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::PrepareSkills {
                            action: SkillsAction::Plan,
                            options: base_opts.clone(),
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
                            options: base_opts.clone(),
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
                            options: base_opts.clone(),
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
                            options: base_opts,
                            for_confirm: true,
                        }));
                    }
                });
            });
            ui.add_space(8.0);
        }
    }

    // Read-only plan preview table
    if let Some(ref preview) = state.projects.selected_preview {
        ui.add_space(4.0);
        widgets::card(ui, pal, |ui| {
            ui.label(
                RichText::new(format!(
                    "Plan Preview — {} ({})",
                    preview.project.display(),
                    preview.skills_dir_rel
                ))
                .color(pal.text_primary)
                .strong()
                .size(13.5),
            );
            ui.add_space(6.0);
            Grid::new("skills_preview_grid")
                .num_columns(4)
                .striped(true)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    for hdr in ["Role", "Current Status", "Planned Action", "Digest"] {
                        ui.label(RichText::new(hdr).color(pal.text_muted).strong().size(12.0));
                    }
                    ui.end_row();
                    for row in &preview.targets {
                        ui.label(RichText::new(row.role).strong().size(12.5));
                        ui.label(RichText::new(row.status).size(12.5));
                        ui.label(RichText::new(row.change).size(12.5));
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
                        ui.end_row();
                    }
                });
        });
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

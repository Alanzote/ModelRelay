//! Tab 2 — `Projects`: zero-DB managed skill receipts discovery (`skill-state/`),
//! fail-closed `agent-v3` active-batch guard badges, read-only plan preview, and
//! 2-click inline transactional confirmation.
use crate::{
    state::{AppState, UiAction, WorkerCommand},
    theme::Palette,
};
use egui::{CornerRadius, Frame, Grid, Margin, RichText, Stroke, Ui};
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
    ui.horizontal(|ui| {
        ui.heading("Projects");
        ui.add_space(10.0);
        if ui
            .add_enabled(!state.projects.loading, egui::Button::new("Refresh All"))
            .clicked()
        {
            actions.push(UiAction::Enqueue(WorkerCommand::LoadProjects));
            actions.push(UiAction::Enqueue(WorkerCommand::RefreshProjectsBadge));
        }
    });
    ui.label(
        RichText::new(
            "Discovered directly from external skill-state/ receipts (zero private database). Writes fail closed while an agent-v3 batch is active or unreadable.",
        )
        .color(pal.text_muted)
        .size(11.5),
    );
    ui.add_space(8.0);

    // + Add Project section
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

    Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("Add Project").strong());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Project folder:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.projects.add_project_path)
                        .desired_width(300.0)
                        .hint_text("Select a local Git repository folder"),
                );
                if ui.button("Browse…").clicked()
                    && let Some(folder) = picker.pick_folder("Select project directory")
                {
                    state.projects.add_project_path = folder.display().to_string();
                }
            });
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
                ui.label("Layout provider:");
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
                let path_ready = !state.projects.add_project_path.trim().is_empty();
                if ui
                    .add_enabled(path_ready, egui::Button::new("Plan"))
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
                if ui
                    .add_enabled(path_ready, egui::Button::new("Install…"))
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

    if let Some((ok, ref msg)) = state.projects.status_msg {
        ui.add_space(6.0);
        ui.label(RichText::new(msg).color(if ok { pal.running } else { pal.error }));
    }

    // 2-click inline confirmation bar when a mutation preview is staged.
    if let Some(confirm) = state.projects.pending_confirm.clone() {
        ui.add_space(8.0);
        Frame::new()
            .stroke(Stroke::new(1.5, pal.pending))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!(
                        "Confirm {:?} on {}",
                        confirm.action,
                        confirm.preview.project.display()
                    ))
                    .color(pal.pending)
                    .strong(),
                );
                ui.label(format!(
                    "Target directory: {} | binding: {} | version: {}",
                    confirm.preview.skills_dir_rel,
                    confirm
                        .preview
                        .available_binding
                        .as_deref()
                        .unwrap_or("none"),
                    confirm.preview.available_version
                ));
                let blocked = confirm.preview.batch_guard.blocks_writes();
                if blocked {
                    ui.label(
                        RichText::new(
                            "Blocked by active-batch guard: close or resolve the open batch before mutating project skills.",
                        )
                        .color(pal.error),
                    );
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(
                            !blocked && !confirm.preview.is_noop,
                            egui::Button::new("Confirm"),
                        )
                        .clicked()
                    {
                        actions.push(UiAction::Enqueue(WorkerCommand::CommitSkills {
                            action: confirm.action,
                            options: confirm.options.clone(),
                        }));
                    }
                    if ui.button("Cancel").clicked() {
                        state.projects.pending_confirm = None;
                    }
                });
            });
    }

    ui.add_space(10.0);

    if state.projects.projects.is_empty() {
        ui.label(
            RichText::new("No managed projects recorded under skill-state/ yet.")
                .color(pal.text_muted),
        );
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

            Frame::new()
                .fill(pal.bg_card)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let name = proj
                            .project
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("Project");
                        ui.label(RichText::new(name).strong().size(14.0));
                        ui.label(
                            RichText::new(proj.project.display().to_string())
                                .color(pal.text_muted)
                                .size(11.5),
                        );
                    });
                    ui.horizontal(|ui| {
                        let (skill_lbl, skill_col) = match proj.drift_state {
                            SkillDriftState::UpToDate if outdated => ("Update available", pal.busy),
                            SkillDriftState::UpToDate => ("Up to date", pal.running),
                            SkillDriftState::Drift => ("Local drift detected", pal.error),
                            SkillDriftState::MissingFiles => ("Missing files", pal.error),
                            SkillDriftState::PendingLock => ("Pending crash lock", pal.error),
                            SkillDriftState::ProjectMissing => ("Project missing", pal.error),
                            SkillDriftState::CorruptReceipt => ("Corrupt receipt", pal.error),
                            SkillDriftState::Uninstalled => ("Uninstalled", pal.stopped),
                        };
                        ui.label(
                            RichText::new(format!("[{skill_lbl}]"))
                                .color(skill_col)
                                .strong(),
                        );
                        let (guard_lbl, guard_col) = match &proj.batch_guard {
                            modelrelay_ops::BatchGuard::None => {
                                ("No active batch".to_owned(), pal.running)
                            }
                            modelrelay_ops::BatchGuard::Closed { batch, state } => {
                                (format!("Last batch {batch} ({state})"), pal.text_muted)
                            }
                            modelrelay_ops::BatchGuard::Active { batch, state } => (
                                format!("Active batch {batch} ({state}) — writes blocked"),
                                pal.error,
                            ),
                            modelrelay_ops::BatchGuard::CorruptOrUnverified { reason } => (
                                format!("Agent store unreadable ({reason}) — writes blocked"),
                                pal.error,
                            ),
                        };
                        ui.label(RichText::new(format!("[{guard_lbl}]")).color(guard_col));
                    });
                    ui.label(
                        RichText::new(format!(
                            "Installed: {} | Binding: {} | Provider: {} | Dir: {} | Tx #{}",
                            proj.installed_version.as_deref().unwrap_or("none"),
                            proj.binding.as_deref().unwrap_or("none"),
                            proj.provider.as_deref().unwrap_or("default"),
                            proj.skills_dir.as_deref().unwrap_or("(default)"),
                            proj.transaction
                        ))
                        .color(pal.text_muted)
                        .size(11.5),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let base_opts = SkillsOptions {
                            project: proj.project.clone(),
                            binding: proj.binding.clone(),
                            provider: proj.provider.clone(),
                            plugins_dir: None,
                            installation_dir: None,
                        };
                        if ui.small_button("Inspect Plan").clicked() {
                            actions.push(UiAction::Enqueue(WorkerCommand::PrepareSkills {
                                action: SkillsAction::Plan,
                                options: base_opts.clone(),
                                for_confirm: false,
                            }));
                        }
                        if ui
                            .add_enabled(
                                !writes_blocked && !drift_blocked && outdated,
                                egui::Button::new("Update…").small(),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::PrepareSkills {
                                action: SkillsAction::Update,
                                options: base_opts.clone(),
                                for_confirm: true,
                            }));
                        }
                        if ui
                            .add_enabled(
                                !writes_blocked && !drift_blocked && proj.reversible,
                                egui::Button::new("Rollback…").small(),
                            )
                            .clicked()
                        {
                            actions.push(UiAction::Enqueue(WorkerCommand::PrepareSkills {
                                action: SkillsAction::Rollback,
                                options: base_opts.clone(),
                                for_confirm: true,
                            }));
                        }
                        if ui
                            .add_enabled(
                                !writes_blocked
                                    && !drift_blocked
                                    && proj.installed_version.is_some(),
                                egui::Button::new("Uninstall…").small(),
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
            ui.add_space(6.0);
        }
    }

    // Expandable read-only plan/diff preview table
    if let Some(ref preview) = state.projects.selected_preview {
        ui.add_space(8.0);
        Frame::new()
            .fill(pal.bg_card)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(format!(
                        "Read-Only Plan Preview — {} ({})",
                        preview.project.display(),
                        preview.skills_dir_rel
                    ))
                    .strong(),
                );
                ui.add_space(4.0);
                Grid::new("skills_preview_grid")
                    .num_columns(4)
                    .striped(true)
                    .spacing([12.0, 4.0])
                    .show(ui, |ui| {
                        for hdr in ["Role", "Status", "Change", "Proposed SHA-256"] {
                            ui.label(RichText::new(hdr).strong());
                        }
                        ui.end_row();
                        for row in &preview.targets {
                            ui.label(row.role);
                            ui.label(row.status);
                            ui.label(row.change);
                            ui.label(
                                row.proposed_sha256
                                    .as_deref()
                                    .map(|h| format!("{}…", &h[..12.min(h.len())]))
                                    .unwrap_or_else(|| "-".into()),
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

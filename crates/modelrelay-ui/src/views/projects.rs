//! Tab 2 — `Projects`: managed project skills, centered Add a Project modal,
//! active-batch safety locks, read-only plan preview, and 2-click confirmation.
use crate::{
    icons::Icon,
    state::{AppState, UiAction, WorkerCommand},
    theme::Palette,
    widgets::{self, ButtonTone, ModalSize, ModalTone},
};
use egui::{Align, Color32, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};
use modelrelay_ops::{
    fs_safe::strip_verbatim,
    plugins::PluginPinStatus,
    project_settings::{ProjectSettingsPlan, SettingsScope, WorkspaceRule},
    skills::{
        AVAILABLE_VERSION, Action as SkillsAction, Options as SkillsOptions, SkillDriftState,
        SkillsPreview,
    },
};
use modelrelay_tray_platform::FilePicker;
use std::path::PathBuf;

pub fn render_projects(
    ctx: &egui::Context,
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    actions: &mut Vec<UiAction>,
) {
    let binding_plugins: Vec<_> = state
        .settings
        .discovered_plugins
        .iter()
        .filter(|p| {
            p.status == PluginPinStatus::PinnedAndVerified
                && p.capabilities.iter().any(|c| c == "skill_binding")
        })
        .cloned()
        .collect();
    let layout_plugins: Vec<_> = state
        .settings
        .discovered_plugins
        .iter()
        .filter(|p| {
            p.status == PluginPinStatus::PinnedAndVerified
                && p.capabilities.iter().any(|c| c == "skills_layout")
        })
        .cloned()
        .collect();

    // 1. Pinned Top Header (static above scrollable projects list).
    egui::TopBottomPanel::top("mr_projects_header")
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
                    if widgets::action_button(
                        ui,
                        Icon::Plus,
                        "Add Project",
                        ButtonTone::Primary,
                        true,
                        pal,
                    )
                    .clicked()
                    {
                        open_add_project_modal(state);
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
            let r = ui.max_rect();
            ui.painter().hline(
                (r.left() - 20.0)..=(r.right() + 20.0),
                r.bottom() + 12.0,
                Stroke::new(1.0_f32, pal.border),
            );
        });

    // 2. Scrollable Middle Content Canvas.
    egui::CentralPanel::default()
        .frame(Frame::new().fill(pal.bg_canvas))
        .show_inside(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("mr_projects_scroll")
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
                            render_projects_body(ui, state, pal, actions, &binding_plugins);
                        });
                });
        });

    // Centered modal popups: Add Project, Project Settings, Remove from list, or Skills Plan/Confirm.
    render_add_project_modal(
        ctx,
        state,
        pal,
        picker,
        &binding_plugins,
        &layout_plugins,
        actions,
    );
    render_project_settings_modal(ctx, state, pal, actions);
    render_forget_modal(ctx, state, pal, actions);
    render_skills_modal(ctx, state, pal, actions);
}

fn open_add_project_modal(state: &mut AppState) {
    state.projects.pending_confirm = None;
    state.projects.selected_preview = None;
    state.projects.pending_forget = None;
    state.projects.settings_editor = None;
    state.projects.add_error = None;
    state.projects.add_busy = false;
    state.projects.add_modal_open = true;
}

fn render_projects_body(
    ui: &mut Ui,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
    binding_plugins: &[modelrelay_ops::plugins::DiscoveredPlugin],
) {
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
                RichText::new(
                    "Add a local Git repository to preview and install ModelRelay skills.",
                )
                .color(pal.text_muted)
                .size(12.5),
            );
            ui.add_space(10.0);
            if widgets::action_button(
                ui,
                Icon::Plus,
                "Add Project",
                ButtonTone::Primary,
                true,
                pal,
            )
            .clicked()
            {
                open_add_project_modal(state);
            }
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
                if !binding_plugins.is_empty() && !binding_plugins.iter().any(|p| p.id == cur) {
                    binding_plugins.first().cloned()
                } else {
                    None
                }
            });
            let effective_binding = replacement_binding
                .as_ref()
                .map(|p| p.id.clone())
                .or_else(|| proj.binding.clone());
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
                            &format!("Binding -> {}", next_b.display_title()),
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
                        strip_verbatim(&proj.project).display(),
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
                            Icon::Sliders,
                            "Settings…",
                            ButtonTone::Default,
                            true,
                            pal,
                        )
                        .on_hover_text(
                            "Configure portable (.modelrelay/project.json) or local protected paths and per-role default workspaces",
                        )
                        .clicked()
                        {
                            state.projects.pending_confirm = None;
                            state.projects.selected_preview = None;
                            state.projects.pending_forget = None;
                            actions.push(UiAction::Enqueue(WorkerCommand::LoadProjectSettings {
                                project: proj.project.clone(),
                                preferred_scope: None,
                            }));
                        }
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
}

fn render_add_project_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    picker: &dyn FilePicker,
    binding_plugins: &[modelrelay_ops::plugins::DiscoveredPlugin],
    layout_plugins: &[modelrelay_ops::plugins::DiscoveredPlugin],
    actions: &mut Vec<UiAction>,
) {
    if !state.projects.add_modal_open {
        return;
    }
    if state.projects.add_binding.is_empty()
        && let Some(first) = binding_plugins.first()
    {
        state.projects.add_binding = first.id.clone();
    }
    if state.projects.add_provider.is_empty()
        && let Some(first) = layout_plugins.first()
    {
        state.projects.add_provider = first.id.clone();
    }

    let should_close = widgets::modal_dialog(
        ctx,
        "projects_add_modal",
        ModalSize::Medium,
        ModalTone::Default,
        pal,
        |ui, layout, close| {
            let busy = state.projects.add_busy;
            widgets::modal_header(ui, "Add a Project", ModalTone::Default, pal, close, |_| {});
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Choose a local Git repository to preview or install ModelRelay skills.",
                    )
                    .color(pal.text_muted)
                    .size(12.0),
                )
                .wrap(),
            );
            ui.add_space(10.0);

            let body_h = layout.scroll_height(210.0, 140.0, 420.0);
            widgets::modal_scroll_body(ui, "projects_add_modal_scroll", body_h, |ui| {
                widgets::card(ui, pal, |ui| {
                    widgets::field_label(ui, "REPOSITORY FOLDER", pal);
                    ui.horizontal(|ui| {
                        let input_w = layout.input_width(ui, 108.0, 160.0, 560.0);
                        ui.add_enabled(
                            !busy,
                            egui::TextEdit::singleline(&mut state.projects.add_project_path)
                                .desired_width(input_w)
                                .hint_text("Select a local Git repository folder"),
                        );
                        if widgets::action_button(
                            ui,
                            Icon::Folder,
                            "Browse…",
                            ButtonTone::Default,
                            !busy,
                            pal,
                        )
                        .clicked()
                            && let Some(folder) = picker.pick_folder("Select project directory")
                        {
                            state.projects.add_project_path = folder.display().to_string();
                            state.projects.add_error = None;
                        }
                    });

                    ui.add_space(12.0);
                    ui.columns(2, |cols| {
                        cols[0].vertical(|ui| {
                            widgets::field_label(ui, "SKILL BINDING", pal);
                            let binding_label = if state.projects.add_binding.is_empty() {
                                "(auto)".to_owned()
                            } else {
                                binding_plugins
                                    .iter()
                                    .find(|p| p.id == state.projects.add_binding)
                                    .map(|p| p.display_label_with_id())
                                    .unwrap_or_else(|| state.projects.add_binding.clone())
                            };
                            ui.add_enabled_ui(!busy, |ui| {
                                egui::ComboBox::from_id_salt("projects_add_binding")
                                    .width(ui.available_width())
                                    .selected_text(binding_label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut state.projects.add_binding,
                                            String::new(),
                                            "(auto)",
                                        );
                                        for p in binding_plugins {
                                            ui.selectable_value(
                                                &mut state.projects.add_binding,
                                                p.id.clone(),
                                                p.display_label_with_id(),
                                            );
                                        }
                                    });
                            });
                        });
                        cols[1].vertical(|ui| {
                            widgets::field_label(ui, "SKILLS LAYOUT", pal);
                            let layout_label = if state.projects.add_provider.is_empty() {
                                "(auto)".to_owned()
                            } else {
                                layout_plugins
                                    .iter()
                                    .find(|p| p.id == state.projects.add_provider)
                                    .map(|p| p.display_label_with_id())
                                    .unwrap_or_else(|| state.projects.add_provider.clone())
                            };
                            ui.add_enabled_ui(!busy, |ui| {
                                egui::ComboBox::from_id_salt("projects_add_provider")
                                    .width(ui.available_width())
                                    .selected_text(layout_label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut state.projects.add_provider,
                                            String::new(),
                                            "(auto)",
                                        );
                                        for p in layout_plugins {
                                            ui.selectable_value(
                                                &mut state.projects.add_provider,
                                                p.id.clone(),
                                                p.display_label_with_id(),
                                            );
                                        }
                                    });
                            });
                        });
                    });
                });

                if let Some(ref err) = state.projects.add_error {
                    ui.add_space(10.0);
                    Frame::new()
                        .fill(pal.tint(pal.error, 14))
                        .stroke(Stroke::new(1.0_f32, pal.error))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add(
                                egui::Label::new(RichText::new(err).color(pal.error).size(12.0))
                                    .wrap(),
                            );
                        });
                }
            });

            let path_ready = !state.projects.add_project_path.trim().is_empty();
            widgets::modal_footer(
                ui,
                |ui| {
                    if busy {
                        ui.label(
                            RichText::new("Preparing preview…")
                                .color(pal.text_muted)
                                .size(12.0),
                        );
                    }
                },
                |ui| {
                    if widgets::action_button(
                        ui,
                        Icon::Update,
                        "Install…",
                        ButtonTone::Primary,
                        path_ready && !busy,
                        pal,
                    )
                    .clicked()
                    {
                        state.projects.add_busy = true;
                        state.projects.add_error = None;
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
                    if widgets::action_button(
                        ui,
                        Icon::Eye,
                        "Plan",
                        ButtonTone::Default,
                        path_ready && !busy,
                        pal,
                    )
                    .clicked()
                    {
                        state.projects.add_busy = true;
                        state.projects.add_error = None;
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
                        Icon::Close,
                        "Cancel",
                        ButtonTone::Default,
                        !busy,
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

    if should_close && !state.projects.add_busy {
        state.projects.add_modal_open = false;
        state.projects.add_error = None;
    }
}

fn render_project_settings_modal(
    ctx: &egui::Context,
    state: &mut AppState,
    pal: &Palette,
    actions: &mut Vec<UiAction>,
) {
    if state.projects.settings_editor.is_none() {
        return;
    }
    let status_msg = state.projects.status_msg.clone();
    let skills_top_dir = state.projects.settings_editor.as_ref().and_then(|ed| {
        state
            .projects
            .projects
            .iter()
            .find(|p| p.project == ed.project)
            .and_then(|p| p.skills_dir.as_deref())
            .and_then(|s| s.split(['/', '\\']).next())
            .map(str::to_ascii_lowercase)
    });
    let should_close = widgets::modal_dialog(
        ctx,
        "projects_settings_modal",
        ModalSize::Wide,
        ModalTone::Default,
        pal,
        |ui, layout, close| {
            let Some(ref mut ed) = state.projects.settings_editor else {
                return;
            };
            let writes_blocked = ed.loaded.batch_guard.blocks_writes();
            let is_dirty = ed.is_dirty();
            let reviewing = ed.reviewing;

            let edit_scroll_h = layout.scroll_height(235.0, 200.0, 720.0);
            let review_scroll_h = layout.scroll_height(295.0, 180.0, 620.0);

            // ── Pinned Header ─────────────────────────────────────────────────
            let clean_proj = strip_verbatim(&ed.project);
            let name = clean_proj
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Project");
            widgets::modal_header(
                ui,
                &format!("Project Settings — {name}"),
                ModalTone::Default,
                pal,
                close,
                |ui| {
                    ui.add_space(6.0);
                    if writes_blocked {
                        widgets::status_pill(
                            ui,
                            "Active batch — writes locked",
                            pal.error,
                            false,
                            pal,
                        );
                    } else {
                        widgets::status_pill(ui, "Idle", pal.running, false, pal);
                    }
                    if is_dirty {
                        widgets::status_pill(ui, "Unsaved changes", pal.pending, false, pal);
                    }
                },
            );
            ui.label(
                RichText::new(clean_proj.display().to_string())
                    .monospace()
                    .color(pal.text_muted)
                    .size(11.5),
            );

            ui.add_space(8.0);
            // Proper icon underline tabs matching Settings sub-tabs; switching preserves both drafts
            // and, while reviewing, immediately previews the newly selected tab.
            ui.horizontal(|ui| {
                let repo_lbl = if ed.is_layer_dirty(SettingsScope::Repo) {
                    "Repository (.modelrelay/project.json) •"
                } else {
                    "Repository (.modelrelay/project.json)"
                };
                if widgets::underline_tab(
                    ui,
                    Icon::Folder,
                    repo_lbl,
                    ed.scope == SettingsScope::Repo,
                    pal,
                )
                .clicked()
                    && ed.switch_scope(SettingsScope::Repo)
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::PlanProjectSettings {
                        project: ed.project.clone(),
                        scope: ed.scope,
                        proposed: ed.draft().clone(),
                    }));
                }
                let local_lbl = if ed.is_layer_dirty(SettingsScope::Local) {
                    "Local Override (This Machine) •"
                } else {
                    "Local Override (This Machine)"
                };
                if widgets::underline_tab(
                    ui,
                    Icon::Sliders,
                    local_lbl,
                    ed.scope == SettingsScope::Local,
                    pal,
                )
                .clicked()
                    && ed.switch_scope(SettingsScope::Local)
                {
                    actions.push(UiAction::Enqueue(WorkerCommand::PlanProjectSettings {
                        project: ed.project.clone(),
                        scope: ed.scope,
                        proposed: ed.draft().clone(),
                    }));
                }
            });
            ui.separator();
            ui.add_space(8.0);

            // ── Front-and-center Review & Confirm View (no scrolling needed) ──
            if reviewing {
                if let Some(plan) = ed.pending_plan.clone() {
                    render_project_settings_review_body(ui, &plan, review_scroll_h, pal);
                } else {
                    widgets::card(ui, pal, |ui| {
                        ui.label(
                            RichText::new("Computing change preview…")
                                .color(pal.text_muted)
                                .size(12.5),
                        );
                    });
                }
            } else {
                ui.label(
                    RichText::new(if ed.scope == SettingsScope::Repo {
                        "Portable settings stored in .modelrelay/project.json so protected paths and default workspaces travel with Git."
                    } else {
                        "Machine-local overrides stored outside the repository; merged additively on top of repository settings."
                    })
                    .color(pal.text_muted)
                    .size(11.5),
                );
                ui.add_space(8.0);

                // ── Scrollable Structured Edit Body ───────────────────────────
                widgets::modal_scroll_body(
                    ui,
                    "projects_settings_modal_scroll",
                    edit_scroll_h,
                    |ui| {
                        // ── Section 1: Protected Paths ────────────────────────
                        widgets::card(ui, pal, |ui| {
                            widgets::header_row(ui, |ui| {
                                ui.label(
                                    RichText::new("Protected Paths")
                                        .color(pal.text_primary)
                                        .strong()
                                        .size(13.5),
                                );
                                widgets::status_pill(
                                    ui,
                                    &format!("{}", ed.draft().scope.protected.len()),
                                    pal.text_muted,
                                    false,
                                    pal,
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new("Read-only across all tasks")
                                            .color(pal.text_muted)
                                            .size(11.5),
                                    );
                                });
                            });
                            ui.add_space(6.0);

                            let mut remove_prot: Option<usize> = None;
                            widgets::table_frame(ui, pal, |ui, full_w| {
                                widgets::table_row_frame(
                                    ui,
                                    full_w,
                                    true,
                                    false,
                                    pal,
                                    |ui, inner_w| {
                                        let cols = widgets::table_column_widths(
                                            inner_w,
                                            12.0,
                                            &[0.84, 0.16],
                                        );
                                        widgets::table_cell(ui, cols[0], |ui| {
                                            ui.label(
                                                RichText::new("PATH")
                                                    .color(pal.text_muted)
                                                    .strong()
                                                    .size(11.0),
                                            );
                                        });
                                        widgets::table_cell_right(ui, cols[1], |ui| {
                                            ui.label(
                                                RichText::new("ACTION")
                                                    .color(pal.text_muted)
                                                    .strong()
                                                    .size(11.0),
                                            );
                                        });
                                    },
                                );
                                if ed.draft().scope.protected.is_empty() {
                                    widgets::table_row_frame(
                                        ui,
                                        full_w,
                                        false,
                                        false,
                                        pal,
                                        |ui, inner_w| {
                                            widgets::table_cell(ui, inner_w, |ui| {
                                                ui.label(
                                            RichText::new(
                                                "No protected paths configured in this layer.",
                                            )
                                            .color(pal.text_muted)
                                            .size(12.0),
                                        );
                                            });
                                        },
                                    );
                                } else {
                                    for (idx, p) in ed.draft().scope.protected.iter().enumerate() {
                                        widgets::table_row_frame(
                                            ui,
                                            full_w,
                                            false,
                                            idx % 2 == 1,
                                            pal,
                                            |ui, inner_w| {
                                                let cols = widgets::table_column_widths(
                                                    inner_w,
                                                    12.0,
                                                    &[0.84, 0.16],
                                                );
                                                widgets::table_cell(ui, cols[0], |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(p)
                                                                .monospace()
                                                                .color(pal.text_primary)
                                                                .size(12.0),
                                                        )
                                                        .wrap(),
                                                    );
                                                });
                                                widgets::table_cell_right(ui, cols[1], |ui| {
                                                    if widgets::icon_button(
                                                        ui,
                                                        Icon::Trash,
                                                        "Remove protected path",
                                                        !writes_blocked,
                                                        26.0,
                                                        pal,
                                                    )
                                                    .clicked()
                                                    {
                                                        remove_prot = Some(idx);
                                                    }
                                                });
                                            },
                                        );
                                    }
                                }
                            });
                            if let Some(idx) = remove_prot {
                                ed.draft_mut().scope.protected.remove(idx);
                                ed.pending_plan = None;
                            }

                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                let prot_input_w = layout.input_width(ui, 160.0, 180.0, 380.0);
                                ui.add(
                                    egui::TextEdit::singleline(&mut ed.new_protected)
                                        .desired_width(prot_input_w)
                                        .hint_text("Repo-relative path or folder (e.g. original)"),
                                );
                                let can_add =
                                    !writes_blocked && !ed.new_protected.trim().is_empty();
                                if widgets::action_button(
                                    ui,
                                    Icon::Plus,
                                    "Add Protected",
                                    ButtonTone::Default,
                                    can_add,
                                    pal,
                                )
                                .clicked()
                                {
                                    let val =
                                        ed.new_protected.trim().trim_end_matches('/').to_owned();
                                    if !val.is_empty()
                                        && !ed.draft().scope.protected.iter().any(|p| p == &val)
                                    {
                                        ed.draft_mut().scope.protected.push(val);
                                        ed.pending_plan = None;
                                    }
                                    ed.new_protected.clear();
                                }
                            });
                        }); // end Protected Paths card

                        ui.add_space(10.0);

                        // ── Section 2: Default Workspaces ─────────────────────────
                        widgets::card(ui, pal, |ui| {
                            widgets::header_row(ui, |ui| {
                                ui.label(
                                    RichText::new("Default Workspaces")
                                        .color(pal.text_primary)
                                        .strong()
                                        .size(13.5),
                                );
                                widgets::status_pill(
                                    ui,
                                    &format!("{}", ed.draft().scope.workspaces.len()),
                                    pal.text_muted,
                                    false,
                                    pal,
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new("Auto-merged per role in mr_plan")
                                            .color(pal.text_muted)
                                            .size(11.5),
                                    );
                                });
                            });
                            ui.add_space(4.0);

                            let mut remove_ws: Option<usize> = None;
                            let ws_weights = [0.36, 0.14, 0.24, 0.18, 0.08];
                            widgets::table_frame(ui, pal, |ui, full_w| {
                                widgets::table_row_frame(
                                    ui,
                                    full_w,
                                    true,
                                    false,
                                    pal,
                                    |ui, inner_w| {
                                        let cols = widgets::table_column_widths(
                                            inner_w,
                                            12.0,
                                            &ws_weights,
                                        );
                                        for (i, hdr) in ["PATH", "KIND", "OPERATIONS", "ROLES"]
                                            .iter()
                                            .enumerate()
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
                                        widgets::table_cell_right(ui, cols[4], |ui| {
                                            ui.label(
                                                RichText::new("")
                                                    .color(pal.text_muted)
                                                    .strong()
                                                    .size(11.0),
                                            );
                                        });
                                    },
                                );
                                if ed.draft().scope.workspaces.is_empty() {
                                    widgets::table_row_frame(
                                        ui,
                                        full_w,
                                        false,
                                        false,
                                        pal,
                                        |ui, inner_w| {
                                            widgets::table_cell(ui, inner_w, |ui| {
                                                ui.label(
                                            RichText::new(
                                                "No default workspaces configured in this layer.",
                                            )
                                            .color(pal.text_muted)
                                            .size(12.0),
                                        );
                                            });
                                        },
                                    );
                                } else {
                                    for (idx, w) in ed.draft().scope.workspaces.iter().enumerate() {
                                        widgets::table_row_frame(
                                            ui,
                                            full_w,
                                            false,
                                            idx % 2 == 1,
                                            pal,
                                            |ui, inner_w| {
                                                let cols = widgets::table_column_widths(
                                                    inner_w,
                                                    12.0,
                                                    &ws_weights,
                                                );
                                                widgets::table_cell(ui, cols[0], |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(&w.path)
                                                                .monospace()
                                                                .color(pal.text_primary)
                                                                .size(12.0),
                                                        )
                                                        .wrap(),
                                                    );
                                                });
                                                widgets::table_cell_center(ui, cols[1], |ui| {
                                                    let col = if w.kind == "research" {
                                                        pal.pending
                                                    } else {
                                                        pal.accent
                                                    };
                                                    widgets::status_pill(
                                                        ui, &w.kind, col, false, pal,
                                                    );
                                                });
                                                widgets::table_cell(ui, cols[2], |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(w.ops.join(", "))
                                                                .monospace()
                                                                .color(pal.text_secondary)
                                                                .size(11.5),
                                                        )
                                                        .wrap(),
                                                    );
                                                });
                                                widgets::table_cell(ui, cols[3], |ui| {
                                                    let roles = if w.roles.is_empty() {
                                                        "all".to_owned()
                                                    } else {
                                                        w.roles.join(", ")
                                                    };
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(roles)
                                                                .color(pal.text_secondary)
                                                                .size(11.5),
                                                        )
                                                        .wrap(),
                                                    );
                                                });
                                                widgets::table_cell_right(ui, cols[4], |ui| {
                                                    if widgets::icon_button(
                                                        ui,
                                                        Icon::Trash,
                                                        "Remove workspace rule",
                                                        !writes_blocked,
                                                        26.0,
                                                        pal,
                                                    )
                                                    .clicked()
                                                    {
                                                        remove_ws = Some(idx);
                                                    }
                                                });
                                            },
                                        );
                                    }
                                }
                            });
                            if let Some(idx) = remove_ws {
                                ed.draft_mut().scope.workspaces.remove(idx);
                                ed.pending_plan = None;
                            }

                            // Clean 2-row "Add Workspace" inset form
                            ui.add_space(8.0);
                            Frame::new()
                                .fill(pal.bg_canvas)
                                .stroke(Stroke::new(1.0_f32, pal.border_soft))
                                .corner_radius(CornerRadius::same(4))
                                .inner_margin(Margin::symmetric(12, 10))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Path:").color(pal.text_muted).size(12.0),
                                        );
                                        let ws_input_w =
                                            layout.input_width(ui, 340.0, 140.0, 300.0);
                                        ui.add(
                                            egui::TextEdit::singleline(&mut ed.new_ws_path)
                                                .desired_width(ws_input_w)
                                                .hint_text("e.g. build-windows or _rea"),
                                        );
                                        ui.add_space(8.0);
                                        ui.label(
                                            RichText::new("Kind:").color(pal.text_muted).size(12.0),
                                        );
                                        egui::ComboBox::from_id_salt("proj_ws_kind")
                                            .selected_text(ed.new_ws_kind.as_str())
                                            .width(100.0)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(
                                                    &mut ed.new_ws_kind,
                                                    "generated".to_owned(),
                                                    "generated",
                                                );
                                                ui.selectable_value(
                                                    &mut ed.new_ws_kind,
                                                    "research".to_owned(),
                                                    "research",
                                                );
                                            });
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let can_add_ws = !writes_blocked
                                                    && !ed.new_ws_path.trim().is_empty()
                                                    && (ed.new_ws_create
                                                        || ed.new_ws_modify
                                                        || ed.new_ws_delete);
                                                if widgets::action_button(
                                                    ui,
                                                    Icon::Plus,
                                                    "Add Workspace",
                                                    ButtonTone::Default,
                                                    can_add_ws,
                                                    pal,
                                                )
                                                .clicked()
                                                {
                                                    let p = ed
                                                        .new_ws_path
                                                        .trim()
                                                        .trim_end_matches('/')
                                                        .to_owned();
                                                    let mut ops = Vec::new();
                                                    if ed.new_ws_create {
                                                        ops.push("create".to_owned());
                                                    }
                                                    if ed.new_ws_modify {
                                                        ops.push("modify".to_owned());
                                                    }
                                                    if ed.new_ws_delete {
                                                        ops.push("delete".to_owned());
                                                    }
                                                    let mut roles = Vec::new();
                                                    if ed.new_ws_dev {
                                                        roles.push("developer".to_owned());
                                                    }
                                                    if ed.new_ws_research {
                                                        roles.push("research".to_owned());
                                                    }
                                                    let new_kind = ed.new_ws_kind.clone();
                                                    ed.draft_mut().scope.workspaces.retain(|w| {
                                                        !(w.path == p && w.kind == new_kind)
                                                    });
                                                    ed.draft_mut().scope.workspaces.push(
                                                        WorkspaceRule {
                                                            path: p,
                                                            kind: new_kind,
                                                            ops,
                                                            roles,
                                                        },
                                                    );
                                                    ed.new_ws_path.clear();
                                                    ed.pending_plan = None;
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("Operations:")
                                                .color(pal.text_muted)
                                                .size(12.0),
                                        );
                                        ui.checkbox(&mut ed.new_ws_create, "create");
                                        ui.checkbox(&mut ed.new_ws_modify, "modify");
                                        ui.checkbox(&mut ed.new_ws_delete, "delete");
                                        ui.add_space(16.0);
                                        ui.label(
                                            RichText::new("Roles:")
                                                .color(pal.text_muted)
                                                .size(12.0),
                                        );
                                        ui.checkbox(&mut ed.new_ws_dev, "developer");
                                        ui.checkbox(&mut ed.new_ws_research, "research");
                                    });
                                });
                        }); // end Default Workspaces card

                        // ── Section 3: Uncovered Ignored Folders (optional) ───────
                        let uncovered: Vec<String> = ed
                            .loaded
                            .detected_ignored_dirs
                            .iter()
                            .filter(|d| {
                                let dl = d.to_ascii_lowercase();
                                if matches!(dl.as_str(), ".git" | ".modelrelay")
                                    || skills_top_dir.as_deref() == Some(dl.as_str())
                                {
                                    return false;
                                }
                                let prefix = format!("{d}/");
                                let in_prot = ed
                                    .draft()
                                    .scope
                                    .protected
                                    .iter()
                                    .any(|p| p == *d || p.starts_with(&prefix));
                                let in_ws = ed
                                    .draft()
                                    .scope
                                    .workspaces
                                    .iter()
                                    .any(|w| w.path == **d || w.path.starts_with(&prefix));
                                !in_prot && !in_ws
                            })
                            .cloned()
                            .collect();
                        if !uncovered.is_empty() {
                            ui.add_space(10.0);
                            widgets::card(ui, pal, |ui| {
                                widgets::header_row(ui, |ui| {
                                    ui.label(
                                        RichText::new("Uncovered Ignored Folders")
                                            .color(pal.text_primary)
                                            .strong()
                                            .size(13.5),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.label(
                                            RichText::new(
                                                "Quick-add detected gitignored directories",
                                            )
                                            .color(pal.text_muted)
                                            .size(11.5),
                                        );
                                    });
                                });
                                ui.add_space(4.0);
                                widgets::table_frame(ui, pal, |ui, full_w| {
                                    for (idx, dir) in uncovered.iter().enumerate() {
                                        widgets::table_row_frame(
                                            ui,
                                            full_w,
                                            false,
                                            idx % 2 == 1,
                                            pal,
                                            |ui, inner_w| {
                                                let cols = widgets::table_column_widths(
                                                    inner_w,
                                                    12.0,
                                                    &[0.44, 0.56],
                                                );
                                                widgets::table_cell(ui, cols[0], |ui| {
                                                    ui.add(
                                                        egui::Label::new(
                                                            RichText::new(dir)
                                                                .monospace()
                                                                .color(pal.text_primary)
                                                                .size(12.0),
                                                        )
                                                        .wrap(),
                                                    );
                                                });
                                                widgets::table_cell_right(ui, cols[1], |ui| {
                                                    if widgets::action_button_sized(
                                                        ui,
                                                        Icon::Shield,
                                                        "Protected",
                                                        ButtonTone::Subtle,
                                                        !writes_blocked,
                                                        None,
                                                        24.0,
                                                        pal,
                                                    )
                                                    .clicked()
                                                    {
                                                        ed.draft_mut()
                                                            .scope
                                                            .protected
                                                            .push(dir.clone());
                                                        ed.pending_plan = None;
                                                    }
                                                    if widgets::action_button_sized(
                                                        ui,
                                                        Icon::Plus,
                                                        "Research",
                                                        ButtonTone::Subtle,
                                                        !writes_blocked,
                                                        None,
                                                        24.0,
                                                        pal,
                                                    )
                                                    .clicked()
                                                    {
                                                        ed.draft_mut().scope.workspaces.push(
                                                            WorkspaceRule {
                                                                path: dir.clone(),
                                                                kind: "research".to_owned(),
                                                                ops: vec![
                                                                    "create".into(),
                                                                    "modify".into(),
                                                                ],
                                                                roles: vec![
                                                                    "developer".into(),
                                                                    "research".into(),
                                                                ],
                                                            },
                                                        );
                                                        ed.pending_plan = None;
                                                    }
                                                    if widgets::action_button_sized(
                                                        ui,
                                                        Icon::Plus,
                                                        "Generated",
                                                        ButtonTone::Subtle,
                                                        !writes_blocked,
                                                        None,
                                                        24.0,
                                                        pal,
                                                    )
                                                    .clicked()
                                                    {
                                                        ed.draft_mut().scope.workspaces.push(
                                                            WorkspaceRule {
                                                                path: dir.clone(),
                                                                kind: "generated".to_owned(),
                                                                ops: vec![
                                                                    "create".into(),
                                                                    "modify".into(),
                                                                    "delete".into(),
                                                                ],
                                                                roles: vec!["developer".into()],
                                                            },
                                                        );
                                                        ed.pending_plan = None;
                                                    }
                                                });
                                            },
                                        );
                                    }
                                });
                            }); // end Uncovered Ignored Folders card
                        }
                    },
                );
            }

            // ── Pinned Footer ─────────────────────────────────────────────────
            widgets::modal_footer(
                ui,
                |ui| {
                    if let Some((ok, ref msg)) = status_msg {
                        ui.label(
                            RichText::new(msg)
                                .color(if ok { pal.running } else { pal.error })
                                .size(12.0),
                        );
                    }
                },
                |ui| {
                    if reviewing {
                        if let Some(ref plan) = ed.pending_plan {
                            let can_apply = !writes_blocked && plan.changed;
                            if widgets::action_button(
                                ui,
                                Icon::Check,
                                "Apply Changes",
                                ButtonTone::Primary,
                                can_apply,
                                pal,
                            )
                            .clicked()
                            {
                                actions.push(UiAction::Enqueue(
                                    WorkerCommand::ApplyProjectSettings {
                                        project: ed.project.clone(),
                                        scope: plan.scope,
                                        proposed: plan.proposed.clone(),
                                        proposal_hash: plan.proposal_hash.clone(),
                                    },
                                ));
                            }
                        }
                        if widgets::action_button(
                            ui,
                            Icon::ChevronLeft,
                            "Back to Edit",
                            ButtonTone::Default,
                            true,
                            pal,
                        )
                        .clicked()
                        {
                            ed.reviewing = false;
                            ed.pending_plan = None;
                        }
                    } else {
                        if widgets::action_button(
                            ui,
                            Icon::Eye,
                            "Review & Save…",
                            ButtonTone::Primary,
                            !writes_blocked && is_dirty,
                            pal,
                        )
                        .clicked()
                        {
                            ed.reviewing = true;
                            ed.pending_plan = None;
                            actions.push(UiAction::Enqueue(WorkerCommand::PlanProjectSettings {
                                project: ed.project.clone(),
                                scope: ed.scope,
                                proposed: ed.draft().clone(),
                            }));
                        }
                        if widgets::action_button(
                            ui,
                            Icon::Rollback,
                            "Revert",
                            ButtonTone::Default,
                            !writes_blocked && is_dirty,
                            pal,
                        )
                        .on_hover_text("Discard unsaved edits in this layer without closing")
                        .clicked()
                        {
                            ed.revert();
                        }
                    }
                },
            );
        },
    );

    if should_close {
        state.projects.settings_editor = None;
    }
}

fn render_project_settings_review_body(
    ui: &mut Ui,
    plan: &ProjectSettingsPlan,
    max_scroll_h: f32,
    pal: &Palette,
) {
    widgets::card(ui, pal, |ui| {
        widgets::header_row(ui, |ui| {
            ui.label(
                RichText::new("Review & Apply Project Settings")
                    .color(pal.text_primary)
                    .strong()
                    .size(14.5),
            );
            let (lbl, col) = if plan.changed {
                ("Ready to apply", pal.accent)
            } else {
                ("No changes", pal.text_muted)
            };
            widgets::status_pill(ui, lbl, col, false, pal);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!(
                        "proposal #{}",
                        &plan.proposal_hash[..12.min(plan.proposal_hash.len())]
                    ))
                    .monospace()
                    .color(pal.text_muted)
                    .size(11.5),
                );
            });
        });
        ui.add_space(4.0);
        let clean_target = strip_verbatim(std::path::Path::new(&plan.target_display))
            .display()
            .to_string();
        ui.label(
            RichText::new(format!("Target ({}): {clean_target}", plan.scope.as_str()))
                .monospace()
                .color(pal.text_secondary)
                .size(12.0),
        );
        ui.add_space(10.0);

        let mut rows: Vec<(&'static str, Color32, &'static str, String)> = Vec::new();
        for p in &plan.diff.added_protected {
            rows.push(("Add", pal.running, "Protected", p.clone()));
        }
        for p in &plan.diff.removed_protected {
            rows.push(("Remove", pal.error, "Protected", p.clone()));
        }
        for w in &plan.diff.added_workspaces {
            let roles = if w.roles.is_empty() {
                "all".to_owned()
            } else {
                w.roles.join(", ")
            };
            rows.push((
                "Add",
                pal.running,
                "Workspace",
                format!(
                    "{}  [{} | ops: {} | roles: {}]",
                    w.path,
                    w.kind,
                    w.ops.join(", "),
                    roles
                ),
            ));
        }
        for w in &plan.diff.changed_workspaces {
            let roles = if w.roles.is_empty() {
                "all".to_owned()
            } else {
                w.roles.join(", ")
            };
            rows.push((
                "Update",
                pal.accent,
                "Workspace",
                format!(
                    "{}  [{} | ops: {} | roles: {}]",
                    w.path,
                    w.kind,
                    w.ops.join(", "),
                    roles
                ),
            ));
        }
        for w in &plan.diff.removed_workspaces {
            rows.push((
                "Remove",
                pal.error,
                "Workspace",
                format!("{}  [{}]", w.path, w.kind),
            ));
        }
        if plan.diff.other_sections_changed {
            rows.push((
                "Update",
                pal.accent,
                "Settings",
                "workflow / checks / extensions fields updated".to_owned(),
            ));
        }

        let weights = [0.12, 0.14, 0.74];
        widgets::modal_scroll_body(ui, "projects_settings_review_scroll", max_scroll_h, |ui| {
            widgets::table_frame(ui, pal, |ui, full_w| {
                widgets::table_row_frame(ui, full_w, true, false, pal, |ui, inner_w| {
                    let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                    for (i, hdr) in ["CHANGE", "SECTION", "DETAILS"].iter().enumerate() {
                        widgets::table_cell(ui, cols[i], |ui| {
                            ui.label(
                                RichText::new(*hdr)
                                    .color(pal.text_muted)
                                    .strong()
                                    .size(11.0),
                            );
                        });
                    }
                });
                if rows.is_empty() {
                    widgets::table_row_frame(ui, full_w, false, false, pal, |ui, inner_w| {
                        widgets::table_cell(ui, inner_w, |ui| {
                            ui.label(
                                RichText::new("No changes detected against the saved file.")
                                    .color(pal.text_muted)
                                    .size(12.0),
                            );
                        });
                    });
                } else {
                    for (idx, (chg, col, sec, detail)) in rows.iter().enumerate() {
                        widgets::table_row_frame(
                            ui,
                            full_w,
                            false,
                            idx % 2 == 1,
                            pal,
                            |ui, inner_w| {
                                let cols = widgets::table_column_widths(inner_w, 12.0, &weights);
                                widgets::table_cell_center(ui, cols[0], |ui| {
                                    widgets::status_pill(ui, chg, *col, false, pal);
                                });
                                widgets::table_cell_center(ui, cols[1], |ui| {
                                    ui.label(
                                        RichText::new(*sec)
                                            .color(pal.text_secondary)
                                            .strong()
                                            .size(12.0),
                                    );
                                });
                                widgets::table_cell(ui, cols[2], |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(detail)
                                                .monospace()
                                                .color(pal.text_primary)
                                                .size(11.5),
                                        )
                                        .wrap(),
                                    );
                                });
                            },
                        );
                    }
                }
            });
        });

        if !plan.warnings.is_empty() {
            ui.add_space(10.0);
            for w in &plan.warnings {
                ui.label(RichText::new(w).color(pal.pending).size(12.0));
            }
        }
    });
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
    let should_close = widgets::modal_dialog(
        ctx,
        "projects_forget_modal",
        ModalSize::Compact,
        ModalTone::Danger,
        pal,
        |ui, layout, close| {
            widgets::modal_header(
                ui,
                "Remove Project from List",
                ModalTone::Danger,
                pal,
                close,
                |_| {},
            );
            ui.add_space(6.0);

            let body_h = layout.scroll_height(190.0, 120.0, 320.0);
            widgets::modal_scroll_body(ui, "projects_forget_modal_scroll", body_h, |ui| {
                ui.label(
                    RichText::new(strip_verbatim(&proj.project).display().to_string())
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
            });

            widgets::modal_footer(
                ui,
                |_| {},
                |ui| {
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
                        *close = true;
                    }
                },
            );
        },
    );
    if should_close {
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

    let (title, tone, preview, confirm_meta) = if let Some(c) = confirm {
        let (title, tone) = match c.action {
            SkillsAction::Uninstall => ("Confirm Uninstall", ModalTone::Danger),
            SkillsAction::Update => ("Confirm Update", ModalTone::Warning),
            SkillsAction::Install => ("Confirm Install", ModalTone::Warning),
            SkillsAction::Rollback => ("Confirm Rollback", ModalTone::Warning),
            _ => ("Confirm Skills Change", ModalTone::Warning),
        };
        (title, tone, c.preview, Some((c.action, c.options)))
    } else if let Some(p) = preview_only {
        ("Plan Preview", ModalTone::Accent, p, None)
    } else {
        return;
    };

    let should_close = widgets::modal_dialog(
        ctx,
        "projects_skills_modal",
        ModalSize::Medium,
        tone,
        pal,
        |ui, layout, close| {
            widgets::modal_header(ui, title, tone, pal, close, |_| {});
            ui.add_space(6.0);

            // Project & target summary
            let binding_summary =
                format_binding_summary(confirm_meta.as_ref().map(|(a, _)| *a), &preview);
            let version_summary =
                format_version_summary(confirm_meta.as_ref().map(|(a, _)| *a), &preview);
            ui.label(
                RichText::new(strip_verbatim(&preview.project).display().to_string())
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

            ui.add_space(10.0);

            let reserved = if confirm_meta.is_some() { 245.0 } else { 190.0 };
            let body_h = layout.scroll_height(reserved, 180.0, 580.0);
            let blocked = preview.batch_guard.blocks_writes();
            widgets::modal_scroll_body(ui, "projects_skills_modal_scroll", body_h, |ui| {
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
            });

            if let Some((action, options)) = confirm_meta {
                widgets::modal_footer(
                    ui,
                    |_| {},
                    |ui| {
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
                            *close = true;
                        }
                    },
                );
            }
        },
    );

    if should_close {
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

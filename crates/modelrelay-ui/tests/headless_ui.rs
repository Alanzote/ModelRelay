//! Headless `egui` render-pass and state-machine integration tests for `modelrelay-ui`.
//! Runs completely offline with zero display, GPU, or OS windowing required.
use modelrelay_core::{
    control::{BlockReason, Phase, Status},
    logging::{LogLevel, LogRecord},
};
use modelrelay_ops::{
    BatchGuard,
    config_mgr::ConfigPlan,
    fs_safe::Document,
    logs::LogInspectResult,
    plugins::{DiscoveredPlugin, PluginPinStatus},
    project_settings::{
        LoadedProjectSettings, ProjectSettings, ProjectSettingsPlan, SettingsDiff, SettingsScope,
        WorkspaceRule,
    },
    provider::{
        Action as ProviderAction, DuplicateMcpAdvisory, IntegrationDelivery, IntegrationPreview,
        Options as ProviderOptions, Target as ProviderTarget,
    },
    skills::{
        Action as SkillsAction, ManagedProjectSummary, Options as SkillsOptions, SkillDriftState,
        SkillsPreview, TargetRow as SkillsTargetRow,
    },
};
use modelrelay_plugin_sdk::{
    backend::{StarterPreset, StarterProfileSpec, StarterRoleSpec, StarterRouteSpec},
    provider::{McpDeliveryMode, ProviderRouteSpec},
    settings::{FieldKind, SettingField, SettingValue, SettingsSchemaReply, SettingsSection},
};
use modelrelay_tray_platform::FilePicker;
use modelrelay_ui::{
    AppState, DiagnosticsSectionTab, RelaySnapshot, Tab, UiAction, UiPrefs, WorkerEvent,
    popover::render_popover,
    state::{ConfigApplyMode, McpOwnerChoice, SettingsSectionTab},
    theme,
    window::render_main_window,
};
use std::{collections::BTreeMap, path::PathBuf};

struct MockPicker;
impl FilePicker for MockPicker {
    fn pick_folder(&self, _title: &str) -> Option<PathBuf> {
        None
    }
    fn pick_file(&self, _title: &str, _filter_name: &str, _extensions: &[&str]) -> Option<PathBuf> {
        None
    }
}

fn sample_running_status(blocked: bool) -> Status {
    Status {
        active_preset: None,
        default_preset: None,
        available_presets: Vec::new(),
        version: modelrelay_core::version::BUILD_VERSION.into(),
        run_id: "run-99".into(),
        diagnostics: "off".into(),
        pid: 1234,
        mode: "operator".into(),
        listener: "127.0.0.1:1236".parse().unwrap(),
        backend: "10.10.0.5:1234".parse().unwrap(),
        desktop_close: false,
        last_verified_profile: Some("developer".into()),
        active_profile: Some("developer".into()),
        phase: Phase::Loading,
        load_progress: Some(50),
        phase_chunks: 0,
        phase_elapsed_ms: 4_000,
        short_residency_switches: 1,
        capacity: serde_json::Value::Null,
        active: 1,
        queued: 0,
        blocked,
        blocked_reason: blocked.then_some(BlockReason::QuiescenceUnverified),
        blocked_detail: blocked.then_some("sample drift detail".into()),
        draining: false,
    }
}

fn run_headless_frame(ctx: &egui::Context, state: &mut AppState) {
    let dark = theme::apply_theme(ctx, state.prefs.theme, state.os_dark);
    let _ = ctx.run(egui::RawInput::default(), |c| {
        let _ = render_main_window(c, state, dark, &MockPicker);
    });
}

#[test]
fn headless_egui_renders_popover_all_tabs_and_all_setup_steps_without_panic() {
    let ctx = egui::Context::default();
    let mut state = AppState::new(PathBuf::from("."), None, UiPrefs::default(), true);
    state.snapshot = RelaySnapshot::Running(Box::new(sample_running_status(true)));
    state.pending = None;

    // 1. Popover renders cleanly in dark and light modes.
    for dark in [true, false] {
        let _ = ctx.run(egui::RawInput::default(), |c| {
            let _ = render_popover(c, &state, dark);
        });
    }

    // 2. Overview tab (expanded & collapsed rail, dark & light, blocked + remote backend warning).
    state.active_tab = Tab::Overview;
    for collapsed in [false, true] {
        state.prefs.rail_collapsed = collapsed;
        run_headless_frame(&ctx, &mut state);
    }
    state.prefs.rail_collapsed = false;
    state.os_dark = false;
    run_headless_frame(&ctx, &mut state);
    state.os_dark = true;

    // 3. Projects tab with one active-batch-blocked project and one clean updatable project.
    state.projects.projects = vec![
        ManagedProjectSummary {
            project: PathBuf::from("C:\\Projects\\Alpha"),
            state_dir: PathBuf::from("C:\\Install\\skill-state\\alpha"),
            installed_version: Some("0.0.9".into()),
            binding: Some("host-a".into()),
            provider: Some("agent-a".into()),
            skills_dir: Some(".agent/skills".into()),
            manifest_sha256: Some("a".repeat(64)),
            transaction: 2,
            reversible: true,
            drift_state: SkillDriftState::UpToDate,
            batch_guard: BatchGuard::Active {
                batch: "B1".into(),
                state: "active".into(),
            },
        },
        ManagedProjectSummary {
            project: PathBuf::from("C:\\Projects\\Beta"),
            state_dir: PathBuf::from("C:\\Install\\skill-state\\beta"),
            installed_version: Some("0.0.9".into()),
            binding: Some("host-a".into()),
            provider: Some("agent-a".into()),
            skills_dir: Some(".agent/skills".into()),
            manifest_sha256: Some("b".repeat(64)),
            transaction: 1,
            reversible: false,
            drift_state: SkillDriftState::UpToDate,
            batch_guard: BatchGuard::None,
        },
        ManagedProjectSummary {
            project: PathBuf::from("C:\\Projects\\Gone"),
            state_dir: PathBuf::from("C:\\Install\\skill-state\\gone"),
            installed_version: Some("0.1.0".into()),
            binding: Some("host-platform".into()),
            provider: Some("agent-a".into()),
            skills_dir: Some(".agent/skills".into()),
            manifest_sha256: Some("d".repeat(64)),
            transaction: 1,
            reversible: false,
            drift_state: SkillDriftState::ProjectMissing,
            batch_guard: BatchGuard::None,
        },
    ];
    state.active_tab = Tab::Projects;
    run_headless_frame(&ctx, &mut state);

    // 3a. Remove-from-list confirmation modal renders cleanly.
    state.projects.pending_forget = state.projects.projects.last().cloned();
    run_headless_frame(&ctx, &mut state);
    state.apply_worker_event(WorkerEvent::ProjectForgotten(Ok("Removed.".into())));
    assert!(state.projects.pending_forget.is_none());

    // 3b. Projects confirmation modal (showing changes + confirm/cancel in-modal) and Plan Preview modal.
    let sample_preview = SkillsPreview {
        project: PathBuf::from("C:\\Projects\\Beta"),
        skills_dir_rel: ".agent/skills".into(),
        skills_dir_path: PathBuf::from("C:\\Projects\\Beta\\.agent\\skills"),
        available_version: "0.1.0",
        available_binding: Some("host-platform".into()),
        available_manifest: Some("c".repeat(64)),
        installed_version: Some("0.0.9".into()),
        installed_binding: Some("host-a".into()),
        installed_manifest: Some("b".repeat(64)),
        transaction: 1,
        reversible: false,
        targets: vec![
            SkillsTargetRow {
                role: "architect",
                status: "managed",
                change: "update",
                current_sha256: Some("b".repeat(64)),
                recorded_sha256: Some("b".repeat(64)),
                proposed_sha256: Some("c".repeat(64)),
            },
            SkillsTargetRow {
                role: "developer",
                status: "managed",
                change: "remove",
                current_sha256: Some("b".repeat(64)),
                recorded_sha256: Some("b".repeat(64)),
                proposed_sha256: None,
            },
        ],
        batch_guard: BatchGuard::None,
        is_noop: false,
    };
    state.apply_worker_event(WorkerEvent::SkillsPrepared {
        action: SkillsAction::Update,
        options: SkillsOptions {
            project: PathBuf::from("C:\\Projects\\Beta"),
            binding: Some("host-platform".into()),
            provider: Some("agent-a".into()),
            plugins_dir: None,
            installation_dir: None,
        },
        for_confirm: true,
        result: Ok(sample_preview.clone()),
    });
    assert!(state.projects.pending_confirm.is_some());
    assert!(state.projects.selected_preview.is_none());
    run_headless_frame(&ctx, &mut state);
    state.apply_worker_event(WorkerEvent::SkillsPrepared {
        action: SkillsAction::Plan,
        options: SkillsOptions {
            project: PathBuf::from("C:\\Projects\\Beta"),
            binding: Some("host-platform".into()),
            provider: Some("agent-a".into()),
            plugins_dir: None,
            installation_dir: None,
        },
        for_confirm: false,
        result: Ok(sample_preview),
    });
    assert!(state.projects.pending_confirm.is_none());
    assert!(state.projects.selected_preview.is_some());
    run_headless_frame(&ctx, &mut state);
    state.projects.selected_preview = None;

    // 4. Settings tab across all 4 sub-sections (including schema_form + GuidedManual + plugins).
    state.settings.backend_schema = Some(SettingsSchemaReply {
        default_endpoint: Some("127.0.0.1:8080".parse().unwrap()),
        supports_local_desktop: true,
        desktop_preset: None,
        sections: vec![SettingsSection {
            id: "s1".into(),
            title: "Engine".into(),
            description: Some("Declarative fields".into()),
            fields: vec![
                SettingField {
                    key: "engine.threads".into(),
                    label: "Threads".into(),
                    help: None,
                    advanced: false,
                    required: false,
                    kind: FieldKind::Integer {
                        min: Some(1),
                        max: Some(64),
                        step: Some(1),
                        unit: None,
                    },
                    default_value: Some(SettingValue::Int(8)),
                    binds_to: None,
                },
                SettingField {
                    key: "engine.unified_kv".into(),
                    label: "Unified KV".into(),
                    help: None,
                    advanced: false,
                    required: true,
                    kind: FieldKind::Boolean,
                    default_value: Some(SettingValue::Bool(true)),
                    binds_to: Some(
                        modelrelay_plugin_sdk::settings::ProfileFieldBinding::UnifiedKvCache,
                    ),
                },
            ],
        }],
    });
    state.settings.discovered_plugins = vec![
        DiscoveredPlugin {
            id: "mock-backend".into(),
            display_name: Some("Mock Backend".into()),
            description: Some("Synthetic local inference backend for headless UI tests.".into()),
            author: Some("Example".into()),
            homepage: Some("https://example.org/mock-backend".into()),
            version: Some("0.1.0".into()),
            kind: Some("backend".into()),
            executable: Some("mock-backend.exe".into()),
            capabilities: vec![
                "inspect".into(),
                "validate".into(),
                "lifecycle".into(),
                "http_cancel".into(),
            ],
            manifest_sha256: Some("1".repeat(64)),
            executable_sha256: Some("2".repeat(64)),
            pinned_kind: Some("backend".into()),
            pinned_manifest_sha256: Some("1".repeat(64)),
            pinned_executable_sha256: Some("2".repeat(64)),
            status: PluginPinStatus::PinnedAndVerified,
            detail: None,
        },
        DiscoveredPlugin {
            id: "host-platform".into(),
            display_name: None,
            description: None,
            author: None,
            homepage: None,
            version: Some("0.1.0".into()),
            kind: Some("platform".into()),
            executable: Some("host-platform.exe".into()),
            capabilities: vec!["skill_binding".into(), "mcp_config".into()],
            manifest_sha256: Some("3".repeat(64)),
            executable_sha256: Some("4".repeat(64)),
            pinned_kind: Some("platform".into()),
            pinned_manifest_sha256: Some("3".repeat(64)),
            pinned_executable_sha256: Some("4".repeat(64)),
            status: PluginPinStatus::PinnedAndVerified,
            detail: None,
        },
    ];
    state.settings.integration_preview = Some(IntegrationPreview {
        plugin: "host-platform".into(),
        kind: "platform".into(),
        effective_target: ProviderTarget::Mcp,
        delivery: IntegrationDelivery::GuidedManual(McpDeliveryMode::GuidedManual {
            title: "Shared Host MCP".into(),
            steps: vec!["Open settings".into(), "Paste snippet".into()],
            command_args: vec!["C:\\ModelRelay\\modelrelay.exe".into(), "mcp".into()],
            snippet_json: Some("{\"command\":\"modelrelay.exe\"}".into()),
            cli_command: None,
            verify_hint: Some("Check status".into()),
        }),
        duplicate_mcp_advisory: None,
    });
    state.active_tab = Tab::Settings;
    for sec in [
        SettingsSectionTab::RelayProfiles,
        SettingsSectionTab::BackendDesktop,
        SettingsSectionTab::Integrations,
        SettingsSectionTab::PluginsPins,
        SettingsSectionTab::AppUpdates,
    ] {
        state.settings.section = sec;
        run_headless_frame(&ctx, &mut state);
    }

    // 5. Diagnostics tab with structured operator logs loaded.
    state.diagnostics.logs_result = Some(LogInspectResult {
        file: Some("logs/operator-20260101T000000Z-1.jsonl".into()),
        available_files: vec!["logs/operator-20260101T000000Z-1.jsonl".into()],
        total_parsed: 1,
        matched: 1,
        malformed_lines: 0,
        truncated_tail: false,
        entries: vec![LogRecord {
            schema: 1,
            ts: "2026-01-01T00:00:00.000Z".into(),
            level: LogLevel::Info,
            component: "operator".into(),
            event: "ready".into(),
            pid: 1,
            run_id: Some("run-99".into()),
            request_id: None,
            plugin_id: None,
            reason: None,
            detail: Some("listener active".into()),
            fields: BTreeMap::new(),
        }],
    });
    state.active_tab = Tab::Diagnostics;
    for sec in [
        DiagnosticsSectionTab::CaptureReport,
        DiagnosticsSectionTab::OperatorLogs,
    ] {
        state.diagnostics.section = sec;
        run_headless_frame(&ctx, &mut state);
    }

    // 6. Setup wizard across all 5 steps.
    let _ = state.handle_action(UiAction::OpenSetupWizard);
    state.apply_worker_event(WorkerEvent::StarterPresetsLoaded(Ok(vec![StarterPreset {
        id: "starter".into(),
        name: "Balanced Starter".into(),
        description: "Dual-role template".into(),
        profiles: vec![StarterProfileSpec {
            id: "default".into(),
            context: 32_768,
            max_parallel: 2,
            unified_kv_cache: true,
            switch_grace_ms: 5_000,
            settings: serde_json::Value::Object(Default::default()),
        }],
        routes: vec![StarterRouteSpec {
            id: "developer".into(),
            profile: "default".into(),
            input_limit: Some(24_576),
            output_cap: 8_192,
        }],
        roles: vec![StarterRoleSpec {
            id: "developer".into(),
            route: "developer".into(),
        }],
    }])));
    state.setup.mcp_owner = McpOwnerChoice::SharedPlatform("host-platform".into());
    for step in 1..=5 {
        state.setup.step = step;
        run_headless_frame(&ctx, &mut state);
    }
}

#[test]
fn unconfigured_snapshot_auto_opens_setup_wizard_and_allows_direct_config_apply() {
    let mut state = AppState::new(PathBuf::from("."), None, UiPrefs::default(), true);
    state.apply_worker_event(WorkerEvent::Snapshot {
        snapshot: RelaySnapshot::Unconfigured,
        finished_op: Some(modelrelay_ui::LifecycleOp::Refresh),
        notice: None,
        error: None,
    });
    assert!(state.setup.active);
    assert_eq!(state.setup.step, 1);
    assert_eq!(state.config_apply_mode(), ConfigApplyMode::DirectStopped);
}

#[test]
fn all_modals_render_cleanly_across_min_large_and_constrained_viewports() {
    let ctx = egui::Context::default();
    let mut state = AppState::new(PathBuf::from("."), None, UiPrefs::default(), true);
    state.snapshot = RelaySnapshot::Running(Box::new(sample_running_status(false)));
    state.pending = None;
    state.active_tab = Tab::Projects;

    let project_path = PathBuf::from(r"\\?\C:\Projects\Demo");
    let mut repo_settings = ProjectSettings::default();
    repo_settings.scope.protected.push("reference".into());
    repo_settings.scope.workspaces.push(WorkspaceRule {
        path: "build".into(),
        kind: "generated".into(),
        ops: vec!["create".into(), "modify".into(), "delete".into()],
        roles: vec!["developer".into()],
    });

    let loaded = LoadedProjectSettings {
        project: project_path.clone(),
        repo_file: project_path.join(".modelrelay/project.json"),
        repo_present: true,
        repo_sha256: Some("a".repeat(64)),
        repo: repo_settings.clone(),
        local_file: Some(PathBuf::from(r"C:\Install\project-state\demo\local.json")),
        local_present: false,
        local_sha256: None,
        local: ProjectSettings::default(),
        effective: repo_settings.clone(),
        detected_ignored_dirs: vec!["target".into(), "dist".into()],
        batch_guard: BatchGuard::None,
    };

    let plan = ProjectSettingsPlan {
        scope: SettingsScope::Repo,
        target_path: project_path.join(".modelrelay/project.json"),
        target_display: r"\\?\C:\Projects\Demo\.modelrelay\project.json".into(),
        current_exists: true,
        current_sha256: Some("a".repeat(64)),
        proposed_sha256: "b".repeat(64),
        proposal_hash: "c".repeat(64),
        changed: true,
        diff: SettingsDiff {
            added_protected: vec!["assets".into()],
            ..SettingsDiff::default()
        },
        proposed: repo_settings.clone(),
        effective: repo_settings,
        proposed_json: "{}".into(),
        batch_guard: BatchGuard::None,
        warnings: vec!["Sample warning".into()],
    };

    let run_at_viewport = |state: &mut AppState, width: f32, height: f32| {
        let dark = theme::apply_theme(&ctx, state.prefs.theme, state.os_dark);
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, height),
            )),
            ..egui::RawInput::default()
        };
        let _ = ctx.run(input, |c| {
            let _ = render_main_window(c, state, dark, &MockPicker);
        });
    };

    let viewports = [(840.0, 600.0), (1440.0, 900.0), (500.0, 400.0)];

    // 0. Add a Project modal — open, inline error retention, and clean handoff on Ok.
    state.projects.add_modal_open = true;
    state.projects.add_project_path = r"C:\Projects\NewRepo".into();
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.apply_worker_event(WorkerEvent::SkillsPrepared {
        action: SkillsAction::Plan,
        options: SkillsOptions {
            project: PathBuf::from(r"C:\Projects\NewRepo"),
            binding: None,
            provider: None,
            plugins_dir: None,
            installation_dir: None,
        },
        for_confirm: false,
        result: Err("Not a Git repository.".into()),
    });
    assert!(state.projects.add_modal_open);
    assert!(!state.projects.add_busy);
    assert_eq!(
        state.projects.add_error.as_deref(),
        Some("Not a Git repository.")
    );
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.apply_worker_event(WorkerEvent::SkillsPrepared {
        action: SkillsAction::Plan,
        options: SkillsOptions {
            project: PathBuf::from(r"C:\Projects\NewRepo"),
            binding: None,
            provider: None,
            plugins_dir: None,
            installation_dir: None,
        },
        for_confirm: false,
        result: Ok(SkillsPreview {
            project: PathBuf::from(r"C:\Projects\NewRepo"),
            skills_dir_rel: ".agent/skills".into(),
            skills_dir_path: PathBuf::from(r"C:\Projects\NewRepo\.agent\skills"),
            available_version: "0.1.0",
            available_binding: Some("host-platform".into()),
            available_manifest: Some("b".repeat(64)),
            installed_version: None,
            installed_binding: None,
            installed_manifest: None,
            transaction: 0,
            reversible: false,
            targets: vec![],
            batch_guard: BatchGuard::None,
            is_noop: false,
        }),
    });
    assert!(!state.projects.add_modal_open);
    assert!(state.projects.add_error.is_none());
    assert!(state.projects.selected_preview.is_some());
    state.projects.selected_preview = None;

    // 1. Project Settings modal — edit mode & review mode.
    state.apply_worker_event(WorkerEvent::ProjectSettingsLoaded {
        preferred_scope: Some(SettingsScope::Repo),
        result: Ok(loaded),
    });
    assert!(state.projects.settings_editor.is_some());
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    if let Some(ref mut ed) = state.projects.settings_editor {
        ed.reviewing = true;
        ed.pending_plan = Some(plan);
    }
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.projects.settings_editor = None;

    // 2. Forget-project modal.
    state.projects.pending_forget = Some(ManagedProjectSummary {
        project: project_path.clone(),
        state_dir: PathBuf::from(r"C:\Install\skill-state\demo"),
        installed_version: Some("0.1.0".into()),
        binding: Some("host-platform".into()),
        provider: Some("agent-a".into()),
        skills_dir: Some(".agent/skills".into()),
        manifest_sha256: Some("a".repeat(64)),
        transaction: 1,
        reversible: true,
        drift_state: SkillDriftState::UpToDate,
        batch_guard: BatchGuard::None,
    });
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.projects.pending_forget = None;

    // 3. Skills Plan Preview & Confirm modal with many rows to exercise scrolling.
    let targets: Vec<SkillsTargetRow> = (0..12)
        .map(|i| SkillsTargetRow {
            role: if i % 2 == 0 { "architect" } else { "developer" },
            status: "managed",
            change: "update",
            current_sha256: Some("a".repeat(64)),
            recorded_sha256: Some("a".repeat(64)),
            proposed_sha256: Some("b".repeat(64)),
        })
        .collect();
    state.projects.selected_preview = Some(SkillsPreview {
        project: project_path,
        skills_dir_rel: ".agent/skills".into(),
        skills_dir_path: PathBuf::from(r"C:\Projects\Demo\.agent\skills"),
        available_version: "0.1.0",
        available_binding: Some("host-platform".into()),
        available_manifest: Some("b".repeat(64)),
        installed_version: Some("0.0.9".into()),
        installed_binding: Some("host-platform".into()),
        installed_manifest: Some("a".repeat(64)),
        transaction: 1,
        reversible: true,
        targets,
        batch_guard: BatchGuard::None,
        is_noop: false,
    });
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.projects.selected_preview = None;

    // 4. Settings — Validate & Review modal (computing, validation error, diff, and apply error).
    state.active_tab = Tab::Settings;
    state.settings.section = SettingsSectionTab::RelayProfiles;
    state.settings.dirty = true;
    state.settings.review_open = true;
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.apply_worker_event(WorkerEvent::ConfigPlanned {
        for_setup: false,
        result: Err("backend endpoint must be a valid IP:port SocketAddr".into()),
    });
    assert!(state.settings.review_open);
    assert!(state.settings.pending_plan.is_none());
    assert!(state.settings.review_error.is_some());
    assert!(state.settings.config_msg.is_none());
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.apply_worker_event(WorkerEvent::ConfigPlanned {
        for_setup: false,
        result: Ok(ConfigPlan {
            previous_relay: Some(Document {
                text: "{\n  \"schema\": 1,\n  \"routes\": [{\"id\": \"dev\", \"output_cap\": 8192}]\n}\n"
                    .into(),
                sha256: "1".repeat(64),
            }),
            previous_pins: Some(Document {
                text: "{\n  \"allow_remote_backend\": false\n}\n".into(),
                sha256: "2".repeat(64),
            }),
            proposed_relay: Document {
                text: "{\n  \"schema\": 1,\n  \"routes\": [{\"id\": \"dev\", \"output_cap\": 24576}]\n}\n"
                    .into(),
                sha256: "3".repeat(64),
            },
            proposed_pins: Document {
                text: "{\n  \"allow_remote_backend\": true\n}\n".into(),
                sha256: "4".repeat(64),
            },
            is_noop: false,
        }),
    });
    assert!(state.settings.review_open);
    assert!(state.settings.review_error.is_none());
    assert!(state.settings.pending_plan.is_some());
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.apply_worker_event(WorkerEvent::ConfigApplied {
        for_setup: false,
        result: Err("relay became busy before apply".into()),
    });
    assert!(state.settings.review_open);
    assert!(state.settings.review_error.is_some());
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.settings.review_open = false;
    state.settings.pending_plan = None;
    state.settings.review_error = None;

    // 5. Settings — Config Rollback confirmation modal (including error retention in modal).
    state.settings.can_rollback = true;
    state.settings.pending_rollback_confirm = true;
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.apply_worker_event(WorkerEvent::ConfigRolledBack(Err("backup missing".into())));
    assert!(state.settings.pending_rollback_confirm);
    assert!(state.settings.rollback_error.is_some());
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.settings.pending_rollback_confirm = false;
    state.settings.rollback_error = None;

    // 6. Settings — Integration ManagedFile diff + confirm modal (with duplicate MCP advisory).
    state.settings.section = SettingsSectionTab::Integrations;
    state.apply_worker_event(WorkerEvent::IntegrationPrepared {
        action: ProviderAction::Update,
        options: ProviderOptions {
            plugin: "agent-a".into(),
            target: ProviderTarget::All,
            config: None,
            relay_url: "http://127.0.0.1:1236/v1".into(),
            mcp_role: None,
            plugins_dir: None,
            installation_dir: None,
            modelrelay_exe: None,
        },
        for_confirm: true,
        for_setup: false,
        result: Ok(IntegrationPreview {
            plugin: "agent-a".into(),
            kind: "provider".into(),
            effective_target: ProviderTarget::All,
            delivery: IntegrationDelivery::ManagedFile {
                config_path: PathBuf::from(r"\\?\C:\Users\demo\.agent\config.json"),
                owned: true,
                transaction: 3,
                reversible: true,
                managed_keys: vec!["provider.modelrelay".into()],
                routes: vec![ProviderRouteSpec {
                    id: "developer".into(),
                    context: 131_072,
                    input_limit: Some(106_496),
                    output_cap: 24_576,
                }],
                current_sha256: Some("a".repeat(64)),
                proposed_sha256: Some("b".repeat(64)),
                current_json: Some("{\n  \"output\": 8192\n}\n".into()),
                proposed_json: Some("{\n  \"output\": 24576\n}\n".into()),
                is_noop: false,
            },
            duplicate_mcp_advisory: Some(DuplicateMcpAdvisory {
                platform_plugin: "host-platform".into(),
                message: "Shared host already exposes MCP.".into(),
            }),
        }),
    });
    assert!(state.settings.pending_integration_confirm.is_some());
    assert!(state.settings.integration_preview.is_none());
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.settings.pending_integration_confirm = None;

    // 7. Settings — Plugin Pin Approve & Revoke confirmation modals (rich metadata + fallback).
    state.settings.section = SettingsSectionTab::PluginsPins;
    state.settings.discovered_plugins = vec![
        DiscoveredPlugin {
            id: "mock-backend".into(),
            display_name: Some("Mock Backend".into()),
            description: Some("Local synthetic engine for verification.".into()),
            author: Some("ModelRelay".into()),
            homepage: Some("https://example.org/mock-backend".into()),
            version: Some("0.1.0".into()),
            kind: Some("backend".into()),
            executable: Some("mock-backend.exe".into()),
            capabilities: vec![
                "inspect".into(),
                "validate".into(),
                "lifecycle".into(),
                "http_cancel".into(),
            ],
            manifest_sha256: Some("1".repeat(64)),
            executable_sha256: Some("2".repeat(64)),
            pinned_kind: None,
            pinned_manifest_sha256: None,
            pinned_executable_sha256: None,
            status: PluginPinStatus::Unpinned,
            detail: None,
        },
        DiscoveredPlugin {
            id: "legacy-plugin".into(),
            display_name: None,
            description: None,
            author: None,
            homepage: None,
            version: Some("0.1.0".into()),
            kind: Some("provider".into()),
            executable: Some("legacy.exe".into()),
            capabilities: vec!["provider".into(), "custom_ext".into()],
            manifest_sha256: Some("5".repeat(64)),
            executable_sha256: Some("6".repeat(64)),
            pinned_kind: Some("provider".into()),
            pinned_manifest_sha256: Some("5".repeat(64)),
            pinned_executable_sha256: Some("6".repeat(64)),
            status: PluginPinStatus::PinnedAndVerified,
            detail: None,
        },
    ];
    for is_pin in [true, false] {
        state.settings.pending_pin_confirm = Some(("mock-backend".into(), is_pin));
        for (w, h) in viewports {
            run_at_viewport(&mut state, w, h);
        }
    }
    state.settings.pending_pin_confirm = None;

    // 8. Setup Wizard Step 3 — Guided Manual instructions modal.
    state.setup.active = true;
    state.setup.step = 3;
    state.setup.step3_preview = Some(IntegrationPreview {
        plugin: "host-platform".into(),
        kind: "platform".into(),
        effective_target: ProviderTarget::Mcp,
        delivery: IntegrationDelivery::GuidedManual(McpDeliveryMode::GuidedManual {
            title: "Shared Host MCP".into(),
            steps: vec!["Open settings".into(), "Paste snippet".into()],
            command_args: vec!["C:\\ModelRelay\\modelrelay.exe".into(), "mcp".into()],
            snippet_json: Some("{\"command\":\"modelrelay.exe\"}".into()),
            cli_command: Some("host-cli mcp add modelrelay".into()),
            verify_hint: Some("Check status".into()),
        }),
        duplicate_mcp_advisory: None,
    });
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
}

#[test]
fn login_companion_auto_start_triggers_once_only_when_stopped_or_recoverable() {
    use modelrelay_ui::{LifecycleOp, UiPrefs, WorkerCommand};

    // 1. Stopped -> triggers StartAfterDelay once, and does not retry on failure.
    let mut stopped_state =
        AppState::new(PathBuf::from("."), Some(1238), UiPrefs::default(), true).with_login_start(7);
    let cmds = stopped_state.apply_worker_event(WorkerEvent::Snapshot {
        snapshot: RelaySnapshot::Stopped,
        finished_op: Some(LifecycleOp::Refresh),
        notice: None,
        error: None,
    });
    assert_eq!(cmds.len(), 1);
    assert!(matches!(
        cmds[0],
        WorkerCommand::StartAfterDelay {
            port: 1238,
            delay_secs: 7
        }
    ));
    assert_eq!(stopped_state.pending, Some(LifecycleOp::Start));

    // Subsequent start failure surfaces error and never retries on later Refresh ticks.
    let after_fail = stopped_state.apply_worker_event(WorkerEvent::Snapshot {
        snapshot: RelaySnapshot::Stopped,
        finished_op: Some(LifecycleOp::Start),
        notice: None,
        error: Some("Login start failed: port busy".into()),
    });
    assert!(after_fail.is_empty());
    assert!(stopped_state.last_error.is_some());
    let after_refresh = stopped_state.apply_worker_event(WorkerEvent::Snapshot {
        snapshot: RelaySnapshot::Stopped,
        finished_op: Some(LifecycleOp::Refresh),
        notice: None,
        error: None,
    });
    assert!(after_refresh.is_empty());

    // 2. RecoveryRequired -> triggers StartAfterDelay once (uses existing fail-closed recovery).
    let mut rec_state =
        AppState::new(PathBuf::from("."), None, UiPrefs::default(), true).with_login_start(0);
    let rec_cmds = rec_state.apply_worker_event(WorkerEvent::Snapshot {
        snapshot: RelaySnapshot::RecoveryRequired,
        finished_op: Some(LifecycleOp::Refresh),
        notice: None,
        error: None,
    });
    assert_eq!(rec_cmds.len(), 1);
    assert!(matches!(
        rec_cmds[0],
        WorkerCommand::StartAfterDelay {
            port: 1236,
            delay_secs: 0
        }
    ));

    // 3. Running / Unconfigured / Unknown -> does NOT auto-start.
    for snap in [
        RelaySnapshot::Running(Box::new(sample_running_status(false))),
        RelaySnapshot::Unconfigured,
        RelaySnapshot::Unknown(modelrelay_core::Error::Busy),
    ] {
        let mut s =
            AppState::new(PathBuf::from("."), None, UiPrefs::default(), true).with_login_start(0);
        let c = s.apply_worker_event(WorkerEvent::Snapshot {
            snapshot: snap,
            finished_op: Some(LifecycleOp::Refresh),
            notice: None,
            error: None,
        });
        assert!(c.is_empty());
        assert!(s.pending.is_none());
    }
}

#[test]
fn login_companion_settings_card_and_modal_render_across_states() {
    use modelrelay_ops::autostart::{
        Action as AutostartAction, AutostartPreview, AutostartSpec, AutostartStatusKind,
        Options as AutostartOptions, OsApprovalState,
    };
    use modelrelay_ui::UiPrefs;

    let mut state = AppState::new(PathBuf::from("."), None, UiPrefs::default(), true);
    state.active_tab = Tab::Settings;
    state.settings.section = SettingsSectionTab::AppUpdates;
    state.main_visible = true;

    let ctx = egui::Context::default();
    let sample_spec = AutostartSpec {
        exe: PathBuf::from(r"C:\ModelRelay\modelrelay-tray.exe"),
        start_relay: true,
        port: Some(1238),
        delay_secs: 5,
    };

    for (status, approval, advisory) in [
        (
            AutostartStatusKind::NotInstalled,
            OsApprovalState::Enabled,
            None,
        ),
        (
            AutostartStatusKind::Installed,
            OsApprovalState::Enabled,
            None,
        ),
        (
            AutostartStatusKind::Installed,
            OsApprovalState::DisabledByOs,
            Some("Disabled in Windows Startup Apps.".to_owned()),
        ),
        (
            AutostartStatusKind::RemovedExternally,
            OsApprovalState::Enabled,
            Some("Removed externally.".to_owned()),
        ),
        (
            AutostartStatusKind::ConflictExternal,
            OsApprovalState::Enabled,
            Some("External entry conflict.".to_owned()),
        ),
        (
            AutostartStatusKind::UnsupportedPlatform,
            OsApprovalState::Unknown,
            Some("Unsupported OS.".to_owned()),
        ),
    ] {
        state.settings.autostart.synced_from_os = false;
        state.apply_worker_event(WorkerEvent::AutostartStatusLoaded(Ok(AutostartPreview {
            platform: "windows-run-key".into(),
            target: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ModelRelay".into(),
            status,
            approval,
            owned: matches!(
                status,
                AutostartStatusKind::Installed | AutostartStatusKind::RemovedExternally
            ),
            transaction: 2,
            reversible: true,
            target_exe_exists: true,
            current_spec: (status == AutostartStatusKind::Installed).then(|| sample_spec.clone()),
            proposed_spec: None,
            current_entry: (status == AutostartStatusKind::Installed)
                .then(|| r#""C:\ModelRelay\modelrelay-tray.exe" --login --start-relay"#.into()),
            proposed_entry: None,
            current_sha256: (status == AutostartStatusKind::Installed).then(|| "a".repeat(64)),
            proposed_sha256: None,
            is_noop: true,
            advisory,
        })));
        run_headless_frame(&ctx, &mut state);
    }

    // Confirm modal across constrained and large viewports.
    state.apply_worker_event(WorkerEvent::AutostartPrepared {
        action: AutostartAction::Install,
        options: AutostartOptions::default(),
        for_confirm: true,
        result: Ok(AutostartPreview {
            platform: "windows-run-key".into(),
            target: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\ModelRelay".into(),
            status: AutostartStatusKind::NotInstalled,
            approval: OsApprovalState::Enabled,
            owned: false,
            transaction: 0,
            reversible: false,
            target_exe_exists: true,
            current_spec: None,
            proposed_spec: Some(sample_spec),
            current_entry: None,
            proposed_entry: Some(
                r#""C:\ModelRelay\modelrelay-tray.exe" --login --start-relay --port 1238 --delay 5"#
                    .into(),
            ),
            current_sha256: None,
            proposed_sha256: Some("b".repeat(64)),
            is_noop: false,
            advisory: None,
        }),
    });
    assert!(state.settings.autostart.pending_confirm.is_some());
    run_headless_frame(&ctx, &mut state);
}

#[test]
fn benchmarks_tab_renders_all_subtabs_live_progress_and_promote_preview() {
    use modelrelay_bench::{
        BackendDiscovery, BenchMode, BenchPlan, BenchSpec, CandidateStatus, CandidateSummary,
        EngineMode, EnvironmentDiscovery, PlannedCandidate, PreflightCheck, PreflightReport,
        RunIndexEntry, RunProgress, RunSummary, SpillPolicy, WorkloadSuite,
        compare::{CandidateDiff, CompareReport, MetricDelta},
        monitor::HardwareAgg,
    };

    let ctx = egui::Context::default();
    let mut state = AppState::new(
        PathBuf::from("C:\\BenchInstall"),
        Some(1236),
        UiPrefs::default(),
        true,
    );
    state.snapshot = RelaySnapshot::Stopped;
    state.pending = None;
    state.active_tab = Tab::Benchmarks;

    let run_at_viewport = |state: &mut AppState, width: f32, height: f32| {
        let dark = theme::apply_theme(&ctx, state.prefs.theme, state.os_dark);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(width, height),
            )),
            ..Default::default()
        };
        for _ in 0..2 {
            let _ = ctx.run(raw.clone(), |ctx| {
                let _ = render_main_window(ctx, state, dark, &MockPicker);
            });
        }
    };

    let viewports = [
        (720.0, 520.0),
        (960.0, 680.0),
        (1280.0, 860.0),
        (640.0, 420.0),
    ];

    let sample_host = serde_json::from_value(serde_json::json!({
        "os": "windows",
        "arch": "x86_64",
        "cpu_logical_cores": 16,
        "ram_total_bytes": 68_719_476_736_u64,
        "gpu_index": 0,
        "gpu_name": "Mock Accelerator",
        "gpu_driver": "560.00",
        "gpu_vram_total_bytes": 25_769_803_776_u64
    }))
    .expect("host info");

    // Populate discovery, plan preview, and live progress on Run & Sweep.
    state.apply_worker_event(WorkerEvent::BenchmarksDataLoaded {
        discovery: Ok(EnvironmentDiscovery {
            host: sample_host,
            configured_profiles: vec!["developer".into(), "reviewer".into()],
            backends: vec![BackendDiscovery {
                id: "mock-backend".into(),
                display_name: Some("Mock Backend".into()),
                description: Some("Synthetic benchmark backend.".into()),
                author: Some("ModelRelay".into()),
                homepage: None,
                version: "0.1.0".into(),
                capabilities: vec!["lifecycle".into(), "raw_engine_benchmark".into()],
                supports_raw_engine: true,
                settings_schema: None,
                raw_engine: Some(modelrelay_plugin_sdk::backend::RawEngineDiscoverReply {
                    runtimes: vec![modelrelay_plugin_sdk::backend::RawEngineRuntimeInfo {
                        id: "rt-1".into(),
                        version: "1.0.0".into(),
                        variant: "gpu".into(),
                        build: "1".into(),
                        exe_sha256: "a".repeat(64),
                        exact_token_eval: true,
                    }],
                    models: vec![modelrelay_plugin_sdk::backend::RawEngineModelInfo {
                        id: "local-model-a".into(),
                        display_name: "local-model-a".into(),
                        primary_path: "local-model-a.gguf".into(),
                        shard_count: 1,
                        total_bytes: 8 * 1024 * 1024 * 1024,
                        mmproj_path: None,
                        model_sha256_prefix: None,
                    }],
                    sweepable_keys: vec!["engine.flag".into()],
                }),
            }],
        }),
        runs: Ok(vec![
            RunIndexEntry {
                run_id: "20261228T120000Z-sweep-a".into(),
                path: PathBuf::from("benchmarks/20261228T120000Z-sweep-a"),
                created_unix_s: 1_766_923_200,
                mode: BenchMode::Sweep,
                engine: EngineMode::RawEngine,
                completed: true,
                cancelled: false,
                candidate_count: 2,
                baseline_names: vec!["default".into()],
            },
            RunIndexEntry {
                run_id: "20261228T130000Z-sweep-b".into(),
                path: PathBuf::from("benchmarks/20261228T130000Z-sweep-b"),
                created_unix_s: 1_766_926_800,
                mode: BenchMode::Sweep,
                engine: EngineMode::RawEngine,
                completed: true,
                cancelled: false,
                candidate_count: 2,
                baseline_names: Vec::new(),
            },
        ]),
    });
    state.benchmarks.mode = BenchMode::Sweep;
    state.benchmarks.engine = EngineMode::RawEngine;
    state.benchmarks.notice = Some((true, "Baseline 'default' saved.".into()));
    state.apply_worker_event(WorkerEvent::BenchmarkPlanned(Ok(
        modelrelay_ui::state::BenchmarkPreviewState {
            spec: BenchSpec::default(),
            plan: BenchPlan {
                schema: 1,
                plan_sha256: "a".repeat(64),
                mode: BenchMode::Sweep,
                engine: EngineMode::RawEngine,
                suite: WorkloadSuite::Quick,
                rounds: 1,
                output_tokens: 256,
                prefill_sizes: vec![4096, 16384],
                spill_policy: SpillPolicy::default(),
                candidates: vec![PlannedCandidate {
                    id: "c1".into(),
                    label: "developer-ctx131072-p2".into(),
                    base_profile: Some("developer".into()),
                    backend_id: "local".into(),
                    runtime_id: Some("rt-1".into()),
                    model: "local-model-a".into(),
                    context: 131_072,
                    max_parallel: 2,
                    unified_kv_cache: true,
                    settings: serde_json::json!({}),
                    overrides: BTreeMap::new(),
                }],
                estimated_trials: 4,
            },
            preflight: PreflightReport {
                ok: true,
                checks: vec![PreflightCheck {
                    name: "relay_stopped".into(),
                    ok: true,
                    detail: "Relay is stopped and exclusive hardware access is verified.".into(),
                }],
            },
        },
    )));
    assert!(state.benchmarks.plan_modal_open);
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }

    state.apply_worker_event(WorkerEvent::BenchmarkProgress(RunProgress {
        run_id: "sweep-1".into(),
        stage: "quick_16k".into(),
        candidate_index: 1,
        candidate_total: 2,
        candidate_label: "dev-128k-p2".into(),
        completed_trials: 2,
        estimated_trials: 6,
        load_pct: Some(100),
        vram_used_mib: Some(21_000.0),
        vram_total_mib: Some(24_564.0),
        gpu_pct: Some(98),
    }));
    assert!(state.benchmarks.running);
    assert!(!state.benchmarks.plan_modal_open);
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }

    // History & Compare with Run Detail modal, A/B comparison, and handoff to Promote modal.
    state.benchmarks.running = false;
    state.benchmarks.section = modelrelay_ui::state::BenchmarksSectionTab::HistoryCompare;
    state.benchmarks.selected_run_id = Some("20261228T120000Z-sweep-a".into());
    state.apply_worker_event(WorkerEvent::BenchmarkSummaryLoaded(Ok(RunSummary {
        schema: 1,
        run_id: "20261228T120000Z-sweep-a".into(),
        relay_version: "0.1.0".into(),
        created_unix_s: 1_766_923_200,
        mode: BenchMode::Sweep,
        engine: EngineMode::RawEngine,
        suite: WorkloadSuite::Quick,
        plan_sha256: "a".repeat(64),
        completed: true,
        cancelled: false,
        duration_s: 90.0,
        host: state
            .benchmarks
            .discovery
            .as_ref()
            .expect("discovery")
            .host
            .clone(),
        candidates: vec![CandidateSummary {
            id: "c1".into(),
            label: "developer-ctx131072-p2".into(),
            status: CandidateStatus::Pass,
            status_reasons: Vec::new(),
            base_profile: Some("developer".into()),
            backend_id: "local".into(),
            runtime_id: Some("rt-1".into()),
            model: "local-model-a".into(),
            context: 131_072,
            max_parallel: 2,
            unified_kv_cache: true,
            settings: serde_json::json!({}),
            trials_completed: 2,
            trials_failed: 0,
            load_ms: Some(4_200),
            median_ttft_ms: Some(320.0),
            median_prefill_tps: Some(2_450.0),
            median_decode_tps: Some(74.2),
            median_output_per_wall_s: Some(62.8),
            median_switch_ms: None,
            hardware: HardwareAgg {
                min_free_vram_mib: Some(2_400.0),
                peak_vram_mib: Some(22_164.0),
                ..HardwareAgg::default()
            },
            verified_modules: Vec::new(),
            rank_score: Some(0.95),
        }],
        agentic: None,
    })));
    assert!(state.benchmarks.detail_modal_open);
    state.benchmarks.compare_baseline = "20261228T120000Z-sweep-a".into();
    state.benchmarks.compare_candidate = "20261228T130000Z-sweep-b".into();
    let delta = |b: f64, c: f64, pct: f64| MetricDelta {
        baseline: Some(b),
        candidate: Some(c),
        delta: Some(c - b),
        delta_pct: Some(pct),
    };
    state.benchmarks.compare_report = Some(CompareReport {
        baseline_run_id: "20261228T120000Z-sweep-a".into(),
        candidate_run_id: "20261228T130000Z-sweep-b".into(),
        regression_tolerance_pct: Some(5.0),
        passed: true,
        regressions: Vec::new(),
        agentic: None,
        candidates: vec![CandidateDiff {
            label: "developer-ctx131072-p2".into(),
            load_s: delta(4.2, 3.9, -7.1),
            ttft_ms: delta(320.0, 300.0, -6.2),
            prefill_tps: delta(2_450.0, 2_600.0, 6.1),
            decode_tps: delta(74.2, 76.0, 2.4),
            output_per_wall_s: delta(62.8, 64.5, 2.7),
            peak_vram_mib: delta(22_164.0, 21_900.0, -1.2),
            free_vram_mib: delta(2_400.0, 2_664.0, 11.0),
            regressions: Vec::new(),
        }],
    });
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
    state.apply_worker_event(WorkerEvent::BenchmarkPromotePlanned(Ok(
        modelrelay_ui::state::BenchmarkPromotePreviewState {
            run_id: "20261228T120000Z-sweep-a".into(),
            candidate_label: "developer-ctx131072-p2".into(),
            target_profile: "developer".into(),
            diff_summary: vec!["profile `developer` context: 65536 -> 131072".into()],
            previous_relay_json: Some("{\n  \"context\": 65536\n}\n".into()),
            proposed_relay_json: Some("{\n  \"context\": 131072\n}\n".into()),
            advisories: Vec::new(),
            is_noop: false,
            options: modelrelay_bench::PromoteOptions {
                target_profile: "developer".into(),
                ..modelrelay_bench::PromoteOptions::default()
            },
        },
    )));
    assert!(!state.benchmarks.detail_modal_open);
    assert!(state.benchmarks.promote_preview.is_some());
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }

    // Dismiss Promote modal and verify Agentic sub-tab renders cleanly across viewports.
    state.benchmarks.promote_preview = None;
    state.benchmarks.section = modelrelay_ui::state::BenchmarksSectionTab::Agentic;
    state.benchmarks.agentic_suite_path = "benchmarks/taskboard".into();
    for (w, h) in viewports {
        run_at_viewport(&mut state, w, h);
    }
}

#[test]
fn overview_telemetry_status_strip_feed_and_doctor_modal_render_cleanly() {
    use modelrelay_core::{
        hardware::{HostInfo, Sample},
        logging::{LogLevel, LogRecord},
    };
    use modelrelay_ops::doctor::{DoctorCheck, DoctorReport, DoctorSeverity};

    let ctx = egui::Context::default();
    let mut state = AppState::new(
        PathBuf::from(r"C:\OverviewTest"),
        Some(1236),
        UiPrefs::default(),
        true,
    );
    state.snapshot = RelaySnapshot::Stopped;
    state.pending = None;
    state.active_tab = Tab::Overview;

    state.apply_worker_event(WorkerEvent::OverviewExtrasLoaded {
        host: HostInfo {
            os: "windows".into(),
            arch: "x86_64".into(),
            cpu_logical_cores: Some(16),
            ram_total_bytes: Some(64 * 1024 * 1024 * 1024),
            gpu_index: Some(0),
            gpu_name: Some("Mock GPU 24G".into()),
            gpu_driver: Some("560.00".into()),
            gpu_vram_total_bytes: Some(24 * 1024 * 1024 * 1024),
        },
        sample: Sample {
            gpu_pct: Some(14),
            gpu_memory_used_bytes: Some(23 * 1024 * 1024 * 1024 + 512 * 1024 * 1024),
            gpu_memory_total_bytes: Some(24 * 1024 * 1024 * 1024),
            temperature_c: Some(58),
            power_mw: Some(95_000),
            ram_total_bytes: Some(64 * 1024 * 1024 * 1024),
            ram_available_bytes: Some(40 * 1024 * 1024 * 1024),
            ..Sample::default()
        },
        recent_logs: vec![LogRecord {
            schema: 1,
            ts: "2026-12-28T22:00:00Z".into(),
            level: LogLevel::Info,
            component: "operator".into(),
            event: "ready".into(),
            pid: 1234,
            run_id: Some("run-1".into()),
            request_id: None,
            plugin_id: None,
            reason: None,
            detail: Some("loopback listener ready".into()),
            fields: Default::default(),
        }],
        integration_statuses: vec![(
            "sample-provider".into(),
            "Sample Provider".into(),
            "Managed".into(),
        )],
    });

    state.apply_worker_event(WorkerEvent::DoctorFinished {
        ok: true,
        message: "All 6 health checks passed for port 1236.".into(),
        report: DoctorReport {
            overall_ok: true,
            port: 1236,
            relay_running: false,
            headline: "All 6 health checks passed for port 1236.".into(),
            checks: vec![
                DoctorCheck {
                    name: "Relay Configuration".into(),
                    status: DoctorSeverity::Pass,
                    summary: "1 model(s), 2 profile(s), 2 route(s)".into(),
                    detail: Some("relay.json SHA-256: abcdef0123456789…".into()),
                    remediation: None,
                },
                DoctorCheck {
                    name: "Desktop Auto-Start Policy".into(),
                    status: DoctorSeverity::Pass,
                    summary: "Verified via Windows Authenticode signature".into(),
                    detail: None,
                    remediation: None,
                },
            ],
        },
    });
    assert!(state.doctor_modal_open);
    run_headless_frame(&ctx, &mut state);

    // Jump actions from Overview status tiles switch tabs/sections cleanly.
    let _ = state.handle_action(UiAction::OpenSettingsSection(
        modelrelay_ui::state::SettingsSectionTab::PluginsPins,
    ));
    assert_eq!(state.active_tab, Tab::Settings);
    assert_eq!(
        state.settings.section,
        modelrelay_ui::state::SettingsSectionTab::PluginsPins
    );
    let _ = state.handle_action(UiAction::OpenDiagnosticsSection(
        modelrelay_ui::state::DiagnosticsSectionTab::OperatorLogs,
    ));
    assert_eq!(state.active_tab, Tab::Diagnostics);
    assert_eq!(
        state.diagnostics.section,
        modelrelay_ui::state::DiagnosticsSectionTab::OperatorLogs
    );
}

#[test]
fn setup_wizard_chrome_hardware_presets_overwrite_guard_and_benchmarks_handoff() {
    use modelrelay_core::{DesktopVerifyMode, hardware::HostInfo};
    use modelrelay_ops::{config_mgr::ConfigPlan, fs_safe::Document};
    use modelrelay_plugin_sdk::backend::{
        DiscoveredModel, StarterPreset, StarterProfileSpec, StarterRoleSpec, StarterRouteSpec,
    };

    let ctx = egui::Context::default();
    let mut state = AppState::new(
        PathBuf::from(r"C:\SetupTest"),
        Some(1236),
        UiPrefs::default(),
        true,
    );
    state.snapshot = RelaySnapshot::Stopped;
    state.pending = None;
    state.host_info = Some(HostInfo {
        os: "windows".into(),
        arch: "x86_64".into(),
        cpu_logical_cores: Some(16),
        ram_total_bytes: Some(64 * 1024 * 1024 * 1024),
        gpu_index: Some(0),
        gpu_name: Some("Mock GPU 24G".into()),
        gpu_driver: Some("560.00".into()),
        gpu_vram_total_bytes: Some(24 * 1024 * 1024 * 1024),
    });

    let _ = state.handle_action(UiAction::OpenSetupWizard);
    assert!(state.setup.active);
    state.setup.desktop_enabled = true;
    state.setup.desktop_verify = DesktopVerifyMode::Authenticode;
    state.setup.endpoint_text = "127.0.0.1:1234".into();
    state.setup.backend_plugin = "mock-backend".into();
    run_headless_frame(&ctx, &mut state);

    // Step 2: 3 hardware-tier presets auto-pick high-vram-dual on 24 GiB GPU.
    let mk_preset = |id: &str, name: &str| StarterPreset {
        id: id.into(),
        name: name.into(),
        description: "Sample hardware tier.".into(),
        profiles: vec![StarterProfileSpec {
            id: "default".into(),
            context: 32768,
            max_parallel: 1,
            unified_kv_cache: false,
            switch_grace_ms: 0,
            settings: serde_json::json!({}),
        }],
        routes: vec![StarterRouteSpec {
            id: "developer".into(),
            profile: "default".into(),
            input_limit: None,
            output_cap: 8192,
        }],
        roles: vec![StarterRoleSpec {
            id: "developer".into(),
            route: "developer".into(),
        }],
    };
    state.apply_worker_event(WorkerEvent::StarterPresetsLoaded(Ok(vec![
        mk_preset("standard-single", "Standard Single"),
        mk_preset("balanced-dual", "Balanced Dual"),
        mk_preset("high-vram-dual", "High-VRAM Dual"),
    ])));
    assert_eq!(state.setup.selected_preset, 2);

    // Step 2 compact discovery layout (empty, offline unreachable with opt-in launch, and populated).
    state.setup.step = 2;
    state.setup.desktop_image = r"C:\Apps\Backend\backend.exe".into();
    run_headless_frame(&ctx, &mut state);

    state.setup.discovery_busy = true;
    state.apply_worker_event(WorkerEvent::ModelsDiscovered {
        for_setup: true,
        result: Err("discover_models failed (Disconnected): catalog connection failed".into()),
        unreachable: true,
    });
    assert!(!state.setup.discovery_busy);
    assert!(state.setup.discovery_unreachable);
    run_headless_frame(&ctx, &mut state);

    state.apply_worker_event(WorkerEvent::ModelsDiscovered {
        for_setup: true,
        result: Ok(vec![DiscoveredModel {
            key: "sample-model-32b".into(),
            display_name: "Sample Model 32B".into(),
            kind: "llm".into(),
            size_bytes: Some(18_000_000_000),
        }]),
        unreachable: false,
    });
    assert!(!state.setup.discovery_unreachable);
    assert_eq!(state.setup.model_key, "sample-model-32b");
    assert_eq!(state.setup.profiles[0].model, "baseline");
    run_headless_frame(&ctx, &mut state);

    // Settings -> Relay & Profiles also supports model discovery (offline unreachable + discovered picker).
    state.setup.active = false;
    state.active_tab = Tab::Settings;
    state.settings.section = modelrelay_ui::state::SettingsSectionTab::RelayProfiles;
    state.settings.backend_plugin = "mock-backend".into();
    state.settings.endpoint_text = "127.0.0.1:1234".into();
    state.settings.desktop_enabled = true;
    state.settings.desktop_image = r"C:\Apps\Backend\backend.exe".into();
    state.apply_worker_event(WorkerEvent::ModelsDiscovered {
        for_setup: false,
        result: Err("discover_models failed (Disconnected): catalog connection failed".into()),
        unreachable: true,
    });
    assert!(state.settings.discovery_unreachable);
    run_headless_frame(&ctx, &mut state);
    state.apply_worker_event(WorkerEvent::ModelsDiscovered {
        for_setup: false,
        result: Ok(vec![DiscoveredModel {
            key: "sample-model-32b".into(),
            display_name: "Sample Model 32B".into(),
            kind: "llm".into(),
            size_bytes: Some(18_000_000_000),
        }]),
        unreachable: false,
    });
    assert!(!state.settings.discovery_unreachable);
    assert_eq!(state.settings.selected_discovered_model, "sample-model-32b");
    run_headless_frame(&ctx, &mut state);
    state.setup.active = true;
    state.setup.step = 2;

    // Failed auto-validation keeps user on Step 2 with error message.
    state.setup.validating_step2 = true;
    state.setup.auto_advance_step2 = true;
    state.apply_worker_event(WorkerEvent::ConfigPlanned {
        for_setup: true,
        result: Err("backend rejected sample profile".into()),
    });
    assert_eq!(state.setup.step, 2);
    assert!(!state.setup.validating_step2);
    assert!(!state.setup.auto_advance_step2);
    assert!(matches!(state.setup.step2_msg, Some((false, _))));

    // Successful auto-validation automatically advances Step 2 -> Step 3.
    let sample_plan = ConfigPlan {
        previous_relay: None,
        previous_pins: None,
        proposed_relay: Document {
            text: "{\n  \"schema\": 1\n}\n".into(),
            sha256: "a".repeat(64),
        },
        proposed_pins: Document {
            text: "{\n  \"schema\": 1\n}\n".into(),
            sha256: "b".repeat(64),
        },
        is_noop: false,
    };
    state.setup.validating_step2 = true;
    state.setup.auto_advance_step2 = true;
    state.apply_worker_event(WorkerEvent::ConfigPlanned {
        for_setup: true,
        result: Ok(sample_plan.clone()),
    });
    assert_eq!(state.setup.step, 3);
    assert!(!state.setup.validating_step2);
    assert!(!state.setup.auto_advance_step2);
    assert!(state.setup.validated_plan.is_some());

    // Step 3 guided manual MCP setup callout + confirmation checkbox.
    state.setup.mcp_owner = McpOwnerChoice::SharedPlatform("host-platform".into());
    run_headless_frame(&ctx, &mut state);
    state.setup.guided_mcp_confirmed = true;
    run_headless_frame(&ctx, &mut state);

    // Step 4 App & Updates (defaults OFF, opt-in toggle + re-plan advance to Step 5).
    state.setup.step = 4;
    assert!(!state.setup.update_policy.auto_check);
    assert!(!state.setup.autostart_enable);
    run_headless_frame(&ctx, &mut state);
    state.setup.update_policy.auto_check = true;
    state.setup.autostart_enable = true;
    state.setup.autostart_start_relay = true;
    run_headless_frame(&ctx, &mut state);

    state.setup.validating_step2 = true;
    state.setup.auto_advance_step4 = true;
    state.apply_worker_event(WorkerEvent::ConfigPlanned {
        for_setup: true,
        result: Ok(sample_plan),
    });
    assert_eq!(state.setup.step, 5);
    assert!(!state.setup.auto_advance_step4);
    assert_eq!(
        state.setup.planned_update_policy.as_ref(),
        Some(&state.setup.update_policy)
    );
    run_headless_frame(&ctx, &mut state);

    // Apply & Open Benchmarks handoff routes cleanly to Benchmarks tab and refreshes autostart/updates.
    state.setup.open_benchmarks_after_apply = true;
    let follow = state.apply_worker_event(WorkerEvent::ConfigApplied {
        for_setup: true,
        result: Ok("Configuration applied.".into()),
    });
    assert!(!state.setup.active);
    assert_eq!(state.active_tab, Tab::Benchmarks);
    assert!(
        follow
            .iter()
            .any(|c| matches!(c, modelrelay_ui::WorkerCommand::LoadBenchmarksData))
    );
    assert!(
        follow
            .iter()
            .any(|c| matches!(c, modelrelay_ui::WorkerCommand::LoadAutostartStatus))
    );
    assert!(
        follow
            .iter()
            .any(|c| matches!(c, modelrelay_ui::WorkerCommand::LoadUpdateStatus))
    );
}

#[test]
fn headless_update_surfaces_and_modals_render_cleanly() {
    use modelrelay_core::{UpdateChannel, UpdatePolicy};
    use modelrelay_ops::update::{
        DownstreamAdvisories, PluginVersionDiff, RollbackPlan, UpdateAvailability,
        UpdateCheckResult, UpdateHandoffResult, UpdatePhase, UpdatePlan, UpdateProgress,
        UpdateStatus,
    };

    let ctx = egui::Context::default();
    let mut state = AppState::new(
        PathBuf::from("C:\\Install"),
        Some(1236),
        UiPrefs::default(),
        true,
    );

    let check = UpdateCheckResult {
        current_version: "0.1.0".into(),
        current_build_version: "0.1.0".into(),
        is_dev_build: false,
        channel: UpdateChannel::Stable,
        available_version: "0.2.0".into(),
        tag: "v0.2.0".into(),
        published_at: "2026-12-29T12:00:00Z".into(),
        release_url: "https://github.com/Alanzote/ModelRelay/releases/tag/v0.2.0".into(),
        release_notes: "### Added\n- Consent-gated release updates".into(),
        signing_key_id: "release-2026-01".into(),
        availability: UpdateAvailability::UpdateAvailable,
        compatibility_detail: None,
        from_etag_cache: false,
        plugin_diffs: vec![PluginVersionDiff {
            id: "sample-backend".into(),
            kind: "backend".into(),
            current_version: Some("0.1.0".into()),
            target_version: "0.2.0".into(),
            changed: true,
        }],
    };
    let status = UpdateStatus {
        current_version: "0.1.0".into(),
        current_build_version: "0.1.0".into(),
        is_dev_build: false,
        target_triple: "windows-x86_64".into(),
        policy: UpdatePolicy::default(),
        managed_receipt: true,
        receipt_version: Some("0.1.0".into()),
        transaction: 1,
        tracked_plugins: vec!["sample-backend".into()],
        rollback_available: true,
        rollback_target_version: Some("0.0.9".into()),
        pending_lock: None,
        last_checked_unix_s: Some(1_700_000_000),
        last_verified_version: Some("0.2.0".into()),
        last_error: None,
        trusted_keys_configured: 1,
    };
    let advisories = DownstreamAdvisories {
        outdated_providers: vec!["agent-provider".into()],
        outdated_projects: vec![PathBuf::from("C:\\Projects\\Demo")],
    };
    state.apply_worker_event(WorkerEvent::UpdateStatusLoaded {
        status: Ok(status),
        advisories,
    });
    state.apply_worker_event(WorkerEvent::UpdateCheckFinished(Ok(check.clone())));
    assert_eq!(state.updates.available_update_version(), Some("0.2.0"));

    // Overview banners + Popover badge + Settings Updates card all render cleanly.
    state.active_tab = Tab::Overview;
    run_headless_frame(&ctx, &mut state);
    let _ = ctx.run(egui::RawInput::default(), |ctx| {
        let _ = render_popover(ctx, &state, true);
    });
    state.active_tab = Tab::Settings;
    state.settings.section = SettingsSectionTab::AppUpdates;
    run_headless_frame(&ctx, &mut state);

    // Update Modal with plan + progress bar renders cleanly.
    let plan = UpdatePlan {
        check: check.clone(),
        transaction: 2,
        first_time_adoption: false,
        can_apply: true,
        blockers: vec![],
        warnings: vec![],
        core_files: vec!["modelrelay.exe".into()],
        plugin_diffs: check.plugin_diffs.clone(),
        pin_reconciliation: vec!["plugins/pins.json: update 'sample-backend'".into()],
        drift: vec![],
        relay_running: false,
        relay_idle: true,
        relay_port: None,
        archive_url: "https://github.com/Alanzote/ModelRelay/releases/download/v0.2.0/a.zip".into(),
        archive_name: "modelrelay-v0.2.0-windows-x86_64.zip".into(),
        archive_size: 4096,
        archive_sha256: "a".repeat(64),
    };
    let cmds = state.handle_action(UiAction::OpenUpdateModal);
    assert!(
        cmds.iter()
            .any(|c| matches!(c, modelrelay_ui::WorkerCommand::PlanUpdate { .. }))
    );
    state.apply_worker_event(WorkerEvent::UpdatePlanReady(Ok(plan)));
    state.apply_worker_event(WorkerEvent::UpdateProgress(UpdateProgress {
        phase: UpdatePhase::Downloading,
        message: "Downloading...".into(),
        downloaded_bytes: Some(2048),
        total_bytes: Some(4096),
    }));
    run_headless_frame(&ctx, &mut state);

    // Rollback Modal renders cleanly, and handoff requests clean tray exit.
    state.updates.modal_open = false;
    state.updates.busy = false;
    state.apply_worker_event(WorkerEvent::UpdateRollbackPlanReady(Ok(RollbackPlan {
        transaction: 1,
        current_version: "0.2.0".into(),
        target_version: "0.1.0".into(),
        file_count: 3,
        can_rollback: true,
        blockers: vec![],
        relay_running: false,
        relay_idle: true,
        relay_port: None,
    })));
    assert!(state.updates.rollback_modal_open);
    run_headless_frame(&ctx, &mut state);

    state.apply_worker_event(WorkerEvent::UpdateHandoffReady(Ok(UpdateHandoffResult {
        transaction: 2,
        target_version: "0.2.0".into(),
        helper_pid: 42,
        stopped_relay: false,
        relaunch_relay: false,
        relaunch_tray: true,
    })));
    assert!(state.quit_requested);
}

#[test]
fn project_settings_review_table_rows_match_header_width_without_overflow() {
    let ctx = egui::Context::default();
    let mut state = AppState::new(PathBuf::from("."), None, UiPrefs::default(), true);
    state.snapshot = RelaySnapshot::Running(Box::new(sample_running_status(false)));
    state.pending = None;
    state.active_tab = Tab::Projects;

    let project_path = PathBuf::from(r"C:\Projects\DemoRepo");
    let loaded = LoadedProjectSettings {
        project: project_path.clone(),
        repo_file: project_path.join(".modelrelay/project.json"),
        repo_present: false,
        repo_sha256: None,
        repo: ProjectSettings::default(),
        local_file: Some(PathBuf::from(r"C:\Install\project-state\demo\local.json")),
        local_present: false,
        local_sha256: None,
        local: ProjectSettings::default(),
        effective: ProjectSettings::default(),
        detected_ignored_dirs: vec![],
        batch_guard: BatchGuard::None,
    };
    let plan = ProjectSettingsPlan {
        scope: SettingsScope::Repo,
        target_path: project_path.join(".modelrelay/project.json"),
        target_display: ".modelrelay/project.json".into(),
        current_exists: false,
        current_sha256: None,
        proposed_sha256: "b".repeat(64),
        proposal_hash: "6041e7949951".repeat(6)[..64].to_owned(),
        changed: true,
        diff: SettingsDiff {
            added_protected: vec!["original".into()],
            added_workspaces: vec![
                WorkspaceRule {
                    path: "build".into(),
                    kind: "generated".into(),
                    ops: vec!["create".into(), "delete".into(), "modify".into()],
                    roles: vec!["developer".into()],
                },
                WorkspaceRule {
                    path: "build-windows".into(),
                    kind: "generated".into(),
                    ops: vec!["create".into(), "delete".into(), "modify".into()],
                    roles: vec!["developer".into()],
                },
                WorkspaceRule {
                    path: "cmake-build-debug-very-long-target-name".into(),
                    kind: "generated".into(),
                    ops: vec!["create".into(), "delete".into(), "modify".into()],
                    roles: vec!["developer".into(), "research".into()],
                },
                WorkspaceRule {
                    path: "research-artifacts".into(),
                    kind: "research".into(),
                    ops: vec!["create".into(), "modify".into()],
                    roles: vec!["developer".into(), "research".into()],
                },
            ],
            ..SettingsDiff::default()
        },
        proposed: ProjectSettings::default(),
        effective: ProjectSettings::default(),
        proposed_json: "{}".into(),
        batch_guard: BatchGuard::None,
        warnings: vec!["Repository settings are stored in .modelrelay/project.json.".into()],
    };

    state.apply_worker_event(WorkerEvent::ProjectSettingsLoaded {
        preferred_scope: Some(SettingsScope::Repo),
        result: Ok(loaded),
    });
    if let Some(ref mut ed) = state.projects.settings_editor {
        ed.reviewing = true;
        ed.pending_plan = Some(plan);
    }

    let pal = theme::palette(true);
    for (w, h) in [(840.0_f32, 600.0_f32), (960.0, 680.0), (1280.0, 860.0)] {
        let dark = theme::apply_theme(&ctx, state.prefs.theme, state.os_dark);
        let make_input = |time: f64| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w, h),
            )),
            time: Some(time),
            ..egui::RawInput::default()
        };
        // Run two passes advancing time so egui settles modal layout widths and fade-in opacity.
        let _ = ctx.run(make_input(0.0), |c| {
            let _ = render_main_window(c, &mut state, dark, &MockPicker);
        });
        let out = ctx.run(make_input(1.0), |c| {
            let _ = render_main_window(c, &mut state, dark, &MockPicker);
        });

        let expected_modal_w = modelrelay_ui::widgets::ModalLayout::for_viewport(
            egui::vec2(w, h),
            modelrelay_ui::widgets::ModalSize::Wide,
        )
        .width;
        let mut header_widths = Vec::new();
        let mut stripe_widths = Vec::new();
        fn collect_rects(
            shape: &egui::epaint::Shape,
            pal: &theme::Palette,
            modal_max_w: f32,
            header_widths: &mut Vec<f32>,
            stripe_widths: &mut Vec<f32>,
        ) {
            match shape {
                egui::epaint::Shape::Vec(v) => {
                    for s in v {
                        collect_rects(s, pal, modal_max_w, header_widths, stripe_widths);
                    }
                }
                egui::epaint::Shape::Rect(rs) => {
                    let rw = rs.rect.width();
                    let rh = rs.rect.height();
                    if rs.fill == pal.bg_chrome
                        && (20.0..=50.0).contains(&rh)
                        && rw > 300.0
                        && rw < modal_max_w
                    {
                        header_widths.push(rw);
                    } else if rs.fill == pal.bg_card
                        && rs.stroke.width == 0.0
                        && (28.0..=120.0).contains(&rh)
                        && rw > 300.0
                    {
                        stripe_widths.push(rw);
                    }
                }
                _ => {}
            }
        }

        for clipped in &out.shapes {
            collect_rects(
                &clipped.shape,
                &pal,
                expected_modal_w,
                &mut header_widths,
                &mut stripe_widths,
            );
        }

        assert_eq!(
            header_widths.len(),
            1,
            "expected exactly 1 review table header rect at {w}x{h}, found {header_widths:?}"
        );
        assert!(
            stripe_widths.len() >= 2,
            "expected at least 2 striped review rows at {w}x{h}, found {}",
            stripe_widths.len()
        );
        let hdr_w = header_widths[0];
        for rw in &stripe_widths {
            assert!(
                (*rw - hdr_w).abs() <= 1.0,
                "striped row width {rw} diverged from header width {hdr_w} at {w}x{h}"
            );
            assert!(
                *rw <= expected_modal_w,
                "striped row width {rw} exceeded modal width {expected_modal_w} at {w}x{h}"
            );
        }
    }
}

#[test]
fn preset_selection_requires_an_idle_verified_snapshot() {
    use modelrelay_ui::state::WorkerCommand;
    let ctx = egui::Context::default();
    let mut state = AppState::new(PathBuf::from("."), None, UiPrefs::default(), true);
    state.pending = None;
    let mut s = sample_running_status(false);
    s.available_presets = vec!["small".into(), "large".into()];
    s.active_preset = Some("small".into());
    s.default_preset = s.active_preset.clone();
    for (active, queued, blocked, draining) in [
        (1, 0, false, false),
        (0, 1, false, false),
        (0, 0, true, false),
        (0, 0, false, true),
    ] {
        s.active = active;
        s.queued = queued;
        s.blocked = blocked;
        s.draining = draining;
        state.snapshot = RelaySnapshot::Running(Box::new(s.clone()));
        run_headless_frame(&ctx, &mut state);
        assert!(state.handle_action(UiAction::SetPreset(None)).is_empty());
    }
    s.draining = false;
    state.snapshot = RelaySnapshot::Running(Box::new(s));
    state.apply_worker_event(WorkerEvent::PresetAdvisory(Some("Different limits".into())));
    run_headless_frame(&ctx, &mut state);
    assert!(
        matches!(state.handle_action(UiAction::SetPreset(Some("large".into()))).as_slice(), [WorkerCommand::SetPreset(Some(id))] if id == "large")
    );
    assert!(
        matches!(&state.snapshot, RelaySnapshot::Running(s) if s.active_preset.as_deref() == Some("small"))
    );
    assert!(!state.can_switch_preset());
}

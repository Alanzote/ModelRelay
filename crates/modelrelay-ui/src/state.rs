//! Headless-testable state machine and view models for ModelRelay's tray popover,
//! 4-tab companion window (`Overview`, `Projects`, `Settings`, `Diagnostics`), and
//! 4-step `Initial Setup` wizard.
//!
//! Enforces actual-state-only reporting, zero vendor hardcoding, and fail-closed
//! active-batch / busy / remote-backend safety rules.
use crate::prefs::UiPrefs;
use modelrelay_bench::{
    BenchMode, BenchPlan, BenchSpec, CompareReport, EngineMode, EnvironmentDiscovery,
    PreflightReport, PromoteAdvisory, PromoteOptions, RankGoal, RunIndexEntry, RunProgress,
    RunSummary, WorkloadSuite,
    agentic::{AgenticDriver, AgenticProgress, AgenticRunOptions},
};
use modelrelay_core::{
    DesktopVerifyMode, Error, UpdateChannel, UpdatePolicy,
    control::{self, Diagnostics as DiagOp, Status},
    hardware::{HostInfo, Sample},
    logging::{LogLevel, LogRecord},
};
use modelrelay_ops::{
    autostart::{Action as AutostartAction, AutostartPreview, Options as AutostartOptions},
    config_mgr::{
        BackendDoc, ClosePolicyDoc, ConfigPlan, DesktopPolicyDoc, LoadedOperatorConfig, ModelDoc,
        ProfileDoc, RelayConfigDoc, RoleDoc, RouteDoc, ServicePolicyDoc,
    },
    diagnostics_report::Report,
    doctor::DoctorReport,
    logs::{LogInspectResult, LogQuery},
    plugins::DiscoveredPlugin,
    project_settings::{
        LoadedProjectSettings, ProjectSettings, ProjectSettingsPlan, SettingsScope,
    },
    provider::{
        Action as ProviderAction, IntegrationPreview, Options as ProviderOptions,
        Target as ProviderTarget,
    },
    skills::{
        Action as SkillsAction, ManagedProjectSummary, Options as SkillsOptions, SkillsPreview,
    },
    update::{
        DownstreamAdvisories, RollbackPlan, UpdateAvailability, UpdateCheckResult,
        UpdateHandoffResult, UpdatePlan, UpdateProgress, UpdateStatus,
    },
};
use modelrelay_plugin_sdk::{
    backend::{DiscoveredModel, StarterPreset},
    settings::{DesktopAutoConfigSpec, SettingsSchemaReply},
};
use modelrelay_tray_platform::{TrayAnchor, TrayEvent, TrayIconState};
use serde_json::{Map, Value, value::RawValue};
use std::{net::SocketAddr, path::PathBuf};

pub const TIP_PREFIX: &str = "ModelRelay — ";
pub const MAX_TIP_UTF16: usize = 127;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Projects,
    Settings,
    Benchmarks,
    Diagnostics,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Projects => "Projects",
            Self::Settings => "Settings",
            Self::Benchmarks => "Benchmarks",
            Self::Diagnostics => "Diagnostics",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BenchmarksSectionTab {
    #[default]
    RunSweep,
    HistoryCompare,
    Agentic,
}

impl BenchmarksSectionTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::RunSweep => "Run & Sweep",
            Self::HistoryCompare => "History & Compare",
            Self::Agentic => "Agentic",
        }
    }
}

#[derive(Clone, Debug)]
pub struct BenchmarkPreviewState {
    pub spec: BenchSpec,
    pub plan: BenchPlan,
    pub preflight: PreflightReport,
}

#[derive(Clone, Debug)]
pub struct BenchmarkPromotePreviewState {
    pub run_id: String,
    pub candidate_label: String,
    pub target_profile: String,
    pub diff_summary: Vec<String>,
    pub previous_relay_json: Option<String>,
    pub proposed_relay_json: Option<String>,
    pub advisories: Vec<PromoteAdvisory>,
    pub is_noop: bool,
    pub options: PromoteOptions,
}

#[derive(Clone, Debug)]
pub struct BenchmarksState {
    pub section: BenchmarksSectionTab,
    pub loading: bool,
    pub running: bool,
    pub discovery: Option<EnvironmentDiscovery>,
    pub runs: Vec<RunIndexEntry>,
    pub mode: BenchMode,
    pub engine: EngineMode,
    pub suite: WorkloadSuite,
    pub rank_goal: RankGoal,
    pub profiles_text: String,
    pub selected_runtime: String,
    pub selected_model: String,
    pub contexts_text: String,
    pub slots_text: String,
    pub axes_text: String,
    pub rounds: u32,
    pub output_tokens: u32,
    pub preview: Option<BenchmarkPreviewState>,
    pub plan_modal_open: bool,
    pub live_progress: Option<RunProgress>,
    pub selected_run_id: Option<String>,
    pub selected_summary: Option<RunSummary>,
    pub detail_modal_open: bool,
    pub baseline_name_input: String,
    pub compare_baseline: String,
    pub compare_candidate: String,
    pub compare_report: Option<CompareReport>,
    pub promote_target_profile: String,
    pub promote_candidate_id: Option<String>,
    pub promote_input_limit: String,
    pub promote_output_cap: String,
    pub promote_preview: Option<BenchmarkPromotePreviewState>,
    pub agentic_suite_path: String,
    pub agentic_driver: AgenticDriver,
    pub agentic_keep_workspace: bool,
    pub agentic_progress: Option<AgenticProgress>,
    pub notice: Option<(bool, String)>,
}

impl Default for BenchmarksState {
    fn default() -> Self {
        Self {
            section: BenchmarksSectionTab::RunSweep,
            loading: false,
            running: false,
            discovery: None,
            runs: Vec::new(),
            mode: BenchMode::Verify,
            engine: EngineMode::BackendLifecycle,
            suite: WorkloadSuite::Quick,
            rank_goal: RankGoal::Balanced,
            profiles_text: String::new(),
            selected_runtime: String::new(),
            selected_model: String::new(),
            contexts_text: String::new(),
            slots_text: String::new(),
            axes_text: String::new(),
            rounds: 1,
            output_tokens: 256,
            preview: None,
            plan_modal_open: false,
            live_progress: None,
            selected_run_id: None,
            selected_summary: None,
            detail_modal_open: false,
            baseline_name_input: String::new(),
            compare_baseline: String::new(),
            compare_candidate: String::new(),
            compare_report: None,
            promote_target_profile: String::new(),
            promote_candidate_id: None,
            promote_input_limit: String::new(),
            promote_output_cap: String::new(),
            promote_preview: None,
            agentic_suite_path: String::new(),
            agentic_driver: AgenticDriver::Guided,
            agentic_keep_workspace: false,
            agentic_progress: None,
            notice: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSectionTab {
    RelayProfiles,
    BackendDesktop,
    Integrations,
    PluginsPins,
    AppUpdates,
}

impl SettingsSectionTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::RelayProfiles => "Relay & Profiles",
            Self::BackendDesktop => "Backend & Desktop",
            Self::Integrations => "Integrations",
            Self::PluginsPins => "Plugins & Pins",
            Self::AppUpdates => "App & Updates",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DiagnosticsSectionTab {
    #[default]
    CaptureReport,
    OperatorLogs,
}

impl DiagnosticsSectionTab {
    pub fn label(self) -> &'static str {
        match self {
            Self::CaptureReport => "Capture & Report",
            Self::OperatorLogs => "Operator Logs",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleOp {
    Refresh,
    Start,
    Stop,
    Restart,
    SetPreset,
    Diagnostics(DiagOp),
    Doctor,
    ApplyConfig,
    RollbackConfig,
}

impl LifecycleOp {
    pub fn is_mutating(self) -> bool {
        !matches!(self, Self::Refresh | Self::Doctor)
    }

    pub fn pending_label(self, recovering: bool) -> &'static str {
        match self {
            Self::Refresh => "Checking",
            Self::Start if recovering => "Recovering",
            Self::Start => "Start pending",
            Self::Stop => "Stop pending",
            Self::Restart => "Restart pending",
            Self::SetPreset => "Preset switch pending",
            Self::Diagnostics(_) => "Diagnostics pending",
            Self::Doctor => "Doctor check pending",
            Self::ApplyConfig => "Applying config",
            Self::RollbackConfig => "Rolling back config",
        }
    }
}

/// Verified relay state snapshot returned by the background worker.
#[derive(Clone, Debug)]
pub enum RelaySnapshot {
    Checking,
    Unconfigured,
    Stopped,
    RecoveryRequired,
    Running(Box<Status>),
    Unknown(Error),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectsBadge {
    pub total: usize,
    pub updates: usize,
    pub active_batches: usize,
    pub drift_or_error: usize,
}

impl ProjectsBadge {
    pub fn summary_chip(&self) -> Option<String> {
        if self.active_batches > 0 {
            Some(format!("{} active batch", self.active_batches))
        } else if self.drift_or_error > 0 {
            Some(format!("{} drift", self.drift_or_error))
        } else if self.updates > 0 {
            Some(format!(
                "{} update{}",
                self.updates,
                if self.updates == 1 { "" } else { "s" }
            ))
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraySummary {
    pub label: String,
    pub icon: TrayIconState,
    pub tooltip: String,
}

fn default_ui_desktop_verify() -> DesktopVerifyMode {
    if cfg!(windows) {
        DesktopVerifyMode::Authenticode
    } else {
        DesktopVerifyMode::Sha256
    }
}

/// Editable draft for one profile including parsed settings map and raw-JSON fallback.
#[derive(Clone, Debug)]
pub struct ProfileDraft {
    pub id: String,
    pub model: String,
    pub backend: String,
    pub context: u32,
    pub max_parallel: u32,
    pub unified_kv_cache: bool,
    pub switch_grace_ms: u64,
    pub settings_map: Map<String, Value>,
    pub raw_json: String,
    pub use_raw_json: bool,
}

impl ProfileDraft {
    pub fn from_doc(doc: &ProfileDoc) -> Self {
        let raw_text = doc.settings.get().to_owned();
        let map = serde_json::from_str::<Value>(&raw_text)
            .ok()
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        let pretty = serde_json::to_string_pretty(&Value::Object(map.clone()))
            .unwrap_or_else(|_| raw_text.clone());
        Self {
            id: doc.id.clone(),
            model: doc.model.clone(),
            backend: doc.backend.clone(),
            context: doc.context,
            max_parallel: doc.max_parallel,
            unified_kv_cache: doc.unified_kv_cache,
            switch_grace_ms: doc.switch_grace_ms,
            settings_map: map,
            raw_json: pretty,
            use_raw_json: false,
        }
    }

    pub fn sync_raw_from_map(&mut self) {
        if let Ok(pretty) = serde_json::to_string_pretty(&Value::Object(self.settings_map.clone()))
        {
            self.raw_json = pretty;
        }
    }

    pub fn to_doc(&self) -> Result<ProfileDoc, String> {
        let raw_val = if self.use_raw_json {
            let parsed: Value = serde_json::from_str(&self.raw_json)
                .map_err(|e| format!("profile '{}' invalid settings JSON: {e}", self.id))?;
            if !parsed.is_object() {
                return Err(format!(
                    "profile '{}' settings must be a JSON object",
                    self.id
                ));
            }
            RawValue::from_string(
                serde_json::to_string(&parsed)
                    .map_err(|e| format!("profile '{}' serialize settings: {e}", self.id))?,
            )
            .map_err(|e| format!("profile '{}' raw settings: {e}", self.id))?
        } else {
            RawValue::from_string(
                serde_json::to_string(&Value::Object(self.settings_map.clone()))
                    .map_err(|e| format!("profile '{}' serialize settings: {e}", self.id))?,
            )
            .map_err(|e| format!("profile '{}' raw settings: {e}", self.id))?
        };
        Ok(ProfileDoc {
            id: self.id.trim().to_owned(),
            model: self.model.trim().to_owned(),
            backend: self.backend.trim().to_owned(),
            context: self.context,
            max_parallel: self.max_parallel.max(1),
            unified_kv_cache: self.unified_kv_cache || self.max_parallel > 1,
            switch_grace_ms: self.switch_grace_ms,
            settings: raw_val,
        })
    }
}

#[derive(Clone, Debug)]
pub struct PendingSkillConfirm {
    pub action: SkillsAction,
    pub options: SkillsOptions,
    pub preview: SkillsPreview,
}

#[derive(Clone, Debug)]
pub struct ProjectSettingsEditorState {
    pub project: PathBuf,
    pub loaded: LoadedProjectSettings,
    pub scope: SettingsScope,
    pub repo_draft: ProjectSettings,
    pub local_draft: ProjectSettings,
    pub new_protected: String,
    pub new_ws_path: String,
    pub new_ws_kind: String,
    pub new_ws_create: bool,
    pub new_ws_modify: bool,
    pub new_ws_delete: bool,
    pub new_ws_dev: bool,
    pub new_ws_research: bool,
    pub reviewing: bool,
    pub pending_plan: Option<ProjectSettingsPlan>,
}

impl ProjectSettingsEditorState {
    pub fn from_loaded(loaded: LoadedProjectSettings, scope: SettingsScope) -> Self {
        let repo_draft = loaded.repo.clone();
        let local_draft = loaded.local.clone();
        Self {
            project: loaded.project.clone(),
            loaded,
            scope,
            repo_draft,
            local_draft,
            new_protected: String::new(),
            new_ws_path: String::new(),
            new_ws_kind: "generated".to_owned(),
            new_ws_create: true,
            new_ws_modify: true,
            new_ws_delete: true,
            new_ws_dev: true,
            new_ws_research: false,
            reviewing: false,
            pending_plan: None,
        }
    }

    /// Switch active layer without discarding unsaved edits in either tab.
    /// Returns `true` when the modal is in review mode and needs a fresh preview for the new tab.
    pub fn switch_scope(&mut self, scope: SettingsScope) -> bool {
        if self.scope != scope {
            self.scope = scope;
            self.pending_plan = None;
            return self.reviewing;
        }
        false
    }

    pub fn draft(&self) -> &ProjectSettings {
        self.draft_for(self.scope)
    }

    pub fn draft_mut(&mut self) -> &mut ProjectSettings {
        match self.scope {
            SettingsScope::Repo => &mut self.repo_draft,
            SettingsScope::Local => &mut self.local_draft,
        }
    }

    pub fn draft_for(&self, scope: SettingsScope) -> &ProjectSettings {
        match scope {
            SettingsScope::Repo => &self.repo_draft,
            SettingsScope::Local => &self.local_draft,
        }
    }

    pub fn saved_for(&self, scope: SettingsScope) -> &ProjectSettings {
        match scope {
            SettingsScope::Repo => &self.loaded.repo,
            SettingsScope::Local => &self.loaded.local,
        }
    }

    pub fn is_layer_dirty(&self, scope: SettingsScope) -> bool {
        self.draft_for(scope) != self.saved_for(scope)
    }

    pub fn is_dirty(&self) -> bool {
        self.is_layer_dirty(self.scope)
    }

    pub fn revert(&mut self) {
        let saved = self.saved_for(self.scope).clone();
        *self.draft_mut() = saved;
        self.reviewing = false;
        self.pending_plan = None;
        self.new_protected.clear();
        self.new_ws_path.clear();
    }

    /// Reload saved disk state after applying `saved_scope`, preserving unsaved edits in the other layer.
    pub fn reload_after_save(&mut self, loaded: LoadedProjectSettings, saved_scope: SettingsScope) {
        self.loaded = loaded;
        match saved_scope {
            SettingsScope::Repo => self.repo_draft = self.loaded.repo.clone(),
            SettingsScope::Local => self.local_draft = self.loaded.local.clone(),
        }
        self.scope = saved_scope;
        self.reviewing = false;
        self.pending_plan = None;
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProjectsState {
    pub projects: Vec<ManagedProjectSummary>,
    pub loading: bool,
    pub add_modal_open: bool,
    pub add_busy: bool,
    pub add_error: Option<String>,
    pub selected_preview: Option<SkillsPreview>,
    pub pending_confirm: Option<PendingSkillConfirm>,
    pub pending_forget: Option<ManagedProjectSummary>,
    pub settings_editor: Option<ProjectSettingsEditorState>,
    pub add_project_path: String,
    pub add_binding: String,
    pub add_provider: String,
    pub switch_binding_input: String,
    pub status_msg: Option<(bool, String)>,
}

#[derive(Clone, Debug)]
pub struct PendingIntegrationConfirm {
    pub action: ProviderAction,
    pub options: ProviderOptions,
    pub preview: IntegrationPreview,
}

#[derive(Clone, Debug)]
pub struct PendingAutostartConfirm {
    pub action: AutostartAction,
    pub options: AutostartOptions,
    pub preview: AutostartPreview,
}

#[derive(Clone, Debug, Default)]
pub struct AutostartUiState {
    pub preview: Option<AutostartPreview>,
    pub loading: bool,
    pub draft_start_relay: bool,
    pub draft_custom_port: bool,
    pub draft_port_text: String,
    pub draft_delay_secs: u16,
    pub synced_from_os: bool,
    pub pending_confirm: Option<PendingAutostartConfirm>,
    pub msg: Option<(bool, String)>,
}

impl AutostartUiState {
    pub fn apply_status(&mut self, preview: AutostartPreview) {
        self.loading = false;
        if !self.synced_from_os {
            if let Some(ref spec) = preview.current_spec {
                self.draft_start_relay = spec.start_relay;
                self.draft_custom_port = spec.port.is_some();
                self.draft_port_text = spec.port.map(|p| p.to_string()).unwrap_or_default();
                self.draft_delay_secs = spec.delay_secs;
            } else {
                self.draft_start_relay = false;
                self.draft_custom_port = false;
                self.draft_port_text.clear();
                self.draft_delay_secs = 0;
            }
            self.synced_from_os = true;
        }
        self.preview = Some(preview);
    }

    pub fn build_options(&self) -> Result<AutostartOptions, String> {
        let port = if self.draft_custom_port {
            let trimmed = self.draft_port_text.trim();
            let parsed = trimmed
                .parse::<u16>()
                .map_err(|_| "custom login port must be a number from 0 to 65535".to_owned())?;
            Some(parsed)
        } else {
            None
        };
        let delay_secs = if self.draft_start_relay {
            self.draft_delay_secs
        } else {
            0
        };
        Ok(AutostartOptions {
            start_relay: self.draft_start_relay,
            port,
            delay_secs,
            installation_dir: None,
            companion_exe: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoginStartConfig {
    pub delay_secs: u16,
    pub triggered: bool,
}

#[derive(Clone, Debug)]
pub struct SettingsState {
    pub section: SettingsSectionTab,
    pub loaded: Option<LoadedOperatorConfig>,
    pub can_rollback: bool,
    pub dirty: bool,
    // Draft Relay & Profiles
    pub port_text: String,
    pub backend_id: String,
    pub backend_plugin: String,
    pub backend_sha256: String,
    pub endpoint_text: String,
    pub allow_remote_backend: bool,
    pub cancel_mode: modelrelay_core::CancelMode,
    pub hostname_input: String,
    pub resolved_ip_msg: Option<(bool, String)>,
    pub models: Vec<ModelDoc>,
    pub discovered_models: Vec<DiscoveredModel>,
    pub selected_discovered_model: String,
    pub discovery_msg: Option<(bool, String)>,
    pub discovery_busy: bool,
    pub discovery_unreachable: bool,
    pub profiles: Vec<ProfileDraft>,
    pub selected_profile: usize,
    pub presets: Vec<modelrelay_core::RoutePreset>,
    pub default_preset: Option<String>,
    pub routes: Vec<RouteDoc>,
    pub roles: Vec<RoleDoc>,
    // Local desktop policy (loopback only)
    pub desktop_enabled: bool,
    pub desktop_verify: DesktopVerifyMode,
    pub desktop_image: String,
    pub desktop_sha256: String,
    pub desktop_launch_args: String,
    pub desktop_close_enabled: bool,
    pub desktop_window_class: String,
    pub desktop_probe_image: String,
    pub desktop_probe_sha256: String,
    pub desktop_probe_args: String,
    pub desktop_service_status: String,
    pub desktop_service_start: String,
    pub desktop_service_stop: String,
    pub desktop_detect_msg: Option<(bool, String)>,
    // Backend declarative settings_schema
    pub backend_schema: Option<SettingsSchemaReply>,
    pub show_advanced_schema: bool,
    // Safe apply & rollback
    pub review_open: bool,
    pub pending_plan: Option<ConfigPlan>,
    pub review_error: Option<String>,
    pub start_after_apply: bool,
    pub pending_rollback_confirm: bool,
    pub rollback_error: Option<String>,
    pub config_msg: Option<(bool, String)>,
    // Integrations (Section 3)
    pub selected_integration: String,
    pub integration_target: ProviderTarget,
    pub integration_relay_url: String,
    pub integration_mcp_role: String,
    pub integration_config_path: String,
    pub integration_preview: Option<IntegrationPreview>,
    pub pending_integration_confirm: Option<PendingIntegrationConfirm>,
    pub integration_msg: Option<(bool, String)>,
    // Plugins & Pins (Section 4)
    pub discovered_plugins: Vec<DiscoveredPlugin>,
    pub pending_pin_confirm: Option<(String, bool)>,
    pub plugins_msg: Option<(bool, String)>,
    // Login Companion (D03, Section 2)
    pub autostart: AutostartUiState,
    // Release update policy (config/pins.json -> update)
    pub update_policy: UpdatePolicy,
}

impl Default for SettingsState {
    fn default() -> Self {
        Self {
            section: SettingsSectionTab::RelayProfiles,
            loaded: None,
            can_rollback: false,
            dirty: false,
            port_text: "1236".into(),
            backend_id: "primary".into(),
            backend_plugin: String::new(),
            backend_sha256: String::new(),
            endpoint_text: String::new(),
            allow_remote_backend: false,
            cancel_mode: modelrelay_core::CancelMode::Drain,
            hostname_input: String::new(),
            resolved_ip_msg: None,
            models: Vec::new(),
            discovered_models: Vec::new(),
            selected_discovered_model: String::new(),
            discovery_msg: None,
            discovery_busy: false,
            discovery_unreachable: false,
            profiles: Vec::new(),
            selected_profile: 0,
            presets: Vec::new(),
            default_preset: None,
            routes: Vec::new(),
            roles: Vec::new(),
            desktop_enabled: false,
            desktop_verify: default_ui_desktop_verify(),
            desktop_image: String::new(),
            desktop_sha256: String::new(),
            desktop_launch_args: String::new(),
            desktop_close_enabled: false,
            desktop_window_class: String::new(),
            desktop_probe_image: String::new(),
            desktop_probe_sha256: String::new(),
            desktop_probe_args: String::new(),
            desktop_service_status: String::new(),
            desktop_service_start: String::new(),
            desktop_service_stop: String::new(),
            desktop_detect_msg: None,
            backend_schema: None,
            show_advanced_schema: false,
            review_open: false,
            pending_plan: None,
            review_error: None,
            start_after_apply: false,
            pending_rollback_confirm: false,
            rollback_error: None,
            config_msg: None,
            selected_integration: String::new(),
            integration_target: ProviderTarget::All,
            integration_relay_url: "http://127.0.0.1:1236/v1".into(),
            integration_mcp_role: String::new(),
            integration_config_path: String::new(),
            integration_preview: None,
            pending_integration_confirm: None,
            integration_msg: None,
            discovered_plugins: Vec::new(),
            pending_pin_confirm: None,
            plugins_msg: None,
            autostart: AutostartUiState::default(),
            update_policy: UpdatePolicy::default(),
        }
    }
}

impl SettingsState {
    pub fn load_from_operator(&mut self, loaded: LoadedOperatorConfig, can_rollback: bool) {
        if let Some(b) = loaded.relay.backends.first() {
            self.backend_id = b.id.clone();
            self.backend_plugin = b.plugin.clone();
            self.backend_sha256 = b.sha256.clone();
            self.endpoint_text = b.endpoint.to_string();
        }
        self.allow_remote_backend = loaded.pins.allow_remote_backend;
        self.cancel_mode = loaded.pins.cancel_mode;
        self.update_policy = loaded.pins.update.clone().unwrap_or_default();
        self.models = loaded.relay.models.clone();
        self.profiles = loaded
            .relay
            .profiles
            .iter()
            .map(ProfileDraft::from_doc)
            .collect();
        if self.selected_profile >= self.profiles.len() {
            self.selected_profile = 0;
        }
        self.presets = loaded.relay.presets.clone();
        self.default_preset = loaded.relay.default_preset.clone();
        self.routes = loaded.relay.routes.clone();
        self.roles = loaded.relay.roles.clone();

        if let Some(ref d) = loaded.pins.desktop {
            self.desktop_enabled = true;
            self.desktop_verify = d.verify;
            self.desktop_image = d.image.display().to_string();
            self.desktop_sha256 = d.sha256.clone();
            self.desktop_launch_args = d.launch_args.join(" ");
            if let Some(ref c) = d.close {
                self.desktop_close_enabled = true;
                self.desktop_window_class = c.window_class.clone().unwrap_or_default();
                self.desktop_probe_image = c.probe_image.display().to_string();
                self.desktop_probe_sha256 = c.probe_sha256.clone();
                self.desktop_probe_args = c.probe_args.join(" ");
                if let Some(ref svc) = c.service {
                    self.desktop_service_status = svc.status_args.join(" ");
                    self.desktop_service_start = svc.start_args.join(" ");
                    self.desktop_service_stop = svc
                        .stop_args
                        .as_ref()
                        .map(|v| v.join(" "))
                        .unwrap_or_default();
                } else {
                    self.desktop_service_status.clear();
                    self.desktop_service_start.clear();
                    self.desktop_service_stop.clear();
                }
            } else {
                self.desktop_close_enabled = false;
            }
        } else {
            self.desktop_enabled = false;
            self.desktop_close_enabled = false;
        }
        self.can_rollback = can_rollback;
        self.loaded = Some(loaded);
        self.dirty = false;
        self.review_open = false;
        self.pending_plan = None;
        self.review_error = None;
        self.rollback_error = None;
    }

    /// Discard unsaved draft edits and restore fields from the last loaded operator config.
    pub fn revert_to_loaded(&mut self) {
        if let Some(loaded) = self.loaded.clone() {
            let can_rollback = self.can_rollback;
            self.load_from_operator(loaded, can_rollback);
            self.config_msg = None;
        }
    }

    /// Enabling remote backend automatically disables and clears local desktop policy.
    pub fn set_allow_remote_backend(&mut self, allow: bool) {
        self.allow_remote_backend = allow;
        if allow {
            self.desktop_enabled = false;
            self.desktop_close_enabled = false;
            self.desktop_image.clear();
            self.desktop_sha256.clear();
            self.desktop_launch_args.clear();
        }
        self.dirty = true;
    }

    /// Build the draft local desktop supervision policy from current Settings fields, if enabled.
    pub fn build_desktop_policy(&self) -> Option<DesktopPolicyDoc> {
        if self.allow_remote_backend
            || !self.desktop_enabled
            || self.desktop_image.trim().is_empty()
        {
            return None;
        }
        let launch_args: Vec<String> = self
            .desktop_launch_args
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let close = if self.desktop_close_enabled && !self.desktop_probe_image.trim().is_empty() {
            let service = if !self.desktop_service_status.trim().is_empty()
                && !self.desktop_service_start.trim().is_empty()
            {
                let stop_vec: Vec<String> = self
                    .desktop_service_stop
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
                Some(ServicePolicyDoc {
                    status_args: self
                        .desktop_service_status
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect(),
                    start_args: self
                        .desktop_service_start
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect(),
                    stop_args: (!stop_vec.is_empty()).then_some(stop_vec),
                })
            } else {
                None
            };
            Some(ClosePolicyDoc {
                window_class: (!self.desktop_window_class.trim().is_empty())
                    .then(|| self.desktop_window_class.trim().to_owned()),
                service,
                probe_image: PathBuf::from(self.desktop_probe_image.trim()),
                probe_sha256: self.desktop_probe_sha256.trim().to_owned(),
                probe_args: self
                    .desktop_probe_args
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect(),
            })
        } else {
            None
        };
        Some(DesktopPolicyDoc {
            image: PathBuf::from(self.desktop_image.trim()),
            sha256: if self.desktop_verify == DesktopVerifyMode::Authenticode {
                String::new()
            } else {
                self.desktop_sha256.trim().to_owned()
            },
            verify: self.desktop_verify,
            launch_args,
            close: close.map(|mut c| {
                if self.desktop_verify == DesktopVerifyMode::Authenticode {
                    c.probe_sha256.clear();
                }
                c
            }),
        })
    }

    /// Build typed `RelayConfigDoc` and optional `DesktopPolicyDoc` from current form state.
    pub fn build_draft(&self) -> Result<(RelayConfigDoc, Option<DesktopPolicyDoc>), String> {
        let endpoint: SocketAddr = self
            .endpoint_text
            .trim()
            .parse()
            .map_err(|_| "backend endpoint must be a valid IP:port SocketAddr".to_owned())?;
        if !self.allow_remote_backend && !endpoint.ip().is_loopback() {
            return Err(
                "non-loopback endpoint requires enabling 'allow_remote_backend' first".to_owned(),
            );
        }
        if endpoint.ip().is_unspecified() || endpoint.port() == 0 {
            return Err("backend endpoint must have a non-unspecified IP and non-zero port".into());
        }
        let mut profiles = Vec::with_capacity(self.profiles.len());
        for p in &self.profiles {
            profiles.push(p.to_doc()?);
        }
        let relay = RelayConfigDoc {
            presets: self.presets.clone(),
            default_preset: self.default_preset.clone(),
            schema: 1,
            backends: vec![BackendDoc {
                id: if self.backend_id.trim().is_empty() {
                    "primary".into()
                } else {
                    self.backend_id.trim().to_owned()
                },
                plugin: self.backend_plugin.trim().to_owned(),
                sha256: self.backend_sha256.trim().to_owned(),
                endpoint,
            }],
            models: self.models.clone(),
            profiles,
            routes: self.routes.clone(),
            roles: self.roles.clone(),
        };
        let desktop = self.build_desktop_policy();
        Ok((relay, desktop))
    }
}

#[derive(Clone, Debug)]
pub struct DiagnosticsState {
    pub section: DiagnosticsSectionTab,
    pub report_path: Option<PathBuf>,
    pub report: Option<Report>,
    pub report_error: Option<String>,
    pub logs_result: Option<LogInspectResult>,
    pub logs_error: Option<String>,
    pub logs_level: Option<LogLevel>,
    pub logs_component: String,
    pub logs_run: String,
    pub logs_tail: usize,
}

impl Default for DiagnosticsState {
    fn default() -> Self {
        Self {
            section: DiagnosticsSectionTab::CaptureReport,
            report_path: None,
            report: None,
            report_error: None,
            logs_result: None,
            logs_error: None,
            logs_level: None,
            logs_component: String::new(),
            logs_run: String::new(),
            logs_tail: 100,
        }
    }
}

/// Single-select MCP Owner choice in Setup Wizard Step 3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum McpOwnerChoice {
    Skip,
    SharedPlatform(String),
    StandaloneProvider(String),
}

#[derive(Clone, Debug)]
pub struct SetupWizardState {
    pub active: bool,
    pub auto_prompted: bool,
    pub step: u8,
    // Step 1
    pub backend_plugin: String,
    pub endpoint_text: String,
    pub allow_remote_backend: bool,
    pub desktop_enabled: bool,
    pub desktop_verify: DesktopVerifyMode,
    pub desktop_image: String,
    pub desktop_sha256: String,
    pub desktop_launch_args: String,
    pub desktop_close_enabled: bool,
    pub desktop_window_class: String,
    pub desktop_probe_image: String,
    pub desktop_probe_sha256: String,
    pub desktop_probe_args: String,
    pub desktop_service_status: String,
    pub desktop_service_start: String,
    pub desktop_service_stop: String,
    pub desktop_detect_msg: Option<(bool, String)>,
    pub discovered_models: Vec<DiscoveredModel>,
    pub model_key: String,
    pub discovery_msg: Option<(bool, String)>,
    pub discovery_busy: bool,
    pub discovery_unreachable: bool,
    // Step 2
    pub presets: Vec<StarterPreset>,
    pub selected_preset: usize,
    pub profiles: Vec<ProfileDraft>,
    pub routes: Vec<RouteDoc>,
    pub roles: Vec<RoleDoc>,
    pub validated_plan: Option<ConfigPlan>,
    pub validating_step2: bool,
    pub auto_advance_step2: bool,
    pub step2_msg: Option<(bool, String)>,
    // Step 3
    pub selected_provider: Option<String>,
    pub mcp_owner: McpOwnerChoice,
    pub guided_mcp_confirmed: bool,
    pub step3_preview: Option<IntegrationPreview>,
    pub step3_msg: Option<(bool, String)>,
    // Step 4 (App & Updates — optional, defaults OFF)
    pub update_policy: UpdatePolicy,
    pub planned_update_policy: Option<UpdatePolicy>,
    pub auto_advance_step4: bool,
    pub autostart_enable: bool,
    pub autostart_start_relay: bool,
    pub autostart_delay_secs: u16,
    // Step 5 (Review & Apply)
    pub overwrite_confirmed: bool,
    pub open_benchmarks_after_apply: bool,
    pub show_raw_review_json: bool,
    pub result_msg: Option<(bool, String)>,
}

impl Default for SetupWizardState {
    fn default() -> Self {
        Self {
            active: false,
            auto_prompted: false,
            step: 1,
            backend_plugin: String::new(),
            endpoint_text: String::new(),
            allow_remote_backend: false,
            desktop_enabled: false,
            desktop_verify: default_ui_desktop_verify(),
            desktop_image: String::new(),
            desktop_sha256: String::new(),
            desktop_launch_args: String::new(),
            desktop_close_enabled: false,
            desktop_window_class: String::new(),
            desktop_probe_image: String::new(),
            desktop_probe_sha256: String::new(),
            desktop_probe_args: String::new(),
            desktop_service_status: String::new(),
            desktop_service_start: String::new(),
            desktop_service_stop: String::new(),
            desktop_detect_msg: None,
            discovered_models: Vec::new(),
            model_key: String::new(),
            discovery_msg: None,
            discovery_busy: false,
            discovery_unreachable: false,
            presets: Vec::new(),
            selected_preset: 0,
            profiles: Vec::new(),
            routes: Vec::new(),
            roles: Vec::new(),
            validated_plan: None,
            validating_step2: false,
            auto_advance_step2: false,
            step2_msg: None,
            selected_provider: None,
            mcp_owner: McpOwnerChoice::Skip,
            guided_mcp_confirmed: false,
            step3_preview: None,
            step3_msg: None,
            update_policy: UpdatePolicy::default(),
            planned_update_policy: None,
            auto_advance_step4: false,
            autostart_enable: false,
            autostart_start_relay: false,
            autostart_delay_secs: 5,
            overwrite_confirmed: false,
            open_benchmarks_after_apply: false,
            show_raw_review_json: false,
            result_msg: None,
        }
    }
}

impl SetupWizardState {
    /// Suggest a hardware-tier starter preset index based on detected GPU VRAM (generic heuristic).
    pub fn recommended_preset_index(&self, host: Option<&HostInfo>) -> Option<usize> {
        if self.presets.is_empty() {
            return None;
        }
        let vram_gib = host
            .and_then(|h| h.gpu_vram_total_bytes)
            .map(|b| (b as f64) / (1024.0 * 1024.0 * 1024.0))?;
        let target_id = if vram_gib >= 22.0 {
            "high-vram-dual"
        } else if vram_gib >= 15.0 {
            "balanced-dual"
        } else {
            "standard-single"
        };
        self.presets.iter().position(|p| p.id == target_id)
    }
    /// Compute the effective provider target for Step 3: when a shared platform host owns MCP,
    /// the LLM provider is automatically scoped to `Provider` (avoiding duplicate MCP registration).
    pub fn effective_provider_target(&self) -> ProviderTarget {
        match (&self.selected_provider, &self.mcp_owner) {
            (Some(prov), McpOwnerChoice::StandaloneProvider(owner)) if prov == owner => {
                ProviderTarget::All
            }
            _ => ProviderTarget::Provider,
        }
    }

    /// Populate editable Step 2 profiles/routes/roles from a backend-supplied `StarterPreset`.
    pub fn apply_starter_preset(&mut self, idx: usize) {
        let Some(preset) = self.presets.get(idx) else {
            return;
        };
        self.selected_preset = idx;
        self.profiles = preset
            .profiles
            .iter()
            .map(|p| {
                let map = p.settings.as_object().cloned().unwrap_or_default();
                let raw_json =
                    serde_json::to_string_pretty(&Value::Object(map.clone())).unwrap_or_default();
                ProfileDraft {
                    id: p.id.clone(),
                    model: "baseline".into(),
                    backend: "primary".into(),
                    context: p.context,
                    max_parallel: p.max_parallel.max(1),
                    unified_kv_cache: p.unified_kv_cache,
                    switch_grace_ms: p.switch_grace_ms,
                    settings_map: map,
                    raw_json,
                    use_raw_json: false,
                }
            })
            .collect();
        self.routes = preset
            .routes
            .iter()
            .map(|r| RouteDoc {
                id: r.id.clone(),
                profile: r.profile.clone(),
                input_limit: r.input_limit,
                output_cap: r.output_cap,
            })
            .collect();
        self.roles = preset
            .roles
            .iter()
            .map(|r| RoleDoc {
                id: r.id.clone(),
                route: r.route.clone(),
            })
            .collect();
        self.validated_plan = None;
        self.step2_msg = None;
    }

    /// Build the draft local desktop supervision policy from Step 1 fields, if enabled.
    pub fn build_desktop_policy(&self) -> Option<DesktopPolicyDoc> {
        if self.allow_remote_backend
            || !self.desktop_enabled
            || self.desktop_image.trim().is_empty()
        {
            return None;
        }
        let launch_args: Vec<String> = self
            .desktop_launch_args
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        let close = if self.desktop_close_enabled && !self.desktop_probe_image.trim().is_empty() {
            let service = if !self.desktop_service_status.trim().is_empty()
                && !self.desktop_service_start.trim().is_empty()
            {
                let stop: Vec<String> = self
                    .desktop_service_stop
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
                Some(ServicePolicyDoc {
                    status_args: self
                        .desktop_service_status
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect(),
                    start_args: self
                        .desktop_service_start
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect(),
                    stop_args: (!stop.is_empty()).then_some(stop),
                })
            } else {
                None
            };
            Some(ClosePolicyDoc {
                window_class: (!self.desktop_window_class.trim().is_empty())
                    .then(|| self.desktop_window_class.trim().to_owned()),
                service,
                probe_image: PathBuf::from(self.desktop_probe_image.trim()),
                probe_sha256: self.desktop_probe_sha256.trim().to_owned(),
                probe_args: self
                    .desktop_probe_args
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect(),
            })
        } else {
            None
        };
        Some(DesktopPolicyDoc {
            image: PathBuf::from(self.desktop_image.trim()),
            sha256: if self.desktop_verify == DesktopVerifyMode::Authenticode {
                String::new()
            } else {
                self.desktop_sha256.trim().to_owned()
            },
            verify: self.desktop_verify,
            launch_args,
            close: close.map(|mut c| {
                if self.desktop_verify == DesktopVerifyMode::Authenticode {
                    c.probe_sha256.clear();
                }
                c
            }),
        })
    }

    pub fn build_setup_draft(
        &self,
        discovered: &[DiscoveredPlugin],
    ) -> Result<(RelayConfigDoc, Option<DesktopPolicyDoc>), String> {
        let endpoint: SocketAddr = self
            .endpoint_text
            .trim()
            .parse()
            .map_err(|_| "backend endpoint must be a valid IP:port SocketAddr".to_owned())?;
        if !self.allow_remote_backend && !endpoint.ip().is_loopback() {
            return Err("non-loopback endpoint requires enabling allow_remote_backend".into());
        }
        if self.model_key.trim().is_empty() {
            return Err("enter or discover a model key first".into());
        }
        let plugin = discovered
            .iter()
            .find(|p| p.id == self.backend_plugin)
            .ok_or_else(|| "select a pinned backend plugin first".to_owned())?;
        let exe_sha = plugin
            .pinned_executable_sha256
            .clone()
            .or_else(|| plugin.executable_sha256.clone())
            .ok_or_else(|| "selected backend plugin is missing executable SHA-256".to_owned())?;
        let mut profiles = Vec::with_capacity(self.profiles.len());
        for p in &self.profiles {
            profiles.push(p.to_doc()?);
        }
        let relay = RelayConfigDoc {
            presets: Vec::new(),
            default_preset: None,
            schema: 1,
            backends: vec![BackendDoc {
                id: "primary".into(),
                plugin: self.backend_plugin.clone(),
                sha256: exe_sha,
                endpoint,
            }],
            models: vec![ModelDoc {
                id: "baseline".into(),
                key: self.model_key.trim().to_owned(),
            }],
            profiles,
            routes: self.routes.clone(),
            roles: self.roles.clone(),
        };
        let desktop = self.build_desktop_policy();
        Ok((relay, desktop))
    }
}

/// Commands dispatched off the UI thread to the bounded background worker.
#[derive(Clone, Debug)]
pub enum WorkerCommand {
    SetPreset(Option<String>),
    Inspect,
    LoadOverviewExtras,
    Start {
        port: u16,
    },
    StartAfterDelay {
        port: u16,
        delay_secs: u16,
    },
    Stop {
        run_id: String,
    },
    Restart {
        run_id: String,
        fallback_port: u16,
    },
    Diagnostics {
        run_id: String,
        op: DiagOp,
    },
    RefreshProjectsBadge,
    RunDoctor {
        port: u16,
        relay_running: bool,
    },
    // Projects tab
    LoadProjects,
    PrepareSkills {
        action: SkillsAction,
        options: SkillsOptions,
        for_confirm: bool,
    },
    CommitSkills {
        action: SkillsAction,
        options: SkillsOptions,
    },
    ForgetProject {
        state_dir: PathBuf,
        project: PathBuf,
    },
    LoadProjectSettings {
        project: PathBuf,
        preferred_scope: Option<SettingsScope>,
    },
    PlanProjectSettings {
        project: PathBuf,
        scope: SettingsScope,
        proposed: ProjectSettings,
    },
    ApplyProjectSettings {
        project: PathBuf,
        scope: SettingsScope,
        proposed: ProjectSettings,
        proposal_hash: String,
    },
    // Settings & Setup
    LoadSettingsData,
    LoadBackendSchema {
        plugin_id: String,
    },
    ResolveHostname {
        hostname: String,
        default_port: u16,
    },
    HashExecutable {
        path: PathBuf,
        target: HashTarget,
    },
    AutoDetectDesktop {
        preset: DesktopAutoConfigSpec,
        endpoint: Option<SocketAddr>,
        for_setup: bool,
    },
    PlanConfig {
        relay: RelayConfigDoc,
        allow_remote_backend: bool,
        cancel_mode: modelrelay_core::CancelMode,
        desktop: Option<DesktopPolicyDoc>,
        update: Option<UpdatePolicy>,
        for_setup: bool,
    },
    ApplyConfig {
        plan: ConfigPlan,
        stop_run_id: Option<String>,
        start_after_port: Option<u16>,
        for_setup: bool,
        setup_provider: Option<ProviderOptions>,
        setup_autostart: Option<AutostartOptions>,
    },
    RollbackConfig,
    // Integrations
    PrepareIntegration {
        action: ProviderAction,
        options: ProviderOptions,
        for_confirm: bool,
        for_setup: bool,
    },
    CommitIntegration {
        action: ProviderAction,
        options: ProviderOptions,
    },
    // Plugins & Pins
    PinPlugin {
        plugin_id: String,
        pin: bool,
    },
    // Login Companion (D03)
    LoadAutostartStatus,
    PrepareAutostart {
        action: AutostartAction,
        options: AutostartOptions,
        for_confirm: bool,
    },
    CommitAutostart {
        action: AutostartAction,
        options: AutostartOptions,
    },
    // Diagnostics & Logs
    LoadDiagnosticsReport {
        path: Option<PathBuf>,
    },
    LoadLogs {
        query: LogQuery,
    },
    // Backend model discovery probes (shared by Setup Wizard and Settings)
    DiscoverModels {
        plugin_id: String,
        endpoint: SocketAddr,
        allow_remote_backend: bool,
        for_setup: bool,
    },
    LaunchBackendAndDiscover {
        plugin_id: String,
        endpoint: SocketAddr,
        desktop: DesktopPolicyDoc,
        for_setup: bool,
    },
    LoadStarterPresets {
        plugin_id: String,
    },
    // Benchmarks tab (non-blocking dedicated runner)
    LoadBenchmarksData,
    PreviewBenchmark {
        spec: BenchSpec,
    },
    StartBenchmark {
        spec: BenchSpec,
        goal: RankGoal,
    },
    CancelBenchmark,
    LoadBenchmarkSummary {
        path: PathBuf,
    },
    CompareBenchmarks {
        baseline: String,
        candidate: String,
        tolerance_pct: Option<f64>,
    },
    SetBenchmarkBaseline {
        name: String,
        run_ref: String,
    },
    PlanBenchmarkPromote {
        run_ref: String,
        options: PromoteOptions,
    },
    ApplyBenchmarkPromote {
        run_ref: String,
        options: PromoteOptions,
    },
    StartAgenticBenchmark {
        options: AgenticRunOptions,
    },
    FinishGuidedAgentic,
    // Release updates
    LoadUpdateStatus,
    CheckForUpdates {
        channel: Option<UpdateChannel>,
    },
    PlanUpdate {
        channel: Option<UpdateChannel>,
    },
    ApplyUpdate {
        channel: Option<UpdateChannel>,
    },
    PlanUpdateRollback,
    ApplyUpdateRollback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HashTarget {
    SettingsDesktop,
    SettingsProbe,
    SetupDesktop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedDesktopConfig {
    pub image: PathBuf,
    pub sha256: String,
    pub authenticode_supported: bool,
    pub launch_args: String,
    pub window_class: String,
    pub probe_image: Option<PathBuf>,
    pub probe_sha256: Option<String>,
    pub probe_args: String,
    pub service_status: String,
    pub service_start: String,
    pub service_stop: String,
}

/// Completion messages returned asynchronously from the background worker.
#[derive(Clone, Debug)]
pub enum WorkerEvent {
    PresetAdvisory(Option<String>),
    Snapshot {
        snapshot: RelaySnapshot,
        finished_op: Option<LifecycleOp>,
        notice: Option<String>,
        error: Option<String>,
    },
    ProjectsBadge(ProjectsBadge),
    DoctorFinished {
        ok: bool,
        message: String,
        report: DoctorReport,
    },
    OverviewExtrasLoaded {
        host: HostInfo,
        sample: Sample,
        recent_logs: Vec<LogRecord>,
        integration_statuses: Vec<(String, String, String)>,
    },
    ProjectsLoaded(Result<Vec<ManagedProjectSummary>, String>),
    SkillsPrepared {
        action: SkillsAction,
        options: SkillsOptions,
        for_confirm: bool,
        result: Result<SkillsPreview, String>,
    },
    SkillsCommitted(Result<String, String>),
    ProjectForgotten(Result<String, String>),
    ProjectSettingsLoaded {
        preferred_scope: Option<SettingsScope>,
        result: Result<LoadedProjectSettings, String>,
    },
    ProjectSettingsPlanned(Result<ProjectSettingsPlan, String>),
    ProjectSettingsApplied {
        project: PathBuf,
        scope: SettingsScope,
        result: Result<String, String>,
    },
    SettingsDataLoaded {
        config: Result<Option<LoadedOperatorConfig>, String>,
        can_rollback: bool,
        plugins: Result<Vec<DiscoveredPlugin>, String>,
    },
    BackendSchemaLoaded {
        plugin_id: String,
        result: Result<SettingsSchemaReply, String>,
    },
    HostnameResolved(Result<SocketAddr, String>),
    ExecutableHashed {
        target: HashTarget,
        path: PathBuf,
        result: Result<String, String>,
    },
    DesktopAutoDetected {
        for_setup: bool,
        result: Result<DetectedDesktopConfig, String>,
    },
    ConfigPlanned {
        for_setup: bool,
        result: Result<ConfigPlan, String>,
    },
    ConfigApplied {
        for_setup: bool,
        result: Result<String, String>,
    },
    ConfigRolledBack(Result<String, String>),
    IntegrationPrepared {
        action: ProviderAction,
        options: ProviderOptions,
        for_confirm: bool,
        for_setup: bool,
        result: Result<IntegrationPreview, String>,
    },
    IntegrationCommitted(Result<String, String>),
    PluginPinUpdated {
        result: Result<String, String>,
        plugins: Result<Vec<DiscoveredPlugin>, String>,
    },
    AutostartStatusLoaded(Result<AutostartPreview, String>),
    AutostartPrepared {
        action: AutostartAction,
        options: AutostartOptions,
        for_confirm: bool,
        result: Result<AutostartPreview, String>,
    },
    AutostartCommitted {
        result: Result<String, String>,
        status: Result<AutostartPreview, String>,
    },
    DiagnosticsReportLoaded {
        path: Option<PathBuf>,
        result: Result<Option<Report>, String>,
    },
    LogsLoaded(Result<LogInspectResult, String>),
    ModelsDiscovered {
        for_setup: bool,
        result: Result<Vec<DiscoveredModel>, String>,
        unreachable: bool,
    },
    StarterPresetsLoaded(Result<Vec<StarterPreset>, String>),
    // Benchmarks events
    BenchmarksDataLoaded {
        discovery: Result<EnvironmentDiscovery, String>,
        runs: Result<Vec<RunIndexEntry>, String>,
    },
    BenchmarkPlanned(Result<BenchmarkPreviewState, String>),
    BenchmarkProgress(RunProgress),
    BenchmarkFinished(Result<(PathBuf, RunSummary), String>),
    BenchmarkSummaryLoaded(Result<RunSummary, String>),
    BenchmarkCompared(Result<CompareReport, String>),
    BenchmarkBaselineUpdated(Result<String, String>),
    BenchmarkPromotePlanned(Result<BenchmarkPromotePreviewState, String>),
    BenchmarkPromoteApplied(Result<String, String>),
    AgenticProgressUpdate(AgenticProgress),
    AgenticFinished(Result<(PathBuf, RunSummary), String>),
    // Release updates
    UpdateStatusLoaded {
        status: Result<UpdateStatus, String>,
        advisories: DownstreamAdvisories,
    },
    UpdateCheckFinished(Result<UpdateCheckResult, String>),
    UpdatePlanReady(Result<UpdatePlan, String>),
    UpdateRollbackPlanReady(Result<RollbackPlan, String>),
    UpdateProgress(UpdateProgress),
    UpdateHandoffReady(Result<UpdateHandoffResult, String>),
}

/// Intents produced by UI widgets and handled deterministically by `AppState`.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum UiAction {
    SetPreset(Option<String>),
    Refresh,
    Start,
    Stop,
    Restart,
    Diagnostics(DiagOp),
    RunDoctor,
    OpenTab(Tab),
    OpenSettingsSection(SettingsSectionTab),
    OpenDiagnosticsSection(DiagnosticsSectionTab),
    OpenSetupWizard,
    CloseSetupWizard,
    OpenUpdateModal,
    ClosePopover,
    HideMainWindow,
    QuitTray,
    Enqueue(WorkerCommand),
}

#[derive(Clone, Debug, Default)]
pub struct UpdateUiState {
    pub status: Option<UpdateStatus>,
    pub check_result: Option<UpdateCheckResult>,
    pub plan: Option<UpdatePlan>,
    pub rollback_plan: Option<RollbackPlan>,
    pub advisories: DownstreamAdvisories,
    pub advisories_dismissed: bool,
    pub modal_open: bool,
    pub rollback_modal_open: bool,
    pub busy: bool,
    pub progress: Option<UpdateProgress>,
    pub msg: Option<(bool, String)>,
}

impl UpdateUiState {
    pub fn available_update_version(&self) -> Option<&str> {
        self.check_result
            .as_ref()
            .filter(|c| c.availability == UpdateAvailability::UpdateAvailable)
            .map(|c| c.available_version.as_str())
    }
}

pub struct AppState {
    pub install_dir: PathBuf,
    pub port: u16,
    pub prefs: UiPrefs,
    pub os_dark: bool,
    pub snapshot: RelaySnapshot,
    pub pending: Option<LifecycleOp>,
    pub projects_badge: ProjectsBadge,
    pub preset_advisory: Option<String>,
    pub last_notice: Option<String>,
    pub last_error: Option<String>,
    pub doctor_result: Option<(bool, String)>,
    pub doctor_report: Option<DoctorReport>,
    pub doctor_modal_open: bool,
    pub host_info: Option<HostInfo>,
    pub hw_sample: Option<Sample>,
    pub recent_logs: Vec<LogRecord>,
    pub integration_statuses: Vec<(String, String, String)>,
    pub active_tab: Tab,
    pub main_visible: bool,
    pub popover_open: bool,
    pub popover_anchor: Option<TrayAnchor>,
    pub quit_requested: bool,
    pub projects: ProjectsState,
    pub settings: SettingsState,
    pub benchmarks: BenchmarksState,
    pub diagnostics: DiagnosticsState,
    pub setup: SetupWizardState,
    pub updates: UpdateUiState,
    pub login_start: Option<LoginStartConfig>,
}

impl AppState {
    pub fn new(install_dir: PathBuf, cli_port: Option<u16>, prefs: UiPrefs, os_dark: bool) -> Self {
        let port = prefs.effective_port(cli_port);
        let settings = SettingsState {
            port_text: port.to_string(),
            integration_relay_url: format!("http://127.0.0.1:{port}/v1"),
            ..SettingsState::default()
        };
        Self {
            install_dir,
            port,
            prefs,
            os_dark,
            snapshot: RelaySnapshot::Checking,
            pending: Some(LifecycleOp::Refresh),
            projects_badge: ProjectsBadge::default(),
            preset_advisory: None,
            last_notice: None,
            last_error: None,
            doctor_result: None,
            doctor_report: None,
            doctor_modal_open: false,
            host_info: None,
            hw_sample: None,
            recent_logs: Vec::new(),
            integration_statuses: Vec::new(),
            active_tab: Tab::Overview,
            main_visible: false,
            popover_open: false,
            popover_anchor: None,
            quit_requested: false,
            projects: ProjectsState::default(),
            settings,
            benchmarks: BenchmarksState::default(),
            diagnostics: DiagnosticsState::default(),
            setup: SetupWizardState::default(),
            updates: UpdateUiState::default(),
            login_start: None,
        }
    }

    /// Arm one-shot login companion auto-start (`--login --start-relay`).
    /// Fires at most once after initial `Inspect` if relay is `Stopped` or `RecoveryRequired`.
    pub fn with_login_start(mut self, delay_secs: u16) -> Self {
        self.login_start = Some(LoginStartConfig {
            delay_secs,
            triggered: false,
        });
        self
    }

    pub fn is_mutating(&self) -> bool {
        self.pending.is_some_and(LifecycleOp::is_mutating)
    }

    pub fn is_busy_poll(&self) -> bool {
        self.main_visible
            || self.popover_open
            || self.pending.is_some()
            || matches!(
                &self.snapshot,
                RelaySnapshot::Running(s) if s.active > 0 || s.queued > 0 || s.draining
            )
    }

    pub fn poll_interval_secs(&self) -> u64 {
        if self.is_busy_poll() { 2 } else { 5 }
    }

    pub fn can_quit(&self) -> bool {
        !self.is_mutating()
    }

    pub fn can_start(&self) -> bool {
        self.pending.is_none()
            && matches!(
                self.snapshot,
                RelaySnapshot::Stopped | RelaySnapshot::RecoveryRequired
            )
    }

    pub fn can_stop(&self) -> bool {
        self.pending.is_none() && matches!(&self.snapshot, RelaySnapshot::Running(s) if !s.draining)
    }

    pub fn can_restart(&self) -> bool {
        self.pending.is_none()
            && matches!(&self.snapshot, RelaySnapshot::Running(s) if !s.draining && !s.blocked)
    }

    /// Safe config apply state:
    /// - Stopped / Unconfigured => direct `Backup & Apply` allowed
    /// - Running & Idle (active == 0 && queued == 0 && !draining) => `Stop Relay, Backup & Apply` allowed
    /// - Busy or Draining => disabled fail-closed
    pub fn config_apply_mode(&self) -> ConfigApplyMode {
        if self.pending.is_some() {
            return ConfigApplyMode::Disabled("Another lifecycle operation is in progress.");
        }
        match &self.snapshot {
            RelaySnapshot::Stopped
            | RelaySnapshot::Unconfigured
            | RelaySnapshot::RecoveryRequired => ConfigApplyMode::DirectStopped,
            RelaySnapshot::Running(s) if !s.draining && s.active == 0 && s.queued == 0 => {
                ConfigApplyMode::StopThenApply(s.run_id.clone())
            }
            RelaySnapshot::Running(_) => ConfigApplyMode::Disabled(
                "Wait for active/queued requests to finish or stop the relay before applying config changes.",
            ),
            RelaySnapshot::Checking | RelaySnapshot::Unknown(_) => ConfigApplyMode::Disabled(
                "Wait for verified relay status before applying configuration changes.",
            ),
        }
    }

    pub fn can_rollback_config(&self) -> bool {
        self.settings.can_rollback
            && matches!(self.config_apply_mode(), ConfigApplyMode::DirectStopped)
    }

    pub fn diagnostics_phase(&self) -> Option<&str> {
        match &self.snapshot {
            RelaySnapshot::Running(s) if !s.draining && !s.diagnostics.is_empty() => {
                s.diagnostics.split_whitespace().next()
            }
            _ => None,
        }
    }

    pub fn can_start_diagnostics(&self) -> bool {
        self.pending.is_none()
            && matches!(
                self.diagnostics_phase(),
                Some("off" | "stopped" | "exported" | "failed" | "export_failed")
            )
    }

    pub fn can_stop_diagnostics(&self) -> bool {
        self.pending.is_none() && matches!(self.diagnostics_phase(), Some("starting" | "recording"))
    }

    pub fn can_export_diagnostics(&self) -> bool {
        self.pending.is_none()
            && matches!(self.diagnostics_phase(), Some("stopped" | "export_failed"))
    }

    pub fn can_switch_preset(&self) -> bool {
        self.pending.is_none()
            && matches!(&self.snapshot, RelaySnapshot::Running(s)
            if !s.available_presets.is_empty() && s.active == 0 && s.queued == 0 && !s.draining && !s.blocked)
    }

    pub fn active_run_id(&self) -> Option<String> {
        match &self.snapshot {
            RelaySnapshot::Running(s) => Some(s.run_id.clone()),
            _ => None,
        }
    }

    /// Derive actual verified tray label, icon state, and bounded UTF-16 tooltip.
    pub fn tray_summary(&self) -> TraySummary {
        let recovering = matches!(self.snapshot, RelaySnapshot::RecoveryRequired);
        if let Some(op) = self.pending
            && (op.is_mutating() || matches!(self.snapshot, RelaySnapshot::Checking))
        {
            let label = op.pending_label(recovering).to_owned();
            let tooltip = format_tooltip(&label, &self.snapshot, false);
            return TraySummary {
                label,
                icon: TrayIconState::Pending,
                tooltip,
            };
        }
        let (label, icon) = match &self.snapshot {
            RelaySnapshot::Checking => ("Checking".into(), TrayIconState::Pending),
            RelaySnapshot::Unconfigured => ("Setup required".into(), TrayIconState::Stopped),
            RelaySnapshot::Stopped => ("Stopped".into(), TrayIconState::Stopped),
            RelaySnapshot::RecoveryRequired => ("Recovery required".into(), TrayIconState::Error),
            RelaySnapshot::Unknown(_) => ("Unknown".into(), TrayIconState::Error),
            RelaySnapshot::Running(s) => {
                let phase = control::format_phase(
                    s.phase,
                    s.active_profile.as_deref(),
                    s.load_progress,
                    s.phase_chunks,
                    s.phase_elapsed_ms,
                    s.active,
                );
                if s.draining {
                    ("Draining".into(), TrayIconState::Pending)
                } else if s.blocked {
                    ("Blocked".into(), TrayIconState::Error)
                } else if s.active > 0 || s.queued > 0 {
                    let lbl = match phase {
                        Some(p) => format!("Busy ({p})"),
                        None => "Busy".into(),
                    };
                    (lbl, TrayIconState::Busy)
                } else {
                    ("Running".into(), TrayIconState::Running)
                }
            }
        };
        let tooltip = format_tooltip(&label, &self.snapshot, true);
        TraySummary {
            label,
            icon,
            tooltip,
        }
    }

    /// Handle an asynchronous OS tray event, returning any worker commands to enqueue.
    pub fn handle_tray_event(&mut self, event: TrayEvent) -> Vec<WorkerCommand> {
        let mut cmds = Vec::new();
        match event {
            TrayEvent::LeftClick(anchor) | TrayEvent::RightClick(anchor) => {
                if self.popover_open {
                    self.popover_open = false;
                } else {
                    self.popover_anchor = Some(anchor);
                    self.popover_open = true;
                    if self.pending.is_none() {
                        cmds.push(WorkerCommand::Inspect);
                    }
                    cmds.push(WorkerCommand::RefreshProjectsBadge);
                }
            }
            TrayEvent::DoubleClick | TrayEvent::FocusMainWindow => {
                self.popover_open = false;
                self.main_visible = true;
                if matches!(self.snapshot, RelaySnapshot::Unconfigured) && !self.setup.active {
                    self.setup.active = true;
                    self.setup.step = 1;
                    cmds.push(WorkerCommand::LoadSettingsData);
                }
                if self.pending.is_none() {
                    cmds.push(WorkerCommand::Inspect);
                }
                cmds.extend(self.tab_enter_commands(self.active_tab));
            }
            TrayEvent::TaskbarRestored => {}
            TrayEvent::QuitRequested => {
                if self.can_quit() {
                    self.quit_requested = true;
                }
            }
        }
        cmds
    }

    fn tab_enter_commands(&self, tab: Tab) -> Vec<WorkerCommand> {
        match tab {
            Tab::Overview => vec![
                WorkerCommand::LoadSettingsData,
                WorkerCommand::LoadAutostartStatus,
                WorkerCommand::RefreshProjectsBadge,
                WorkerCommand::LoadOverviewExtras,
            ],
            Tab::Projects => vec![WorkerCommand::LoadProjects, WorkerCommand::LoadSettingsData],
            Tab::Settings => vec![
                WorkerCommand::LoadSettingsData,
                WorkerCommand::LoadAutostartStatus,
            ],
            Tab::Benchmarks => vec![WorkerCommand::LoadBenchmarksData],
            Tab::Diagnostics => vec![
                WorkerCommand::LoadDiagnosticsReport {
                    path: self.diagnostics.report_path.clone(),
                },
                WorkerCommand::LoadLogs {
                    query: LogQuery {
                        tail: self.diagnostics.logs_tail,
                        min_level: self.diagnostics.logs_level,
                        component: (!self.diagnostics.logs_component.trim().is_empty())
                            .then(|| self.diagnostics.logs_component.trim().to_owned()),
                        run_id: (!self.diagnostics.logs_run.trim().is_empty())
                            .then(|| self.diagnostics.logs_run.trim().to_owned()),
                        file: None,
                    },
                },
            ],
        }
    }

    /// Handle a user UI action, returning zero or more worker commands to dispatch.
    pub fn handle_action(&mut self, action: UiAction) -> Vec<WorkerCommand> {
        match action {
            UiAction::Refresh => {
                if self.pending.is_none() {
                    self.pending = Some(LifecycleOp::Refresh);
                    vec![WorkerCommand::Inspect]
                } else {
                    Vec::new()
                }
            }
            UiAction::Start => {
                if self.can_start() {
                    self.last_error = None;
                    self.last_notice = None;
                    self.pending = Some(LifecycleOp::Start);
                    vec![WorkerCommand::Start { port: self.port }]
                } else {
                    Vec::new()
                }
            }
            UiAction::Stop => {
                if self.can_stop()
                    && let Some(run_id) = self.active_run_id()
                {
                    self.last_error = None;
                    self.last_notice = None;
                    self.pending = Some(LifecycleOp::Stop);
                    vec![WorkerCommand::Stop { run_id }]
                } else {
                    Vec::new()
                }
            }
            UiAction::Restart => {
                if self.can_restart()
                    && let Some(run_id) = self.active_run_id()
                {
                    self.last_error = None;
                    self.last_notice = None;
                    self.pending = Some(LifecycleOp::Restart);
                    vec![WorkerCommand::Restart {
                        run_id,
                        fallback_port: self.port,
                    }]
                } else {
                    Vec::new()
                }
            }
            UiAction::SetPreset(id) => {
                if !self.can_switch_preset() {
                    return Vec::new();
                }
                self.pending = Some(LifecycleOp::SetPreset);
                self.last_error = None;
                vec![WorkerCommand::SetPreset(id)]
            }
            UiAction::Diagnostics(op) => {
                let allowed = match op {
                    DiagOp::Standard | DiagOp::Detailed => self.can_start_diagnostics(),
                    DiagOp::Stop => self.can_stop_diagnostics(),
                    DiagOp::Export => self.can_export_diagnostics(),
                    DiagOp::Status => self.pending.is_none(),
                };
                if allowed && let Some(run_id) = self.active_run_id() {
                    self.last_error = None;
                    self.pending = Some(LifecycleOp::Diagnostics(op));
                    vec![WorkerCommand::Diagnostics { run_id, op }]
                } else {
                    Vec::new()
                }
            }
            UiAction::RunDoctor => {
                if self.pending.is_none() {
                    self.pending = Some(LifecycleOp::Doctor);
                    let (port, relay_running) = match &self.snapshot {
                        RelaySnapshot::Running(s) => (s.listener.port(), true),
                        _ => (self.port, false),
                    };
                    vec![WorkerCommand::RunDoctor {
                        port,
                        relay_running,
                    }]
                } else {
                    Vec::new()
                }
            }
            UiAction::OpenTab(tab) => {
                self.active_tab = tab;
                self.setup.active = false;
                self.popover_open = false;
                self.main_visible = true;
                self.tab_enter_commands(tab)
            }
            UiAction::OpenSettingsSection(sec) => {
                self.active_tab = Tab::Settings;
                self.settings.section = sec;
                self.setup.active = false;
                self.popover_open = false;
                self.main_visible = true;
                self.tab_enter_commands(Tab::Settings)
            }
            UiAction::OpenDiagnosticsSection(sec) => {
                self.active_tab = Tab::Diagnostics;
                self.diagnostics.section = sec;
                self.setup.active = false;
                self.popover_open = false;
                self.main_visible = true;
                self.tab_enter_commands(Tab::Diagnostics)
            }
            UiAction::OpenSetupWizard => {
                self.setup.active = true;
                self.setup.step = 1;
                self.setup.discovery_busy = false;
                self.setup.discovery_unreachable = false;
                self.setup.validating_step2 = false;
                self.setup.auto_advance_step2 = false;
                self.setup.guided_mcp_confirmed = false;
                self.setup.update_policy = if self.settings.loaded.is_some() {
                    self.settings.update_policy.clone()
                } else {
                    UpdatePolicy::default()
                };
                self.setup.planned_update_policy = None;
                self.setup.auto_advance_step4 = false;
                self.setup.autostart_enable = false;
                self.setup.autostart_start_relay = false;
                self.setup.autostart_delay_secs = 5;
                self.setup.overwrite_confirmed = false;
                self.setup.open_benchmarks_after_apply = false;
                self.setup.show_raw_review_json = false;
                self.setup.result_msg = None;
                self.popover_open = false;
                self.main_visible = true;
                vec![
                    WorkerCommand::LoadSettingsData,
                    WorkerCommand::LoadAutostartStatus,
                    WorkerCommand::LoadOverviewExtras,
                ]
            }
            UiAction::CloseSetupWizard => {
                self.setup.active = false;
                self.active_tab = Tab::Overview;
                vec![WorkerCommand::Inspect, WorkerCommand::LoadSettingsData]
            }
            UiAction::OpenUpdateModal => {
                self.updates.modal_open = true;
                self.updates.busy = true;
                self.updates.msg = None;
                self.updates.plan = None;
                self.popover_open = false;
                self.main_visible = true;
                vec![WorkerCommand::PlanUpdate {
                    channel: Some(self.settings.update_policy.channel),
                }]
            }
            UiAction::ClosePopover => {
                self.popover_open = false;
                Vec::new()
            }
            UiAction::HideMainWindow => {
                self.main_visible = false;
                Vec::new()
            }
            UiAction::QuitTray => {
                if self.can_quit() {
                    self.popover_open = false;
                    self.quit_requested = true;
                }
                Vec::new()
            }
            UiAction::Enqueue(cmd) => {
                match &cmd {
                    WorkerCommand::ApplyConfig { .. } => {
                        self.pending = Some(LifecycleOp::ApplyConfig);
                    }
                    WorkerCommand::RollbackConfig => {
                        self.pending = Some(LifecycleOp::RollbackConfig);
                    }
                    WorkerCommand::LoadProjects => {
                        self.projects.loading = true;
                    }
                    WorkerCommand::LoadAutostartStatus => {
                        self.settings.autostart.loading = true;
                    }
                    WorkerCommand::LoadBenchmarksData => {
                        self.benchmarks.loading = true;
                    }
                    WorkerCommand::StartBenchmark { .. }
                    | WorkerCommand::StartAgenticBenchmark { .. } => {
                        self.benchmarks.running = true;
                        self.benchmarks.notice = None;
                    }
                    WorkerCommand::DiscoverModels { for_setup, .. } => {
                        if *for_setup {
                            self.setup.discovery_busy = true;
                            self.setup.discovery_unreachable = false;
                            self.setup.discovery_msg =
                                Some((true, "Querying installed local models…".into()));
                        } else {
                            self.settings.discovery_busy = true;
                            self.settings.discovery_unreachable = false;
                            self.settings.discovery_msg =
                                Some((true, "Querying installed local models…".into()));
                        }
                    }
                    WorkerCommand::LaunchBackendAndDiscover { for_setup, .. } => {
                        if *for_setup {
                            self.setup.discovery_busy = true;
                            self.setup.discovery_unreachable = false;
                            self.setup.discovery_msg = Some((
                                true,
                                "Starting local backend app and querying models…".into(),
                            ));
                        } else {
                            self.settings.discovery_busy = true;
                            self.settings.discovery_unreachable = false;
                            self.settings.discovery_msg = Some((
                                true,
                                "Starting local backend app and querying models…".into(),
                            ));
                        }
                    }
                    _ => {}
                }
                vec![cmd]
            }
        }
    }

    pub fn apply_worker_event(&mut self, event: WorkerEvent) -> Vec<WorkerCommand> {
        let mut followup = Vec::new();
        match event {
            WorkerEvent::PresetAdvisory(message) => self.preset_advisory = message,
            WorkerEvent::Snapshot {
                snapshot,
                finished_op,
                notice,
                error,
            } => {
                if matches!(snapshot, RelaySnapshot::Unconfigured) && !self.setup.auto_prompted {
                    self.setup.auto_prompted = true;
                    self.setup.active = true;
                    self.setup.step = 1;
                }
                self.snapshot = snapshot;
                if finished_op.is_none() || self.pending == finished_op {
                    self.pending = None;
                }
                if notice.is_some() {
                    self.last_notice = notice;
                }
                self.last_error = error;
                if finished_op == Some(LifecycleOp::Refresh)
                    && let Some(ref mut cfg) = self.login_start
                    && !cfg.triggered
                {
                    cfg.triggered = true;
                    if self.pending.is_none()
                        && matches!(
                            self.snapshot,
                            RelaySnapshot::Stopped | RelaySnapshot::RecoveryRequired
                        )
                    {
                        self.last_error = None;
                        self.last_notice = None;
                        self.pending = Some(LifecycleOp::Start);
                        followup.push(WorkerCommand::StartAfterDelay {
                            port: self.port,
                            delay_secs: cfg.delay_secs,
                        });
                    }
                }
            }
            WorkerEvent::ProjectsBadge(badge) => {
                self.projects_badge = badge;
            }
            WorkerEvent::DoctorFinished {
                ok,
                message,
                report,
            } => {
                if self.pending == Some(LifecycleOp::Doctor) {
                    self.pending = None;
                }
                self.doctor_result = Some((ok, message));
                self.doctor_report = Some(report);
                self.doctor_modal_open = true;
            }
            WorkerEvent::OverviewExtrasLoaded {
                host,
                sample,
                recent_logs,
                integration_statuses,
            } => {
                self.host_info = Some(host);
                self.hw_sample = Some(sample);
                self.recent_logs = recent_logs;
                self.integration_statuses = integration_statuses;
            }
            WorkerEvent::ProjectsLoaded(res) => {
                self.projects.loading = false;
                match res {
                    Ok(list) => {
                        self.projects.projects = list;
                    }
                    Err(e) => {
                        self.projects.status_msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::SkillsPrepared {
                action,
                options,
                for_confirm,
                result,
            } => {
                self.projects.add_busy = false;
                match result {
                    Ok(preview) => {
                        self.projects.add_modal_open = false;
                        self.projects.add_error = None;
                        if for_confirm {
                            self.projects.pending_confirm = Some(PendingSkillConfirm {
                                action,
                                options,
                                preview,
                            });
                            self.projects.selected_preview = None;
                        } else {
                            self.projects.pending_confirm = None;
                            self.projects.selected_preview = Some(preview);
                        }
                        self.projects.status_msg = None;
                    }
                    Err(e) => {
                        self.projects.pending_confirm = None;
                        if self.projects.add_modal_open {
                            self.projects.add_error = Some(e);
                        } else {
                            self.projects.status_msg = Some((false, e));
                        }
                    }
                }
            }
            WorkerEvent::SkillsCommitted(res) => {
                self.projects.pending_confirm = None;
                match res {
                    Ok(msg) => {
                        self.projects.status_msg = Some((true, msg));
                        self.projects.selected_preview = None;
                        self.projects.add_project_path.clear();
                        self.projects.add_error = None;
                        followup.push(WorkerCommand::LoadProjects);
                        followup.push(WorkerCommand::RefreshProjectsBadge);
                    }
                    Err(e) => {
                        self.projects.status_msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::ProjectForgotten(res) => {
                self.projects.pending_forget = None;
                match res {
                    Ok(msg) => {
                        self.projects.status_msg = Some((true, msg));
                        followup.push(WorkerCommand::LoadProjects);
                        followup.push(WorkerCommand::RefreshProjectsBadge);
                    }
                    Err(e) => {
                        self.projects.status_msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::ProjectSettingsLoaded {
                preferred_scope,
                result,
            } => match result {
                Ok(loaded) => {
                    if let (Some(saved_scope), Some(ed)) =
                        (preferred_scope, self.projects.settings_editor.as_mut())
                        && ed.project == loaded.project
                    {
                        ed.reload_after_save(loaded, saved_scope);
                    } else {
                        let scope = preferred_scope.unwrap_or(
                            if !loaded.repo_present && loaded.local_present {
                                SettingsScope::Local
                            } else {
                                SettingsScope::Repo
                            },
                        );
                        self.projects.settings_editor =
                            Some(ProjectSettingsEditorState::from_loaded(loaded, scope));
                    }
                }
                Err(e) => {
                    self.projects.status_msg = Some((false, e));
                }
            },
            WorkerEvent::ProjectSettingsPlanned(res) => match res {
                Ok(plan) => {
                    if let Some(ref mut ed) = self.projects.settings_editor
                        && ed.reviewing
                        && ed.scope == plan.scope
                    {
                        ed.pending_plan = Some(plan);
                    }
                }
                Err(e) => {
                    if let Some(ref mut ed) = self.projects.settings_editor {
                        ed.reviewing = false;
                        ed.pending_plan = None;
                    }
                    self.projects.status_msg = Some((false, e));
                }
            },
            WorkerEvent::ProjectSettingsApplied {
                project,
                scope,
                result,
            } => match result {
                Ok(msg) => {
                    self.projects.status_msg = Some((true, msg));
                    followup.push(WorkerCommand::LoadProjectSettings {
                        project,
                        preferred_scope: Some(scope),
                    });
                }
                Err(e) => {
                    self.projects.status_msg = Some((false, e));
                }
            },
            WorkerEvent::SettingsDataLoaded {
                config,
                can_rollback,
                plugins,
            } => {
                if let Ok(list) = plugins {
                    if self.settings.backend_plugin.is_empty()
                        && let Some(b) = list.iter().find(|p| p.kind.as_deref() == Some("backend"))
                    {
                        self.settings.backend_plugin = b.id.clone();
                        self.settings.backend_sha256 = b
                            .pinned_executable_sha256
                            .clone()
                            .or_else(|| b.executable_sha256.clone())
                            .unwrap_or_default();
                    }
                    if self.setup.backend_plugin.is_empty()
                        && let Some(b) = list.iter().find(|p| p.kind.as_deref() == Some("backend"))
                    {
                        self.setup.backend_plugin = b.id.clone();
                    }
                    if self.settings.selected_integration.is_empty()
                        && let Some(int) = list.iter().find(|p| {
                            p.kind.as_deref() != Some("backend")
                                && (p.capabilities.iter().any(|c| c == "provider")
                                    || p.capabilities.iter().any(|c| c == "mcp_config"))
                        })
                    {
                        self.settings.selected_integration = int.id.clone();
                    }
                    self.settings.discovered_plugins = list;
                } else if let Err(e) = plugins {
                    self.settings.plugins_msg = Some((false, e));
                }
                match config {
                    Ok(Some(loaded)) => {
                        let backend_id = loaded
                            .relay
                            .backends
                            .first()
                            .map(|b| b.plugin.clone())
                            .unwrap_or_default();
                        if !self.settings.dirty {
                            self.settings.load_from_operator(loaded, can_rollback);
                        } else {
                            self.settings.can_rollback = can_rollback;
                        }
                        if !backend_id.is_empty() && self.settings.backend_schema.is_none() {
                            followup.push(WorkerCommand::LoadBackendSchema {
                                plugin_id: backend_id,
                            });
                        }
                    }
                    Ok(None) => {
                        self.settings.loaded = None;
                        self.settings.can_rollback = can_rollback;
                        let candidate = if !self.setup.backend_plugin.is_empty() {
                            self.setup.backend_plugin.clone()
                        } else {
                            self.settings.backend_plugin.clone()
                        };
                        if !candidate.is_empty()
                            && self.settings.backend_schema.is_none()
                            && self.settings.discovered_plugins.iter().any(|p| {
                                p.id == candidate
                                    && p.status == modelrelay_ops::plugins::PluginPinStatus::PinnedAndVerified
                            })
                        {
                            followup.push(WorkerCommand::LoadBackendSchema {
                                plugin_id: candidate,
                            });
                        }
                    }
                    Err(e) => {
                        self.settings.config_msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::BackendSchemaLoaded { plugin_id, result } => {
                if let Ok(schema) = result {
                    let prev_default = self
                        .settings
                        .backend_schema
                        .as_ref()
                        .and_then(|s| s.default_endpoint)
                        .map(|e| e.to_string());
                    if let Some(def) = schema.default_endpoint {
                        let def_str = def.to_string();
                        if self.settings.endpoint_text.trim().is_empty()
                            || prev_default.as_deref() == Some(self.settings.endpoint_text.trim())
                        {
                            self.settings.endpoint_text = def_str.clone();
                        }
                        if (self.setup.backend_plugin.is_empty()
                            || self.setup.backend_plugin == plugin_id)
                            && (self.setup.endpoint_text.trim().is_empty()
                                || prev_default.as_deref() == Some(self.setup.endpoint_text.trim()))
                        {
                            self.setup.endpoint_text = def_str;
                        }
                    }
                    self.settings.backend_schema = Some(schema);
                }
            }
            WorkerEvent::HostnameResolved(res) => match res {
                Ok(addr) => {
                    self.settings.endpoint_text = addr.to_string();
                    self.settings.dirty = true;
                    self.settings.resolved_ip_msg =
                        Some((true, format!("Pinned resolved IP: {addr}")));
                }
                Err(e) => {
                    self.settings.resolved_ip_msg = Some((false, e));
                }
            },
            WorkerEvent::ExecutableHashed {
                target,
                path,
                result,
            } => {
                let path_str = path.display().to_string();
                match result {
                    Ok(sha) => match target {
                        HashTarget::SettingsDesktop => {
                            self.settings.desktop_image = path_str;
                            self.settings.desktop_sha256 = sha;
                            self.settings.desktop_enabled = true;
                            self.settings.dirty = true;
                        }
                        HashTarget::SettingsProbe => {
                            self.settings.desktop_probe_image = path_str;
                            self.settings.desktop_probe_sha256 = sha;
                            self.settings.dirty = true;
                        }
                        HashTarget::SetupDesktop => {
                            self.setup.desktop_image = path_str;
                            self.setup.desktop_sha256 = sha;
                            self.setup.desktop_enabled = true;
                        }
                    },
                    Err(e) => match target {
                        HashTarget::SetupDesktop => {
                            self.setup.desktop_detect_msg = Some((false, e));
                        }
                        HashTarget::SettingsDesktop | HashTarget::SettingsProbe => {
                            self.settings.desktop_detect_msg = Some((false, e));
                        }
                    },
                }
            }
            WorkerEvent::DesktopAutoDetected { for_setup, result } => match result {
                Ok(det) => {
                    let has_probe = det.probe_image.is_some();
                    let verify_mode = if det.authenticode_supported {
                        DesktopVerifyMode::Authenticode
                    } else {
                        DesktopVerifyMode::Sha256
                    };
                    let msg = match (has_probe, det.authenticode_supported) {
                        (true, true) => {
                            "Auto-detected signed local backend app and CLI (Windows Authenticode verified)."
                                .to_owned()
                        }
                        (false, true) => {
                            "Auto-detected signed local backend app via Windows Authenticode (probe CLI not found in default path)."
                                .to_owned()
                        }
                        (true, false) => {
                            "Auto-detected local backend app and CLI with verified SHA-256 digests."
                                .to_owned()
                        }
                        (false, false) => {
                            "Auto-detected local backend app with SHA-256 digest (probe CLI not found in default path)."
                                .to_owned()
                        }
                    };
                    if for_setup {
                        self.setup.desktop_enabled = true;
                        self.setup.desktop_verify = verify_mode;
                        self.setup.desktop_image = det.image.display().to_string();
                        self.setup.desktop_sha256 = det.sha256;
                        self.setup.desktop_launch_args = det.launch_args;
                        self.setup.desktop_window_class = det.window_class;
                        if let (Some(pi), Some(ps)) = (det.probe_image, det.probe_sha256) {
                            self.setup.desktop_close_enabled = true;
                            self.setup.desktop_probe_image = pi.display().to_string();
                            self.setup.desktop_probe_sha256 = ps;
                            self.setup.desktop_probe_args = det.probe_args;
                            self.setup.desktop_service_status = det.service_status;
                            self.setup.desktop_service_start = det.service_start;
                            self.setup.desktop_service_stop = det.service_stop;
                        }
                        self.setup.validated_plan = None;
                        self.setup.desktop_detect_msg = Some((true, msg));
                    } else {
                        self.settings.desktop_enabled = true;
                        self.settings.desktop_verify = verify_mode;
                        self.settings.desktop_image = det.image.display().to_string();
                        self.settings.desktop_sha256 = det.sha256;
                        self.settings.desktop_launch_args = det.launch_args;
                        self.settings.desktop_window_class = det.window_class;
                        if let (Some(pi), Some(ps)) = (det.probe_image, det.probe_sha256) {
                            self.settings.desktop_close_enabled = true;
                            self.settings.desktop_probe_image = pi.display().to_string();
                            self.settings.desktop_probe_sha256 = ps;
                            self.settings.desktop_probe_args = det.probe_args;
                            self.settings.desktop_service_status = det.service_status;
                            self.settings.desktop_service_start = det.service_start;
                            self.settings.desktop_service_stop = det.service_stop;
                        }
                        self.settings.dirty = true;
                        self.settings.desktop_detect_msg = Some((true, msg));
                    }
                }
                Err(e) => {
                    if for_setup {
                        self.setup.desktop_detect_msg = Some((false, e));
                    } else {
                        self.settings.desktop_detect_msg = Some((false, e));
                    }
                }
            },
            WorkerEvent::ConfigPlanned { for_setup, result } => {
                if for_setup {
                    self.setup.validating_step2 = false;
                    let advance2 = std::mem::take(&mut self.setup.auto_advance_step2);
                    let advance4 = std::mem::take(&mut self.setup.auto_advance_step4);
                    match result {
                        Ok(plan) => {
                            self.setup.validated_plan = Some(plan);
                            self.setup.planned_update_policy =
                                Some(self.setup.update_policy.clone());
                            self.setup.step2_msg =
                                Some((true, "Profiles validated against backend plugin.".into()));
                            if advance2 && self.setup.step == 2 {
                                self.setup.step = 3;
                            } else if advance4 && self.setup.step == 4 {
                                self.setup.step = 5;
                            }
                        }
                        Err(e) => {
                            self.setup.validated_plan = None;
                            self.setup.planned_update_policy = None;
                            self.setup.step2_msg = Some((false, e));
                        }
                    }
                } else {
                    match result {
                        Ok(plan) => {
                            self.settings.review_open = true;
                            self.settings.pending_plan = Some(plan);
                            self.settings.review_error = None;
                            self.settings.pending_rollback_confirm = false;
                            self.settings.config_msg = None;
                        }
                        Err(e) => {
                            self.settings.review_open = true;
                            self.settings.pending_plan = None;
                            self.settings.review_error = Some(e);
                        }
                    }
                }
            }
            WorkerEvent::ConfigApplied { for_setup, result } => {
                if self.pending == Some(LifecycleOp::ApplyConfig) {
                    self.pending = None;
                }
                match result {
                    Ok(msg) => {
                        self.settings.dirty = false;
                        self.settings.review_open = false;
                        self.settings.pending_plan = None;
                        self.settings.review_error = None;
                        self.settings.config_msg = Some((true, msg.clone()));
                        if for_setup {
                            let go_bench = self.setup.open_benchmarks_after_apply;
                            self.setup.open_benchmarks_after_apply = false;
                            self.setup.overwrite_confirmed = false;
                            self.setup.autostart_enable = false;
                            self.setup.result_msg = Some((true, msg));
                            self.setup.active = false;
                            followup.push(WorkerCommand::LoadAutostartStatus);
                            followup.push(WorkerCommand::LoadUpdateStatus);
                            if go_bench {
                                self.active_tab = Tab::Benchmarks;
                                followup.push(WorkerCommand::LoadBenchmarksData);
                            } else {
                                self.active_tab = Tab::Overview;
                                followup.push(WorkerCommand::LoadOverviewExtras);
                            }
                        }
                        followup.push(WorkerCommand::Inspect);
                        followup.push(WorkerCommand::LoadSettingsData);
                    }
                    Err(e) => {
                        if for_setup {
                            self.setup.result_msg = Some((false, e));
                        } else {
                            self.settings.review_open = true;
                            self.settings.review_error = Some(e);
                        }
                    }
                }
            }
            WorkerEvent::ConfigRolledBack(res) => {
                if self.pending == Some(LifecycleOp::RollbackConfig) {
                    self.pending = None;
                }
                match res {
                    Ok(msg) => {
                        self.settings.pending_rollback_confirm = false;
                        self.settings.rollback_error = None;
                        self.settings.dirty = false;
                        self.settings.config_msg = Some((true, msg));
                        followup.push(WorkerCommand::LoadSettingsData);
                    }
                    Err(e) => {
                        self.settings.pending_rollback_confirm = true;
                        self.settings.rollback_error = Some(e);
                    }
                }
            }
            WorkerEvent::IntegrationPrepared {
                action,
                options,
                for_confirm,
                for_setup,
                result,
            } => {
                if for_setup {
                    match result {
                        Ok(preview) => {
                            self.setup.step3_preview = Some(preview);
                            self.setup.step3_msg = None;
                        }
                        Err(e) => {
                            self.setup.step3_preview = None;
                            self.setup.step3_msg = Some((false, e));
                        }
                    }
                } else {
                    match result {
                        Ok(preview) => {
                            if for_confirm {
                                self.settings.pending_integration_confirm =
                                    Some(PendingIntegrationConfirm {
                                        action,
                                        options,
                                        preview,
                                    });
                                self.settings.integration_preview = None;
                            } else {
                                self.settings.pending_integration_confirm = None;
                                self.settings.integration_preview = Some(preview);
                            }
                            self.settings.integration_msg = None;
                        }
                        Err(e) => {
                            self.settings.pending_integration_confirm = None;
                            self.settings.integration_preview = None;
                            self.settings.integration_msg = Some((false, e));
                        }
                    }
                }
            }
            WorkerEvent::IntegrationCommitted(res) => {
                self.settings.pending_integration_confirm = None;
                self.settings.integration_preview = None;
                match res {
                    Ok(msg) => {
                        self.settings.integration_msg = Some((true, msg));
                    }
                    Err(e) => {
                        self.settings.integration_msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::PluginPinUpdated { result, plugins } => {
                self.settings.pending_pin_confirm = None;
                match result {
                    Ok(msg) => self.settings.plugins_msg = Some((true, msg)),
                    Err(e) => self.settings.plugins_msg = Some((false, e)),
                }
                if let Ok(list) = plugins {
                    let newly_approved_backend = list
                        .iter()
                        .find(|p| {
                            p.kind.as_deref() == Some("backend")
                                && p.status
                                    == modelrelay_ops::plugins::PluginPinStatus::PinnedAndVerified
                        })
                        .map(|p| p.id.clone());
                    self.settings.discovered_plugins = list;
                    if let Some(id) = newly_approved_backend {
                        if self.setup.backend_plugin.is_empty() {
                            self.setup.backend_plugin = id.clone();
                        }
                        if self.settings.backend_plugin.is_empty() {
                            self.settings.backend_plugin = id.clone();
                        }
                        followup.push(WorkerCommand::LoadBackendSchema { plugin_id: id });
                    }
                }
            }
            WorkerEvent::AutostartStatusLoaded(res) => {
                self.settings.autostart.loading = false;
                match res {
                    Ok(preview) => {
                        self.settings.autostart.apply_status(preview);
                    }
                    Err(e) => {
                        self.settings.autostart.msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::AutostartPrepared {
                action,
                options,
                for_confirm,
                result,
            } => {
                self.settings.autostart.loading = false;
                match result {
                    Ok(preview) => {
                        if for_confirm {
                            self.settings.autostart.pending_confirm =
                                Some(PendingAutostartConfirm {
                                    action,
                                    options,
                                    preview,
                                });
                        } else {
                            self.settings.autostart.pending_confirm = None;
                            self.settings.autostart.apply_status(preview);
                        }
                        self.settings.autostart.msg = None;
                    }
                    Err(e) => {
                        self.settings.autostart.pending_confirm = None;
                        self.settings.autostart.msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::AutostartCommitted { result, status } => {
                self.settings.autostart.loading = false;
                self.settings.autostart.pending_confirm = None;
                match result {
                    Ok(msg) => {
                        self.settings.autostart.msg = Some((true, msg));
                        self.settings.autostart.synced_from_os = false;
                    }
                    Err(e) => {
                        self.settings.autostart.msg = Some((false, e));
                    }
                }
                if let Ok(preview) = status {
                    self.settings.autostart.apply_status(preview);
                }
            }
            WorkerEvent::DiagnosticsReportLoaded { path, result } => {
                self.diagnostics.report_path = path;
                match result {
                    Ok(rep) => {
                        self.diagnostics.report = rep;
                        self.diagnostics.report_error = None;
                    }
                    Err(e) => {
                        self.diagnostics.report = None;
                        self.diagnostics.report_error = Some(e);
                    }
                }
            }
            WorkerEvent::LogsLoaded(res) => match res {
                Ok(logs) => {
                    self.diagnostics.logs_result = Some(logs);
                    self.diagnostics.logs_error = None;
                }
                Err(e) => {
                    self.diagnostics.logs_result = None;
                    self.diagnostics.logs_error = Some(e);
                }
            },
            WorkerEvent::ModelsDiscovered {
                for_setup,
                result,
                unreachable,
            } => {
                if for_setup {
                    self.setup.discovery_busy = false;
                    match result {
                        Ok(models) => {
                            if !models.iter().any(|m| m.key == self.setup.model_key)
                                && let Some(first) = models.first()
                            {
                                self.setup.model_key = first.key.clone();
                                self.setup.validated_plan = None;
                            }
                            let count = models.len();
                            self.setup.discovered_models = models;
                            self.setup.discovery_unreachable = false;
                            self.setup.discovery_msg =
                                Some((true, format!("Discovered {count} model(s) (read-only).")));
                        }
                        Err(e) => {
                            self.setup.discovery_unreachable = unreachable;
                            self.setup.discovery_msg = Some((false, e));
                        }
                    }
                } else {
                    self.settings.discovery_busy = false;
                    match result {
                        Ok(models) => {
                            if !models
                                .iter()
                                .any(|m| m.key == self.settings.selected_discovered_model)
                            {
                                self.settings.selected_discovered_model =
                                    models.first().map(|m| m.key.clone()).unwrap_or_default();
                            }
                            let count = models.len();
                            self.settings.discovered_models = models;
                            self.settings.discovery_unreachable = false;
                            self.settings.discovery_msg =
                                Some((true, format!("Discovered {count} model(s) (read-only).")));
                        }
                        Err(e) => {
                            self.settings.discovery_unreachable = unreachable;
                            self.settings.discovery_msg = Some((false, e));
                        }
                    }
                }
            }
            WorkerEvent::StarterPresetsLoaded(res) => match res {
                Ok(presets) => {
                    self.setup.presets = presets;
                    if !self.setup.presets.is_empty() {
                        let idx = self
                            .setup
                            .recommended_preset_index(self.host_info.as_ref())
                            .unwrap_or(0);
                        self.setup.apply_starter_preset(idx);
                    }
                }
                Err(e) => {
                    self.setup.step2_msg = Some((false, e));
                }
            },
            WorkerEvent::BenchmarksDataLoaded { discovery, runs } => {
                self.benchmarks.loading = false;
                match discovery {
                    Ok(d) => {
                        if self.benchmarks.promote_target_profile.is_empty()
                            && let Some(first) = d.configured_profiles.first()
                        {
                            self.benchmarks.promote_target_profile = first.clone();
                        }
                        if self.benchmarks.selected_runtime.is_empty()
                            && let Some(rt) = d
                                .backends
                                .iter()
                                .filter_map(|b| b.raw_engine.as_ref())
                                .flat_map(|r| r.runtimes.iter())
                                .last()
                        {
                            self.benchmarks.selected_runtime = rt.id.clone();
                        }
                        if self.benchmarks.selected_model.is_empty()
                            && let Some(m) = d
                                .backends
                                .iter()
                                .filter_map(|b| b.raw_engine.as_ref())
                                .flat_map(|r| r.models.iter())
                                .next()
                        {
                            self.benchmarks.selected_model = m.id.clone();
                        }
                        self.benchmarks.discovery = Some(d);
                    }
                    Err(e) => {
                        self.benchmarks.notice = Some((false, e));
                    }
                }
                if let Ok(list) = runs {
                    self.benchmarks.runs = list;
                }
            }
            WorkerEvent::BenchmarkPlanned(res) => match res {
                Ok(prev) => {
                    self.benchmarks.preview = Some(prev);
                    self.benchmarks.plan_modal_open = true;
                    self.benchmarks.notice = None;
                }
                Err(e) => {
                    self.benchmarks.preview = None;
                    self.benchmarks.plan_modal_open = false;
                    self.benchmarks.notice = Some((false, e));
                }
            },
            WorkerEvent::BenchmarkProgress(prog) => {
                self.benchmarks.running = true;
                self.benchmarks.plan_modal_open = false;
                self.benchmarks.live_progress = Some(prog);
            }
            WorkerEvent::BenchmarkFinished(res) => {
                self.benchmarks.running = false;
                self.benchmarks.plan_modal_open = false;
                self.benchmarks.live_progress = None;
                match res {
                    Ok((dir, summary)) => {
                        let msg = if summary.cancelled {
                            format!(
                                "Benchmark `{}` cancelled; partial results saved to {}",
                                summary.run_id,
                                dir.display()
                            )
                        } else {
                            format!(
                                "Benchmark `{}` finished in {:.1}s ({} candidate(s)).",
                                summary.run_id,
                                summary.duration_s,
                                summary.candidates.len()
                            )
                        };
                        self.benchmarks.selected_run_id = Some(summary.run_id.clone());
                        self.benchmarks.selected_summary = Some(summary);
                        self.benchmarks.detail_modal_open = true;
                        self.benchmarks.promote_preview = None;
                        self.benchmarks.notice = Some((true, msg));
                        self.benchmarks.section = BenchmarksSectionTab::HistoryCompare;
                        followup.push(WorkerCommand::LoadBenchmarksData);
                    }
                    Err(e) => {
                        self.benchmarks.notice = Some((false, e));
                    }
                }
            }
            WorkerEvent::BenchmarkSummaryLoaded(res) => match res {
                Ok(summary) => {
                    self.benchmarks.selected_summary = Some(summary);
                    self.benchmarks.detail_modal_open = true;
                    self.benchmarks.promote_preview = None;
                }
                Err(e) => {
                    self.benchmarks.notice = Some((false, e));
                }
            },
            WorkerEvent::BenchmarkCompared(res) => match res {
                Ok(report) => {
                    self.benchmarks.compare_report = Some(report);
                    self.benchmarks.notice = None;
                }
                Err(e) => {
                    self.benchmarks.compare_report = None;
                    self.benchmarks.notice = Some((false, e));
                }
            },
            WorkerEvent::BenchmarkBaselineUpdated(res) => match res {
                Ok(msg) => {
                    self.benchmarks.baseline_name_input.clear();
                    self.benchmarks.notice = Some((true, msg));
                    followup.push(WorkerCommand::LoadBenchmarksData);
                }
                Err(e) => {
                    self.benchmarks.notice = Some((false, e));
                }
            },
            WorkerEvent::BenchmarkPromotePlanned(res) => match res {
                Ok(prev) => {
                    self.benchmarks.promote_preview = Some(prev);
                    self.benchmarks.detail_modal_open = false;
                    self.benchmarks.notice = None;
                }
                Err(e) => {
                    self.benchmarks.promote_preview = None;
                    self.benchmarks.notice = Some((false, e));
                }
            },
            WorkerEvent::BenchmarkPromoteApplied(res) => {
                self.benchmarks.promote_preview = None;
                match res {
                    Ok(msg) => {
                        self.benchmarks.notice = Some((true, msg));
                        followup.push(WorkerCommand::LoadSettingsData);
                    }
                    Err(e) => {
                        self.benchmarks.notice = Some((false, e));
                    }
                }
            }
            WorkerEvent::AgenticProgressUpdate(prog) => {
                self.benchmarks.running = true;
                self.benchmarks.agentic_progress = Some(prog);
            }
            WorkerEvent::AgenticFinished(res) => {
                self.benchmarks.running = false;
                self.benchmarks.agentic_progress = None;
                match res {
                    Ok((dir, summary)) => {
                        let passed = summary.agentic.as_ref().is_some_and(|a| a.passed);
                        self.benchmarks.selected_run_id = Some(summary.run_id.clone());
                        self.benchmarks.selected_summary = Some(summary);
                        self.benchmarks.notice = Some((
                            passed,
                            format!(
                                "Agentic benchmark {} — saved to {}",
                                if passed { "PASSED" } else { "FAILED" },
                                dir.display()
                            ),
                        ));
                        followup.push(WorkerCommand::LoadBenchmarksData);
                    }
                    Err(e) => {
                        self.benchmarks.notice = Some((false, e));
                    }
                }
            }
            WorkerEvent::UpdateStatusLoaded { status, advisories } => {
                self.updates.advisories = advisories;
                match status {
                    Ok(st) => {
                        self.updates.status = Some(st);
                    }
                    Err(e) => {
                        self.updates.msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::UpdateCheckFinished(res) => {
                self.updates.busy = false;
                match res {
                    Ok(c) => {
                        let msg = match c.availability {
                            UpdateAvailability::UpdateAvailable => {
                                format!("Verified update v{} is available.", c.available_version)
                            }
                            UpdateAvailability::UpToDate => {
                                format!("ModelRelay v{} is up to date.", c.current_version)
                            }
                            UpdateAvailability::DevBuildSameVersion => format!(
                                "Local dev build ({}) matches release v{}.",
                                c.current_build_version, c.available_version
                            ),
                            UpdateAvailability::DowngradeBlocked => format!(
                                "Latest {} release (v{}) is older than installed v{}.",
                                c.channel.as_str(),
                                c.available_version,
                                c.current_version
                            ),
                            UpdateAvailability::Incompatible => c
                                .compatibility_detail
                                .clone()
                                .unwrap_or_else(|| "Release is incompatible.".to_owned()),
                        };
                        self.updates.msg = Some((true, msg));
                        self.updates.check_result = Some(c);
                        followup.push(WorkerCommand::LoadUpdateStatus);
                    }
                    Err(e) => {
                        self.updates.msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::UpdatePlanReady(res) => {
                self.updates.busy = false;
                match res {
                    Ok(plan) => {
                        self.updates.check_result = Some(plan.check.clone());
                        self.updates.plan = Some(plan);
                    }
                    Err(e) => {
                        self.updates.msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::UpdateRollbackPlanReady(res) => {
                self.updates.busy = false;
                match res {
                    Ok(rb) => {
                        self.updates.rollback_plan = Some(rb);
                        self.updates.rollback_modal_open = true;
                    }
                    Err(e) => {
                        self.updates.msg = Some((false, e));
                    }
                }
            }
            WorkerEvent::UpdateProgress(prog) => {
                self.updates.busy = true;
                self.updates.progress = Some(prog);
            }
            WorkerEvent::UpdateHandoffReady(res) => {
                self.updates.busy = false;
                self.updates.progress = None;
                match res {
                    Ok(_) => {
                        self.updates.modal_open = false;
                        self.updates.rollback_modal_open = false;
                        self.quit_requested = true;
                    }
                    Err(e) => {
                        self.updates.msg = Some((false, e));
                    }
                }
            }
        }
        followup
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigApplyMode {
    DirectStopped,
    StopThenApply(String),
    Disabled(&'static str),
}

pub fn format_tooltip(label: &str, snapshot: &RelaySnapshot, verified: bool) -> String {
    let max_body = MAX_TIP_UTF16 - TIP_PREFIX.encode_utf16().count();
    let body = match snapshot {
        RelaySnapshot::Running(s) if verified => {
            if s.blocked && !s.draining {
                let detail = s
                    .blocked_detail
                    .as_deref()
                    .map(str::trim)
                    .filter(|d| !d.is_empty());
                match (s.blocked_reason, detail) {
                    (Some(r), Some(d)) => format!("Blocked: {} — {d}", r.label()),
                    (Some(r), None) => format!("Blocked: {} · {}", r.label(), s.listener),
                    (None, Some(d)) => format!("Blocked: {d}"),
                    (None, None) => format!(
                        "{label} · {} active · {} queued · {}",
                        s.active, s.queued, s.listener
                    ),
                }
            } else {
                format!(
                    "{label} · {} active · {} queued · {}",
                    s.active, s.queued, s.listener
                )
            }
        }
        _ => label.to_owned(),
    };
    format!("{TIP_PREFIX}{}", control::truncate_utf16(&body, max_body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use modelrelay_tray_platform::{AnchorRect, MonitorWorkArea};

    fn sample_status(active: usize, queued: usize, blocked: bool, draining: bool) -> Status {
        Status {
            active_preset: None,
            default_preset: None,
            available_presets: Vec::new(),
            version: modelrelay_core::version::BUILD_VERSION.into(),
            run_id: "run-1".into(),
            diagnostics: "off".into(),
            pid: 42,
            mode: "operator".into(),
            listener: "127.0.0.1:1236".parse().unwrap(),
            backend: "127.0.0.1:1234".parse().unwrap(),
            desktop_close: false,
            last_verified_profile: Some("developer".into()),
            active_profile: None,
            phase: control::Phase::Idle,
            load_progress: None,
            phase_chunks: 0,
            phase_elapsed_ms: 0,
            short_residency_switches: 0,
            capacity: serde_json::Value::Null,
            active,
            queued,
            blocked,
            blocked_reason: None,
            blocked_detail: None,
            draining,
        }
    }

    fn make_state() -> AppState {
        AppState::new(PathBuf::from("."), None, UiPrefs::default(), true)
    }

    #[test]
    fn tray_summary_and_tooltip_reflect_actual_verified_state_and_lock_pending() {
        let mut st = make_state();
        assert_eq!(st.tray_summary().icon, TrayIconState::Pending);
        assert_eq!(st.tray_summary().label, "Checking");

        st.apply_worker_event(WorkerEvent::Snapshot {
            snapshot: RelaySnapshot::Stopped,
            finished_op: Some(LifecycleOp::Refresh),
            notice: None,
            error: None,
        });
        assert_eq!(st.tray_summary().icon, TrayIconState::Stopped);
        assert!(st.can_start());
        assert!(!st.can_stop());
        assert!(st.can_quit());

        // Start transitions into pending lockout and disables Quit tray.
        assert!(matches!(
            st.handle_action(UiAction::Start).as_slice(),
            [WorkerCommand::Start { port: 1236 }]
        ));
        assert_eq!(st.tray_summary().icon, TrayIconState::Pending);
        assert_eq!(st.tray_summary().label, "Start pending");
        assert!(!st.can_start());
        assert!(!st.can_quit());
        assert!(st.handle_action(UiAction::QuitTray).is_empty());
        assert!(!st.quit_requested);

        // Verified Running state unlocks Stop/Restart/Diagnostics/Quit.
        st.apply_worker_event(WorkerEvent::Snapshot {
            snapshot: RelaySnapshot::Running(Box::new(sample_status(0, 0, false, false))),
            finished_op: Some(LifecycleOp::Start),
            notice: None,
            error: None,
        });
        assert_eq!(st.tray_summary().icon, TrayIconState::Running);
        assert!(st.can_stop());
        assert!(st.can_restart());
        assert!(st.can_start_diagnostics());
        assert!(st.can_quit());
        assert_eq!(st.poll_interval_secs(), 5);
        assert_eq!(
            st.config_apply_mode(),
            ConfigApplyMode::StopThenApply("run-1".into())
        );

        // Busy loading state switches to 2s poll, Busy icon, and disables config apply.
        let mut loading = sample_status(1, 0, false, false);
        loading.active_profile = Some("developer".into());
        loading.phase = control::Phase::Loading;
        loading.load_progress = Some(64);
        loading.phase_elapsed_ms = 12_000;
        st.snapshot = RelaySnapshot::Running(Box::new(loading));
        let sum = st.tray_summary();
        assert_eq!(sum.icon, TrayIconState::Busy);
        assert_eq!(sum.label, "Busy (loading developer 64% (12s))");
        assert_eq!(st.poll_interval_secs(), 2);
        assert!(matches!(
            st.config_apply_mode(),
            ConfigApplyMode::Disabled(_)
        ));

        // Blocked state disables Restart while keeping Stop enabled and bounding tooltip <= 127 UTF-16.
        let mut blocked = sample_status(0, 0, true, false);
        blocked.blocked_reason = Some(control::BlockReason::QuiescenceUnverified);
        blocked.blocked_detail = Some("x".repeat(200));
        st.snapshot = RelaySnapshot::Running(Box::new(blocked));
        let bsum = st.tray_summary();
        assert_eq!(bsum.icon, TrayIconState::Error);
        assert!(bsum.tooltip.encode_utf16().count() <= MAX_TIP_UTF16);
        assert!(st.can_stop());
        assert!(!st.can_restart());
    }

    #[test]
    fn tray_events_toggle_popover_open_main_and_enforce_recovery_label() {
        let mut st = make_state();
        st.apply_worker_event(WorkerEvent::Snapshot {
            snapshot: RelaySnapshot::RecoveryRequired,
            finished_op: Some(LifecycleOp::Refresh),
            notice: None,
            error: None,
        });
        assert_eq!(st.tray_summary().icon, TrayIconState::Error);
        assert!(st.can_start());
        let anchor = TrayAnchor {
            rect: AnchorRect {
                x: 1800.0,
                y: 1050.0,
                width: 24.0,
                height: 30.0,
            },
            work_area: MonitorWorkArea::default(),
        };
        let cmds = st.handle_tray_event(TrayEvent::LeftClick(anchor));
        assert!(st.popover_open);
        assert_eq!(cmds.len(), 2);

        // Double-click closes popover and opens main window.
        let _ = st.handle_tray_event(TrayEvent::DoubleClick);
        assert!(!st.popover_open);
        assert!(st.main_visible);

        // Hiding main window leaves relay untouched and does not quit tray.
        let _ = st.handle_action(UiAction::HideMainWindow);
        assert!(!st.main_visible);
        assert!(!st.quit_requested);

        // Starting while RecoveryRequired shows "Recovering" pending label.
        assert!(!st.handle_action(UiAction::Start).is_empty());
        assert_eq!(st.tray_summary().label, "Recovering");
    }

    #[test]
    fn remote_backend_opt_in_clears_desktop_policy_and_rejects_unapproved_remote_draft() {
        let mut s = SettingsState {
            backend_plugin: "mock".into(),
            backend_sha256: "a".repeat(64),
            desktop_enabled: true,
            desktop_image: r"C:\Apps\Engine.exe".into(),
            desktop_sha256: "b".repeat(64),
            endpoint_text: "10.0.0.5:1234".into(),
            ..SettingsState::default()
        };

        // Rejected while allow_remote_backend == false.
        assert!(s.build_draft().is_err());

        // Enabling allow_remote_backend disables and clears local desktop policy.
        s.set_allow_remote_backend(true);
        assert!(!s.desktop_enabled);
        assert!(s.desktop_image.is_empty());
        let (relay, desktop) = s.build_draft().unwrap();
        assert_eq!(relay.backends[0].endpoint.to_string(), "10.0.0.5:1234");
        assert!(desktop.is_none());
    }

    #[test]
    fn setup_wizard_mcp_owner_scopes_provider_target_to_prevent_duplicates() {
        let mut w = SetupWizardState {
            selected_provider: Some("agent-a".into()),
            mcp_owner: McpOwnerChoice::SharedPlatform("host-b".into()),
            ..SetupWizardState::default()
        };
        assert_eq!(w.effective_provider_target(), ProviderTarget::Provider);

        w.mcp_owner = McpOwnerChoice::StandaloneProvider("agent-a".into());
        assert_eq!(w.effective_provider_target(), ProviderTarget::All);

        w.mcp_owner = McpOwnerChoice::Skip;
        assert_eq!(w.effective_provider_target(), ProviderTarget::Provider);
    }

    #[test]
    fn ui_crate_contains_zero_vendor_hardcoding() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let forbidden = [
            "lmstudio",
            "lm studio",
            "opencode",
            "t3 code",
            "t3-code",
            "qwen",
        ];
        fn check_dir(dir: &std::path::Path, forbidden: &[&str]) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    check_dir(&path, forbidden);
                } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                    let raw = std::fs::read_to_string(&path).unwrap().to_ascii_lowercase();
                    // Skip the test block inside state.rs that defines this assertion list.
                    let prod = raw.split("#[cfg(test)]").next().unwrap_or(&raw);
                    for kw in forbidden {
                        assert!(
                            !prod.contains(kw),
                            "forbidden vendor keyword '{kw}' found in {}",
                            path.display()
                        );
                    }
                }
            }
        }
        check_dir(&dir, &forbidden);
    }
}

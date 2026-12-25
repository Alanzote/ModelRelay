//! Headless-testable state machine and view models for ModelRelay's tray popover and main window.
//!
//! Enforces actual-state-only reporting: every badge, icon, tooltip, and button enablement
//! is derived strictly from verified named-pipe `Status` snapshots and completed worker results.
use crate::prefs::UiPrefs;
use modelrelay_core::{
    Error,
    control::{self, Diagnostics as DiagOp, Status},
};
use modelrelay_tray_platform::{TrayAnchor, TrayEvent, TrayIconState};
use std::path::PathBuf;

pub const TIP_PREFIX: &str = "ModelRelay — ";
pub const MAX_TIP_UTF16: usize = 127;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Overview,
    Projects,
    Settings,
    Diagnostics,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Projects => "Projects",
            Self::Settings => "Settings",
            Self::Diagnostics => "Diagnostics",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifecycleOp {
    Refresh,
    Start,
    Stop,
    Restart,
    Diagnostics(DiagOp),
    Doctor,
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
            Self::Diagnostics(_) => "Diagnostics pending",
            Self::Doctor => "Doctor check pending",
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

/// Commands dispatched off the UI thread to the bounded background worker.
#[derive(Clone, Debug)]
pub enum WorkerCommand {
    Inspect,
    Start { port: u16 },
    Stop { run_id: String },
    Restart { run_id: String, fallback_port: u16 },
    Diagnostics { run_id: String, op: DiagOp },
    RefreshProjectsBadge,
    RunDoctor { port: u16 },
}

/// Completion messages returned asynchronously from the background worker.
#[derive(Clone, Debug)]
pub enum WorkerEvent {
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
    },
}

/// Intents produced by UI widgets and handled deterministically by `AppState`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiAction {
    Refresh,
    Start,
    Stop,
    Restart,
    Diagnostics(DiagOp),
    RunDoctor,
    OpenTab(Tab),
    ClosePopover,
    HideMainWindow,
    QuitTray,
}

pub struct AppState {
    pub install_dir: PathBuf,
    pub port: u16,
    pub prefs: UiPrefs,
    pub os_dark: bool,
    pub snapshot: RelaySnapshot,
    pub pending: Option<LifecycleOp>,
    pub projects_badge: ProjectsBadge,
    pub last_notice: Option<String>,
    pub last_error: Option<String>,
    pub doctor_result: Option<(bool, String)>,
    pub active_tab: Tab,
    pub main_visible: bool,
    pub popover_open: bool,
    pub popover_anchor: Option<TrayAnchor>,
    pub quit_requested: bool,
}

impl AppState {
    pub fn new(install_dir: PathBuf, cli_port: Option<u16>, prefs: UiPrefs, os_dark: bool) -> Self {
        let port = prefs.effective_port(cli_port);
        Self {
            install_dir,
            port,
            prefs,
            os_dark,
            snapshot: RelaySnapshot::Checking,
            pending: Some(LifecycleOp::Refresh),
            projects_badge: ProjectsBadge::default(),
            last_notice: None,
            last_error: None,
            doctor_result: None,
            active_tab: Tab::Overview,
            main_visible: false,
            popover_open: false,
            popover_anchor: None,
            quit_requested: false,
        }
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
                if self.pending.is_none() {
                    cmds.push(WorkerCommand::Inspect);
                }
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

    /// Handle a user UI action, returning any worker command to dispatch.
    pub fn handle_action(&mut self, action: UiAction) -> Option<WorkerCommand> {
        match action {
            UiAction::Refresh => {
                if self.pending.is_none() {
                    self.pending = Some(LifecycleOp::Refresh);
                    Some(WorkerCommand::Inspect)
                } else {
                    None
                }
            }
            UiAction::Start => {
                if self.can_start() {
                    self.last_error = None;
                    self.last_notice = None;
                    self.pending = Some(LifecycleOp::Start);
                    Some(WorkerCommand::Start { port: self.port })
                } else {
                    None
                }
            }
            UiAction::Stop => {
                if self.can_stop()
                    && let Some(run_id) = self.active_run_id()
                {
                    self.last_error = None;
                    self.last_notice = None;
                    self.pending = Some(LifecycleOp::Stop);
                    Some(WorkerCommand::Stop { run_id })
                } else {
                    None
                }
            }
            UiAction::Restart => {
                if self.can_restart()
                    && let Some(run_id) = self.active_run_id()
                {
                    self.last_error = None;
                    self.last_notice = None;
                    self.pending = Some(LifecycleOp::Restart);
                    Some(WorkerCommand::Restart {
                        run_id,
                        fallback_port: self.port,
                    })
                } else {
                    None
                }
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
                    Some(WorkerCommand::Diagnostics { run_id, op })
                } else {
                    None
                }
            }
            UiAction::RunDoctor => {
                if self.pending.is_none() {
                    self.pending = Some(LifecycleOp::Doctor);
                    Some(WorkerCommand::RunDoctor { port: self.port })
                } else {
                    None
                }
            }
            UiAction::OpenTab(tab) => {
                self.active_tab = tab;
                self.popover_open = false;
                self.main_visible = true;
                None
            }
            UiAction::ClosePopover => {
                self.popover_open = false;
                None
            }
            UiAction::HideMainWindow => {
                self.main_visible = false;
                None
            }
            UiAction::QuitTray => {
                if self.can_quit() {
                    self.popover_open = false;
                    self.quit_requested = true;
                }
                None
            }
        }
    }

    pub fn apply_worker_event(&mut self, event: WorkerEvent) {
        match event {
            WorkerEvent::Snapshot {
                snapshot,
                finished_op,
                notice,
                error,
            } => {
                self.snapshot = snapshot;
                if finished_op.is_none() || self.pending == finished_op {
                    self.pending = None;
                }
                if notice.is_some() {
                    self.last_notice = notice;
                }
                self.last_error = error;
            }
            WorkerEvent::ProjectsBadge(badge) => {
                self.projects_badge = badge;
            }
            WorkerEvent::DoctorFinished { ok, message } => {
                if self.pending == Some(LifecycleOp::Doctor) {
                    self.pending = None;
                }
                self.doctor_result = Some((ok, message));
            }
        }
    }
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
            st.handle_action(UiAction::Start),
            Some(WorkerCommand::Start { port: 1236 })
        ));
        assert_eq!(st.tray_summary().icon, TrayIconState::Pending);
        assert_eq!(st.tray_summary().label, "Start pending");
        assert!(!st.can_start());
        assert!(!st.can_quit());
        assert!(st.handle_action(UiAction::QuitTray).is_none());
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

        // Busy loading state switches to 2s poll and Busy icon.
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
        assert!(st.handle_action(UiAction::Start).is_some());
        assert_eq!(st.tray_summary().label, "Recovering");
    }
}

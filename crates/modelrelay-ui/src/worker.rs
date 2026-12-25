//! Non-blocking bounded background worker for `modelrelay-ui`.
//!
//! Runs all named-pipe IPC, lifecycle mutations, offline doctor checks, and skill-state
//! project scans off the UI thread, waking the sleeping `egui` loop on completion.
use crate::state::{LifecycleOp, ProjectsBadge, RelaySnapshot, WorkerCommand, WorkerEvent};
use modelrelay_core::{
    Error, Result,
    control::{self, Diagnostics as DiagOp},
    live,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
    thread::{self, JoinHandle},
};

const QUEUE_CAPACITY: usize = 32;

pub struct WorkerHandle {
    tx: Option<SyncSender<WorkerCommand>>,
    rx: Receiver<WorkerEvent>,
    thread: Option<JoinHandle<()>>,
}

impl WorkerHandle {
    pub fn spawn(install_dir: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Result<Self> {
        let (cmd_tx, cmd_rx) = mpsc::sync_channel::<WorkerCommand>(QUEUE_CAPACITY);
        let (ev_tx, ev_rx) = mpsc::channel::<WorkerEvent>();

        let handle = thread::Builder::new()
            .name("modelrelay-ui-worker".into())
            .spawn(move || {
                let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                while let Ok(cmd) = cmd_rx.recv() {
                    let event = rt.block_on(handle_command(&install_dir, cmd));
                    let _ = ev_tx.send(event);
                    wake();
                }
            })
            .map_err(|_| Error::Launch)?;

        Ok(Self {
            tx: Some(cmd_tx),
            rx: ev_rx,
            thread: Some(handle),
        })
    }

    pub fn send(&self, cmd: WorkerCommand) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.try_send(cmd).is_ok())
    }

    pub fn events(&self) -> &Receiver<WorkerEvent> {
        &self.rx
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn is_configured(install_dir: &Path) -> bool {
    install_dir.join("config").join("relay.json").is_file()
        && install_dir.join("config").join("pins.json").is_file()
}

fn require_empty_runs() -> Result<()> {
    if control::runs()?.is_empty() {
        Ok(())
    } else {
        Err(Error::Busy)
    }
}

async fn inspect_snapshot(install_dir: &Path) -> RelaySnapshot {
    let ids = match control::runs() {
        Ok(ids) => ids,
        Err(e) => return RelaySnapshot::Unknown(e),
    };
    match ids.as_slice() {
        [] => {
            if !is_configured(install_dir) {
                return RelaySnapshot::Unconfigured;
            }
            match live::interruption_pending() {
                Ok(true) => RelaySnapshot::RecoveryRequired,
                Ok(false) => RelaySnapshot::Stopped,
                Err(e) => RelaySnapshot::Unknown(e),
            }
        }
        [id] => match control::request(id, false).await {
            Ok(s) => {
                let same = control::runs().is_ok_and(|now| now == ids);
                if s.mode == "operator" && same {
                    RelaySnapshot::Running(Box::new(s))
                } else {
                    RelaySnapshot::Unknown(Error::Unverified)
                }
            }
            Err(e) => RelaySnapshot::Unknown(e),
        },
        _ => RelaySnapshot::Unknown(Error::Busy),
    }
}

async fn handle_command(install_dir: &Path, cmd: WorkerCommand) -> WorkerEvent {
    match cmd {
        WorkerCommand::Inspect => {
            let snapshot = inspect_snapshot(install_dir).await;
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Refresh),
                notice: None,
                error: None,
            }
        }
        WorkerCommand::Start { port } => {
            let res = async {
                require_empty_runs()?;
                live::run_guarded(port, false, require_empty_runs).await
            }
            .await;
            let detail = live::take_last_startup_detail();
            let snapshot = inspect_snapshot(install_dir).await;
            let error = match res {
                Ok(()) => None,
                Err(e) => Some(format_op_error("Start", e, detail.as_deref())),
            };
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Start),
                notice: error.is_none().then(|| "Relay started.".into()),
                error,
            }
        }
        WorkerCommand::Stop { run_id } => {
            let res = stop_verified(&run_id, false).await;
            let snapshot = inspect_snapshot(install_dir).await;
            let (notice, error) = match res {
                Ok(_) => (Some("Relay stopped.".into()), None),
                Err(Error::DesktopClose) => (
                    None,
                    Some("Relay stopped, but owned desktop or listener shutdown was skipped or unverified.".into()),
                ),
                Err(e) => (None, Some(format_op_error("Stop", e, None))),
            };
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Stop),
                notice,
                error,
            }
        }
        WorkerCommand::Restart {
            run_id,
            fallback_port,
        } => {
            let res = async {
                let port = stop_verified(&run_id, true).await?.unwrap_or(fallback_port);
                require_empty_runs()?;
                live::run_guarded(port, false, require_empty_runs).await
            }
            .await;
            let detail = live::take_last_startup_detail();
            let snapshot = inspect_snapshot(install_dir).await;
            let error = match res {
                Ok(()) => None,
                Err(Error::DesktopClose) => Some(
                    "Relay stopped during restart, but owned desktop shutdown was unverified."
                        .into(),
                ),
                Err(e) => Some(format_op_error("Restart", e, detail.as_deref())),
            };
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Restart),
                notice: error.is_none().then(|| "Relay restarted.".into()),
                error,
            }
        }
        WorkerCommand::Diagnostics { run_id, op } => {
            let res = diagnostics_verified(&run_id, op).await;
            let snapshot = inspect_snapshot(install_dir).await;
            let error = res.err().map(|e| format_op_error("Diagnostics", e, None));
            WorkerEvent::Snapshot {
                snapshot,
                finished_op: Some(LifecycleOp::Diagnostics(op)),
                notice: error.is_none().then(|| "Diagnostics updated.".into()),
                error,
            }
        }
        WorkerCommand::RefreshProjectsBadge => {
            WorkerEvent::ProjectsBadge(scan_projects_badge(install_dir))
        }
        WorkerCommand::RunDoctor { port } => match live::run(port, true).await {
            Ok(()) => WorkerEvent::DoctorFinished {
                ok: true,
                message: format!(
                    "Offline doctor passed for port {port} (preset, hashes, history, and loopback bind verified)."
                ),
            },
            Err(e) => WorkerEvent::DoctorFinished {
                ok: false,
                message: format_op_error("Doctor", e, None),
            },
        },
    }
}

async fn stop_verified(run_id: &str, for_restart: bool) -> Result<Option<u16>> {
    let ids = control::runs()?;
    if ids.as_slice() != [run_id] {
        return Err(Error::Unverified);
    }
    let s = control::request(run_id, false).await?;
    if s.mode != "operator" || s.run_id != run_id || s.draining || (for_restart && s.blocked) {
        return Err(Error::Unverified);
    }
    let port = s.listener.port();
    control::request(run_id, true).await?;
    Ok(Some(port))
}

async fn diagnostics_verified(run_id: &str, op: DiagOp) -> Result<()> {
    let ids = control::runs()?;
    if ids.as_slice() != [run_id] {
        return Err(Error::Unverified);
    }
    let s = control::request(run_id, false).await?;
    if s.mode != "operator" || s.run_id != run_id || s.draining || s.diagnostics.is_empty() {
        return Err(Error::Unverified);
    }
    control::diagnostics(run_id, op).await?;
    Ok(())
}

fn scan_projects_badge(install_dir: &Path) -> ProjectsBadge {
    use modelrelay_ops::skills::{AVAILABLE_VERSION, SkillDriftState};
    let Ok(projects) = modelrelay_ops::skills::list_managed_projects(install_dir) else {
        return ProjectsBadge::default();
    };
    let mut badge = ProjectsBadge {
        total: projects.len(),
        ..ProjectsBadge::default()
    };
    for p in projects {
        if p.batch_guard.blocks_writes() {
            badge.active_batches += 1;
        }
        match p.drift_state {
            SkillDriftState::Drift
            | SkillDriftState::MissingFiles
            | SkillDriftState::PendingLock
            | SkillDriftState::ProjectMissing
            | SkillDriftState::CorruptReceipt => {
                badge.drift_or_error += 1;
            }
            SkillDriftState::UpToDate => {
                if p.installed_version.as_deref() != Some(AVAILABLE_VERSION) {
                    badge.updates += 1;
                }
            }
            SkillDriftState::Uninstalled => {}
        }
    }
    badge
}

fn format_op_error(label: &str, err: Error, detail: Option<&str>) -> String {
    match detail.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => format!("{label} failed ({err:?}): {d}"),
        None => format!("{label} failed ({err:?}). Check modelrelay logs or run Doctor."),
    }
}
